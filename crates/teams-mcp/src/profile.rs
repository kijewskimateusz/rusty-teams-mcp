use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::Access;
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

#[derive(Serialize, Deserialize)]
struct Verification {
    account: String,
    at: i64,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityAccess {
    #[default]
    None,
    Scoped,
    IncludingGeneral,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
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
    pub send_chats: Access,
    pub send_channels: Access,
    pub review_exceptions: std::collections::BTreeSet<crate::policy::ReviewGroup>,
    pub mismatch: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub struct WriteDecision {
    pub operation_id: String,
    pub proof: String,
    pub approve: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum OwnerCommand {
    Status,
    Verify,
    Resume,
    Stop,
    Quit,
    ResetHttp,
    Start { port: std::num::NonZeroU16 },
    HttpToken { regenerate: bool },
    Permissions(crate::PermissionChange),
    MenuDirectory(crate::manager::directory::DirectoryRequest),
    Login { browser: Option<BrowserChoice> },
    ReviewQueue,
    ReviewPage,
    Preview(String),
    RecordDecision(WriteDecision),
    // Older menu helpers fetch the oldest proposal and wait for delivery.
    Review,
    Decision(WriteDecision),
    Logout,
}

// Building a generic JSON object first would silently keep the last grant,
// scope or review setting with a repeated key. Check before migrating.
struct ProfileValue;

impl<'de> serde::de::DeserializeSeed<'de> for ProfileValue {
    type Value = serde_json::Value;

    fn deserialize<D: serde::Deserializer<'de>>(
        self,
        decoder: D,
    ) -> std::result::Result<Self::Value, D::Error> {
        decoder.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for ProfileValue {
    type Value = serde_json::Value;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("a profile value with unique object keys")
    }

    fn visit_unit<E>(self) -> std::result::Result<Self::Value, E> {
        Ok(serde_json::Value::Null)
    }

    fn visit_bool<E>(self, value: bool) -> std::result::Result<Self::Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E>(self, value: i64) -> std::result::Result<Self::Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E>(self, value: u64) -> std::result::Result<Self::Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E>(self, value: f64) -> std::result::Result<Self::Value, E> {
        Ok(value.into())
    }

    fn visit_str<E>(self, value: &str) -> std::result::Result<Self::Value, E> {
        Ok(value.into())
    }

    fn visit_seq<S: serde::de::SeqAccess<'de>>(
        self,
        mut sequence: S,
    ) -> std::result::Result<Self::Value, S::Error> {
        let mut values = Vec::new();
        while let Some(value) = sequence.next_element_seed(ProfileValue)? {
            values.push(value);
        }
        Ok(serde_json::Value::Array(values))
    }

    fn visit_map<M: serde::de::MapAccess<'de>>(
        self,
        mut map: M,
    ) -> std::result::Result<Self::Value, M::Error> {
        let mut fields = serde_json::Map::new();
        while let Some(key) = map.next_key()? {
            let value = map.next_value_seed(ProfileValue)?;
            if fields.insert(key, value).is_some() {
                return Err(serde::de::Error::custom("duplicate profile setting"));
            }
        }
        Ok(serde_json::Value::Object(fields))
    }
}

impl Settings {
    // Pre-menu profiles mix exact send grants and a shared sending mode.
    // The presence of the new required fields distinguishes a migrated profile.
    fn decode(bytes: &[u8]) -> Result<Self> {
        use serde_json::{Value, json};
        let bad = |_| Failure::ProfileUnavailable;
        let mut decoder = serde_json::Deserializer::from_slice(bytes);
        let mut data =
            serde::Deserializer::deserialize_map(&mut decoder, ProfileValue).map_err(bad)?;
        decoder.end().map_err(bad)?;
        if data.get("review_exceptions").is_some() {
            return serde_json::from_value(data).map_err(bad);
        }
        if data.get("skip_review").is_none() {
            let fields = data.as_object_mut().ok_or(Failure::ProfileUnavailable)?;
            if fields.contains_key("send_chats") || fields.contains_key("send_channels") {
                return Err(Failure::ProfileUnavailable);
            }
            let mode = fields
                .remove("send_mode")
                .or_else(|| fields.remove("direct_send"));
            let shared = match mode {
                Some(Value::String(mode)) if mode == "direct" || mode == "review" => true,
                Some(Value::String(mode)) if mode == "off" => false,
                Some(Value::Bool(value)) => value,
                None => false,
                _ => return Err(Failure::ProfileUnavailable),
            };
            let mut chats = std::collections::BTreeSet::new();
            let mut channels = std::collections::BTreeSet::new();
            if let Some(grants) = fields.get_mut("grants") {
                let list = grants.as_array_mut().ok_or(Failure::ProfileUnavailable)?;
                for grant in list.iter_mut() {
                    grant
                        .as_object_mut()
                        .ok_or(Failure::ProfileUnavailable)?
                        .remove("automatic");
                    if grant["permission"] == "send" {
                        let id = grant["conversation_id"]
                            .as_str()
                            .ok_or(Failure::ProfileUnavailable)?;
                        if valid_channel(id) {
                            channels.insert(id.to_owned());
                        } else {
                            chats.insert(id.to_owned());
                        }
                    }
                }
                list.retain(|g| g["permission"] != "send");
            }
            if shared && (!chats.is_empty() || !channels.is_empty()) {
                return Err(Failure::ProfileUnavailable);
            }
            for (name, ids) in [("chats", chats), ("channels", channels)] {
                let access = if shared {
                    fields.get(name).cloned().unwrap_or(json!("none"))
                } else {
                    json!(crate::policy::selection(ids))
                };
                fields.insert(format!("send_{name}"), access);
            }
        }
        let fields = data.as_object_mut().ok_or(Failure::ProfileUnavailable)?;
        let enabled = match fields.remove("skip_review") {
            Some(Value::Bool(value)) => value,
            None => false,
            _ => return Err(Failure::ProfileUnavailable),
        };
        fields.insert(
            "review_exceptions".into(),
            json!(crate::policy::ReviewGroup::from_global(enabled)),
        );
        serde_json::from_value(data).map_err(bad)
    }

