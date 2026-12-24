use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::num::NonZeroU16;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

use serde::{Deserialize, Serialize};

use crate::error::{Failure, Result};
use crate::{OwnerCommand, Profile, control};

pub const DEFAULT_PORT: NonZeroU16 = NonZeroU16::new(if cfg!(feature = "nightly") {
    40616
} else {
    40615
})
.unwrap();

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    pub port: NonZeroU16,
    pub token: String,
}

impl Settings {
    pub fn generate(port: NonZeroU16) -> Result<Self> {
        use std::fmt::Write;
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|_| Failure::ProfileUnavailable)?;
        let mut token = String::with_capacity(64);
        for byte in bytes {
            write!(token, "{byte:02x}").unwrap();
        }
        Ok(Self { port, token })
    }

    pub fn load(profile: &Profile) -> Result<Option<Self>> {
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(profile.file("http.json"))
        {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        let meta = file.metadata()?;
        // SAFETY: geteuid has no preconditions.
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.uid() != unsafe { libc::geteuid() }
            || meta.mode() & 0o077 != 0
            || meta.len() > 1024
        {
            return Err(Failure::ProfileUnavailable);
        }
        let settings: Self =
            serde_json::from_reader(file).map_err(|_| Failure::ProfileUnavailable)?;
        if settings.token.len() != 64 || !settings.token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Failure::ProfileUnavailable);
        }
        Ok(Some(settings))
    }

    pub fn save(&self, profile: &Profile) -> Result<()> {
        let path = profile.file("http.json");
        let file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        serde_json::to_writer(&file, self).map_err(|_| Failure::ProfileUnavailable)?;
        file.as_file().sync_all()?;
        file.persist(path)
            .map_err(|_| Failure::ProfileUnavailable)?;
        Ok(())
    }
}

pub(crate) fn saved_port(profile: &Profile) -> Option<u16> {
    Settings::load(profile).ok().flatten().map(|s| s.port.get())
}

/// Only this explicit owner command returns the secret. When serving, ask the
/// profile lock holder to rotate it and read the new value locally.
pub async fn http_token(regenerate: bool) -> Result<String> {
    let profile = Profile::open()?;
    let lock = profile.try_lock()?;
    if profile.logout_pending()? {
        return Err(Failure::LogoutPending);
    }
    if lock.is_none() {
        if regenerate {
            control::forward(&profile, OwnerCommand::RegenerateHttpToken).await?;
        }
        return Ok(Settings::load(&profile)?
            .ok_or(Failure::ProfileInUse)?
            .token);
    }
    let saved = Settings::load(&profile)?;
    if !regenerate && let Some(settings) = saved {
        return Ok(settings.token);
    }
    let settings = Settings::generate(saved.map_or(DEFAULT_PORT, |s| s.port))?;
    settings.save(&profile)?;
    Ok(settings.token)
}
