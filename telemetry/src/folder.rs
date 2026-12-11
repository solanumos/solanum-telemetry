use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use solanum_common::fs as files;

pub const FOLDER: &str = "/var/log/solanum/crash-logs";
const CURSOR: &str = ".crashes-cursor";
const FORGOTTEN: &str = ".forgotten";
const MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;
const MOST: u64 = 64 << 20;
const HEAD: u64 = 4 << 10;

#[derive(Clone, Debug)]
pub struct Kept {
    pub name: String,
    pub when: SystemTime,
    pub size: u64,
}

pub struct Folder {
    path: PathBuf,
    _lock: File,
}

fn made(path: &Path, mode: u32) -> io::Result<()> {
    match fs::DirBuilder::new().mode(mode).create(path) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
        _ => Ok(()),
    }
}

fn empty(path: &Path) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

pub fn named(name: &str) -> bool {
    let Some((stamp, rest)) = name.split_at_checked(16) else {
        return false;
    };
    crate::time::parse_stamp(stamp).is_some()
        && rest.len() > 5
        && rest.starts_with('-')
        && (rest.ends_with(".txt") || rest.ends_with(".log"))
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".+_-".contains(&byte))
}

pub fn kind(name: &str) -> &'static str {
    if name.ends_with("-start.txt") {
        "start"
    } else if name.contains("-crash-") {
        "crash"
    } else if name.contains("-session-") {
        "session"
    } else {
        "other"
    }
}

impl Folder {
    pub fn open() -> io::Result<Folder> {
        let path = PathBuf::from(FOLDER);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        made(&path, MODE)?;
        let info = fs::symlink_metadata(&path)?;
        if !info.file_type().is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{FOLDER} isn't a folder"),
            ));
        }
        if info.uid() != 0 || info.mode() & 0o077 != 0 {
            empty(&path)?;
        }
        std::os::unix::fs::lchown(&path, Some(0), Some(0))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(MODE))?;
        let lock = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&path)?;
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Folder { path, _lock: lock })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    pub fn kept(&self) -> Vec<Kept> {
        let Ok(entries) = fs::read_dir(&self.path) else {
            return Vec::new();
        };
        let mut all: Vec<Kept> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let info = entry.metadata().ok()?;
                (named(&name) && info.file_type().is_file()).then(|| Kept {
                    name,
                    when: info.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    size: info.len(),
                })
            })
            .collect();
        all.sort_by(|one, other| one.when.cmp(&other.when).then(one.name.cmp(&other.name)));
        all
    }

    pub fn has(&self, name: &str) -> bool {
        fs::symlink_metadata(self.path(name)).is_ok()
    }

    pub fn older(&self, name: &str, than: SystemTime) -> bool {
        fs::symlink_metadata(self.path(name))
            .and_then(|info| info.modified())
            .map_or(true, |when| when < than)
    }

    pub fn write(&self, name: &str, data: &[u8], when: SystemTime) -> io::Result<()> {
        let path = self.path(name);
        files::install(&path, data, FILE_MODE)?;
        let when = when.min(SystemTime::now());
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&path)?
            .set_times(FileTimes::new().set_accessed(when).set_modified(when))
    }

    pub fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        if !named(name) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{name} isn't a crash log's name"),
            ));
        }
        files::read(&self.path(name), MOST)
    }

    pub fn owner(&self, name: &str) -> Option<u32> {
        match kind(name) {
            "session" => name
                .strip_suffix(".log")?
                .rsplit_once("-session-")?
                .1
                .parse()
                .ok(),
            "crash" => {
                let mut head = Vec::new();
                OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
                    .open(self.path(name))
                    .ok()?
                    .take(HEAD)
                    .read_to_end(&mut head)
                    .ok()?;
                String::from_utf8_lossy(&head)
                    .lines()
                    .take_while(|line| !line.is_empty())
                    .find_map(|line| line.strip_prefix("User ")?.trim().parse().ok())
            }
            _ => None,
        }
    }

    pub fn yours(&self, name: &str, uid: u32) -> bool {
        kind(name) == "start" || self.owner(name) == Some(uid)
    }

    pub fn trim(&self, oldest: Option<SystemTime>, space: u64) -> Vec<io::Error> {
        let all = self.kept();
        let mut total: u64 = all.iter().map(|one| one.size).sum();
        let mut problems = Vec::new();
        for one in all {
            let stale = oldest.is_some_and(|oldest| one.when < oldest);
            if !stale && total <= space {
                break;
            }
            if let Err(error) = fs::remove_file(self.path(&one.name)) {
                problems.push(error);
            }
            total = total.saturating_sub(one.size);
        }
        problems
    }

    pub fn forget(&self) -> io::Result<()> {
        empty(&self.path)?;
        files::install(&self.path(FORGOTTEN), b"", FILE_MODE)
    }

    pub fn forgotten(&self) -> Option<SystemTime> {
        fs::symlink_metadata(self.path(FORGOTTEN))
            .and_then(|info| info.modified())
            .ok()
    }

    pub fn cursor(&self) -> Option<String> {
        let text = files::read_text(&self.path(CURSOR), 4096).ok()?;
        let cursor = text.trim();
        crate::dumps::cursor(cursor).then(|| cursor.to_string())
    }

    pub fn set_cursor(&self, cursor: &str) -> io::Result<()> {
        files::install(
            &self.path(CURSOR),
            format!("{cursor}\n").as_bytes(),
            FILE_MODE,
        )
    }
}
