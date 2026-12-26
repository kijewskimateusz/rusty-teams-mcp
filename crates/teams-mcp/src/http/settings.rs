use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::num::NonZeroU16;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

use serde::{Deserialize, Serialize};

use crate::Profile;
use crate::error::{Failure, Result};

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
    #[serde(default)]
    pub start_on_launch: bool,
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
        Ok(Self {
            port,
            token,
            start_on_launch: false,
        })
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

/// Only the owner sees these fields. A corrupt file must never look like a fresh install.
#[derive(Default, Serialize)]
pub(crate) struct Snapshot {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_port: Option<u16>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub start_on_launch: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub http_settings_invalid: bool,
}

pub(crate) fn snapshot(profile: &Profile) -> Snapshot {
    match Settings::load(profile) {
        Ok(Some(saved)) => Snapshot {
            http_port: Some(saved.port.get()),
            start_on_launch: saved.start_on_launch,
            ..Default::default()
        },
        Ok(None) => Snapshot::default(),
        Err(_) => Snapshot {
            http_settings_invalid: true,
            ..Default::default()
        },
    }
}

pub(crate) fn http_token(profile: &Profile, regenerate: bool) -> Result<String> {
    let saved = Settings::load(profile)?;
    if !regenerate && let Some(settings) = saved {
        return Ok(settings.token);
    }
    let mut settings = Settings::generate(saved.as_ref().map_or(DEFAULT_PORT, |s| s.port))?;
    settings.start_on_launch = saved.is_some_and(|s| s.start_on_launch);
    settings.save(profile)?;
    Ok(settings.token)
}

pub(crate) fn disable_startup(profile: &Profile) -> Result<()> {
    if let Some(mut settings) = Settings::load(profile)?
        && settings.start_on_launch
    {
        settings.start_on_launch = false;
        settings.save(profile)?;
    }
    Ok(())
}

pub(crate) fn reset(profile: &Profile) -> Result<()> {
    // Replace only our own damaged settings. Never follow a link or
    // overwrite a valid file that changed while the prompt was open.
    let metadata = profile.file("http.json").symlink_metadata()?;
    // SAFETY: geteuid has no preconditions.
    if !metadata.is_file()
        || metadata.nlink() != 1
        || metadata.uid() != unsafe { libc::geteuid() }
        || Settings::load(profile).is_ok()
    {
        return Err(Failure::ProfileUnavailable);
    }
    Settings::generate(DEFAULT_PORT)?.save(profile)
}
