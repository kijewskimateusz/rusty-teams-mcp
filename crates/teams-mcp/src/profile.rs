use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use mcp::Access;
use serde::{Deserialize, Serialize};

use crate::error::{Failure, Result};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum BrowserChoice {
    #[default]
    Chrome,
    Chromium,
    Edge,
    Brave,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Identity {
    pub user_id: String,
    pub tenant_id: String,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityAccess {
    #[default]
    None,
    Scoped,
    IncludingGeneral,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub browser: Option<BrowserChoice>,
    pub identity: Option<Identity>,
    pub chats: Access,
    #[serde(default)]
    pub channels: Access,
    #[serde(default)]
    pub activity: ActivityAccess,
    #[serde(default)]
    pub saved: bool,
    #[serde(default)]
    pub grants: Vec<crate::policy::Grant>,
    pub mismatch: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum OwnerCommand {
    Status,
    Verify,
    Stop,
    Login {
        browser: Option<BrowserChoice>,
        chats: Option<Access>,
        channels: Option<Access>,
        activity: Option<ActivityAccess>,
        saved: Option<bool>,
    },
    Access {
        chats: Option<Access>,
        channels: Option<Access>,
        activity: Option<ActivityAccess>,
        saved: Option<bool>,
    },
    Policy(crate::policy::PolicyChange),
    Review,
    Decision {
        operation_id: String,
        proof: String,
        approve: bool,
    },
    Logout,
}

impl Settings {
    pub fn permissions(&self) -> (bool, bool, bool) {
        let chats = self.chats != Access::None;
        let channels = self.channels != Access::None;
        let activity = self.activity == ActivityAccess::IncludingGeneral
            || (self.activity == ActivityAccess::Scoped && (chats || channels));
        (chats, channels, activity)
    }
}

pub fn valid_chat(id: &str) -> bool {
    id == "48:notes"
        || (id.len() <= 512
            && id.starts_with("19:")
            && ["@thread.v2", "@unq.gbl.spaces", "@thread.skype"]
                .iter()
                .any(|suffix| id.ends_with(suffix))
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_:+=.@".contains(&c)))
}

pub fn valid_channel(id: &str) -> bool {
    id.len() <= 512
        && id.starts_with("19:")
        && id.ends_with("@thread.tacv2")
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_:+=.@".contains(&c))
}

pub fn validate_access(chats: &Access, channels: &Access) -> Result<()> {
    if let Access::Selected(ids) = channels
        && (ids.is_empty() || ids.len() > 100 || !ids.iter().all(|id| valid_channel(id)))
    {
        return Err(Failure::InvalidRequest);
    }
    if let Access::Selected(ids) = chats
        && (ids.is_empty() || ids.len() > 100 || !ids.iter().all(|id| valid_chat(id)))
    {
        return Err(Failure::InvalidRequest);
    }
    Ok(())
}

#[derive(Clone)]
pub struct Profile {
    pub name: String,
    root: PathBuf,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct ProfileKey {
    name: String,
    device: u64,
    directory: u64,
}

pub(crate) fn private_dir(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(path)?;
    if !existing_private_dir(path)? {
        return Err(Failure::ProfileUnavailable);
    }
    Ok(())
}

pub(crate) fn existing_private_dir(path: &Path) -> Result<bool> {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if !meta.is_dir() {
        return Err(Failure::ProfileUnavailable);
    }
    // SAFETY: geteuid has no preconditions.
    if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(Failure::ProfileUnavailable);
    }
    Ok(true)
}

// Chromium creates a symlink named SingletonLock containing hostname-pid.
// Only treat a lock as stale when we can positively establish local process exit.
pub fn browser_busy(directory: &Path) -> bool {
    let target = match fs::read_link(directory.join("SingletonLock")) {
        Err(error) if error.kind() == ErrorKind::NotFound => return false,
        Err(_) => return true,
        Ok(target) => target,
    };
    let Some((host, digits)) = target.to_str().and_then(|s| s.rsplit_once('-')) else {
        return true;
    };
    let Some(pid) = digits.parse::<libc::pid_t>().ok().filter(|pid| *pid > 0) else {
        return true;
    };
    let mut name = [0u8; 256];
    // SAFETY: name has the supplied capacity. Signal 0 checks existence only.
    unsafe {
        if libc::gethostname(name.as_mut_ptr().cast(), name.len()) != 0
            || name.split(|b| *b == 0).next() != Some(host.as_bytes())
        {
            return true;
        }
        libc::kill(pid, 0) == 0
            || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }
}

impl Profile {
    fn root() -> Result<PathBuf> {
        let base = directories::BaseDirs::new().ok_or(Failure::ProfileUnavailable)?;
        let root = std::env::var_os("TEAMS_MCP_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| base.data_local_dir().join("RustyTeamsMcp"));
        if !root.is_absolute() {
            return Err(Failure::InvalidProfile);
        }
        Ok(root)
    }

    pub fn open(name: String) -> Result<Self> {
        Self::at(Self::root()?, name)
    }

    fn valid_name(name: &str) -> bool {
        !name.is_empty()
            && name.len() <= 32
            && name.as_bytes()[0].is_ascii_lowercase()
            && name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_')
    }

    /// Discovery must never create a profile, take its lock or resume a logout.
    pub fn existing(filter: Option<&str>) -> Result<Vec<Self>> {
        if filter.is_some_and(|name| !Self::valid_name(name)) {
            return Err(Failure::InvalidProfile);
        }
        let root = Self::root()?;
        let mut profiles = Vec::new();
        if !existing_private_dir(&root)? {
            return Ok(profiles);
        }
        let root = root.canonicalize()?;
        for entry in fs::read_dir(&root)? {
            let entry = entry?;
            let file = entry.file_name();
            if let Some(name) = file
                .to_str()
                .and_then(|s| s.strip_prefix("p-"))
                .and_then(|s| s.strip_suffix(".lock"))
                && Self::valid_name(name)
                && filter.is_none_or(|wanted| wanted == name)
                && entry.file_type()?.is_file()
            {
                profiles.push(Self {
                    root: root.clone(),
                    name: name.to_owned(),
                });
            }
        }
        profiles.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(profiles)
    }

    pub fn at(root: PathBuf, name: String) -> Result<Self> {
        if !root.is_absolute() || !Self::valid_name(&name) {
            return Err(Failure::InvalidProfile);
        }
        private_dir(&root)?;
        Ok(Self {
            name,
            root: root.canonicalize()?,
        })
    }

    pub fn key(&self) -> Result<ProfileKey> {
        let meta = self.root.symlink_metadata()?;
        Ok(ProfileKey {
            name: self.name.clone(),
            device: meta.dev(),
            directory: meta.ino(),
        })
    }

    /// A missing socket does not prove that the profile is idle. Query the
    /// existing lock without taking a competing lock during server startup.
    pub fn ensure_idle(&self) -> Result<()> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.file("lock"))?;
        if !file.metadata()?.is_file() {
            return Err(Failure::ProfileUnavailable);
        }
        let mut query = libc::flock {
            l_type: libc::F_WRLCK as _,
            l_whence: libc::SEEK_SET as _,
            l_start: 0,
            l_len: 0,
            l_pid: 0,
        };
        // SAFETY: the file is open and query is a writable flock for F_GETLK.
        // On macOS an exclusive flock is reported with l_pid = -1.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut query) } == -1
            || query.l_type != libc::F_UNLCK as libc::c_short
        {
            return Err(Failure::OwnerUnavailable);
        }
        Ok(())
    }

    pub fn file(&self, extension: &str) -> PathBuf {
        self.root.join(format!("p-{}.{}", self.name, extension))
    }

    /// Keep a stable lock inode outside the data removed by logout.
    pub fn try_lock(&self) -> Result<Option<File>> {
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create(true).truncate(false);
        opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        let lock = opts.open(self.file("lock"))?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(lock)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    pub fn browser_dir(&self) -> Result<PathBuf> {
        let directory = self.file("browser");
        private_dir(&directory)?;
        Ok(directory)
    }

    pub fn load(&self) -> Result<Settings> {
        if self.logout_pending()? {
            self.finish_logout()?;
        }
        self.read_settings()
    }

    pub fn read_settings(&self) -> Result<Settings> {
        if self.logout_pending()? {
            return Err(Failure::LogoutPending);
        }
        let path = self.file("json");
        let meta = match path.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Settings::default()),
            Err(e) => return Err(e.into()),
        };
        if !meta.is_file() || meta.len() > 128 * 1024 {
            return Err(Failure::ProfileUnavailable);
        }
        let settings: Settings =
            serde_json::from_slice(&fs::read(path)?).map_err(|_| Failure::ProfileUnavailable)?;
        validate_access(&settings.chats, &settings.channels)?;
        settings.validate_grants()?;
        if settings.identity.is_some() && settings.browser.is_none() {
            return Err(Failure::ProfileUnavailable);
        }
        Ok(settings)
    }

    pub fn save(&self, settings: &Settings) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
        let data = serde_json::to_vec(settings).map_err(|_| Failure::ProfileUnavailable)?;
        if data.len() > 128 * 1024 {
            return Err(Failure::ProfileUnavailable);
        }
        file.write_all(&data)?;
        file.as_file().sync_all()?;
        file.persist(self.file("json"))
            .map_err(|_| Failure::ProfileUnavailable)?;
        Ok(())
    }

    pub(crate) fn logout_pending(&self) -> Result<bool> {
        match self.file("logout").symlink_metadata() {
            Ok(meta) if meta.is_file() => Ok(true),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            _ => Err(Failure::ProfileUnavailable),
        }
    }

    pub fn start_logout(&self) -> Result<()> {
        match File::create_new(self.file("logout")) {
            Ok(marker) => Ok(marker.sync_all()?),
            Err(error) if error.kind() == ErrorKind::AlreadyExists && self.logout_pending()? => {
                Ok(())
            }
            Err(error) => Err(error.into()),
        }
    }

    pub fn finish_logout(&self) -> Result<()> {
        let directory = self.file("browser");
        if directory.try_exists()? {
            // Chromium owns this link for the lifetime of the browser. Do not
            // remove an active profile, even after a crash of the MCP process.
            if browser_busy(&directory) {
                return Err(Failure::LogoutPending);
            }
            fs::remove_dir_all(directory).map_err(|_| Failure::LogoutPending)?;
        }
        if let Err(e) = fs::remove_file(self.file("json"))
            && e.kind() != ErrorKind::NotFound
        {
            return Err(Failure::LogoutPending);
        }
        for extension in [
            "operations.sqlite3",
            "operations.sqlite3-journal",
            "operations.sqlite3-shm",
            "operations.sqlite3-wal",
        ] {
            if let Err(error) = fs::remove_file(self.file(extension))
                && error.kind() != ErrorKind::NotFound
            {
                return Err(Failure::LogoutPending);
            }
        }
        fs::remove_file(self.file("logout")).map_err(|_| Failure::LogoutPending)
    }
}