    fn verification_key(&self) -> Option<String> {
        if self.mismatch {
            return None;
        }
        let identity = self.identity.as_ref()?;
        Some(crate::operations::hash(serde_json::to_vec(identity).ok()?))
    }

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
        && (ids.is_empty() || ids.len() > 1024 || !ids.iter().all(|id| valid_channel(id)))
    {
        return Err(Failure::InvalidRequest);
    }
    if let Access::Selected(ids) = chats
        && (ids.is_empty() || ids.len() > 1024 || !ids.iter().all(|id| valid_chat(id)))
    {
        return Err(Failure::InvalidRequest);
    }
    Ok(())
}

#[derive(Clone)]
pub struct Profile {
    root: PathBuf,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct DirectoryKey {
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
        let installation = if cfg!(feature = "nightly") {
            "RustyTeamsMcpNightly"
        } else {
            "RustyTeamsMcp"
        };
        let root = std::env::var_os("TEAMS_MCP_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| base.data_local_dir().join(installation));
        if !root.is_absolute() {
            return Err(Failure::ProfileUnavailable);
        }
        Ok(root)
    }

    pub fn open() -> Result<Self> {
        Self::at(Self::root()?)
    }

    /// Check only the installation's fixed lock. A status query must never
    /// create files, enumerate previous accounts or finish an interrupted logout.
    pub fn existing() -> Result<Option<Self>> {
        let root = Self::root()?;
        if !existing_private_dir(&root)? {
            return Ok(None);
        }
        let profile = Self {
            root: root.canonicalize()?,
        };
        match profile.file("lock").symlink_metadata() {
            Ok(meta) if meta.is_file() => Ok(Some(profile)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            _ => Err(Failure::ProfileUnavailable),
        }
    }

    pub fn at(root: PathBuf) -> Result<Self> {
        if !root.is_absolute() {
            return Err(Failure::ProfileUnavailable);
        }
        private_dir(&root)?;
        Ok(Self {
            root: root.canonicalize()?,
        })
    }

    pub fn key(&self) -> Result<DirectoryKey> {
        let meta = self.root.symlink_metadata()?;
        Ok(DirectoryKey {
            device: meta.dev(),
            directory: meta.ino(),
        })
    }

    /// A missing socket does not prove that the profile is idle.
    pub fn ensure_idle(&self) -> Result<()> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.file("lock"))?;
        if !file.metadata()?.is_file() {
            return Err(Failure::ProfileUnavailable);
        }
        Self::check_lock(&file)
    }

    #[cfg(target_os = "linux")]
    fn check_lock(file: &File) -> Result<()> {
        // Linux F_GETLK cannot see flock locks. Only the test executable
        // runs here. Drop the shared probe as soon as ensure_idle returns.
        file.try_lock_shared()
            .map_err(|_| Failure::OwnerUnavailable)
    }

    #[cfg(target_os = "macos")]
    fn check_lock(file: &File) -> Result<()> {
        use std::os::fd::AsRawFd;

        // Avoid competing with the server for the lock during startup.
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
        // Keep the previous default files in place, including the Chromium
        // directory, operation journal and stable lock inode.
        self.root.join(format!("p-work.{extension}"))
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
        if !meta.is_file() || meta.len() > 3 * 1024 * 1024 {
            return Err(Failure::ProfileUnavailable);
        }
        let bytes = fs::read(path)?;
        let settings = Settings::decode(&bytes)?;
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
        if data.len() > 3 * 1024 * 1024 {
            return Err(Failure::ProfileUnavailable);
        }
        file.write_all(&data)?;
        file.as_file().sync_all()?;
        file.persist(self.file("json"))
            .map_err(|_| Failure::ProfileUnavailable)?;
        Ok(())
    }

    // Keep display history out of the strict settings schema and the authorization path.
    pub fn last_verification(&self, settings: &Settings) -> Option<i64> {
        let account = settings.verification_key()?;
        let path = self.file("verified");
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_file() || meta.len() > 256 {
            return None;
        }
        let cached: Verification = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        (cached.account == account && (1..=chrono::Utc::now().timestamp()).contains(&cached.at))
            .then_some(cached.at)
    }

    pub fn remember_verification(&self, settings: &Settings, at: i64) -> Result<()> {
        let account = settings.verification_key().ok_or(Failure::LoginRequired)?;
        let file = tempfile::NamedTempFile::new_in(&self.root)?;
        serde_json::to_writer(&file, &Verification { account, at })
            .map_err(|_| Failure::ProfileUnavailable)?;
        file.persist(self.file("verified"))
            .map_err(|_| Failure::ProfileUnavailable)?;
        Ok(())
    }

    pub fn forget_verification(&self) {
        let _ = fs::remove_file(self.file("verified"));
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
            "verified",
            "http.json",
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
