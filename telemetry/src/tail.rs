use std::fs::{Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

pub struct Tail {
    pub data: Vec<u8>,
    pub info: Metadata,
}

pub fn tail(path: &Path, owner: Option<u32>, most: u64) -> io::Result<Tail> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_CLOEXEC)
        .open(path)?;
    let info = file.metadata()?;
    if !info.file_type().is_file() || owner.is_some_and(|owner| owner != info.uid()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} isn't a plain file of its owner's", path.display()),
        ));
    }
    let start = info.len().saturating_sub(most);
    file.seek(SeekFrom::Start(start))?;
    let mut data = Vec::new();
    file.take(most).read_to_end(&mut data)?;
    if start > 0 {
        if let Some(at) = data.iter().position(|byte| *byte == b'\n') {
            data.drain(..=at);
        }
    }
    Ok(Tail { data, info })
}

pub fn lines(data: &[u8], count: usize) -> String {
    let text = String::from_utf8_lossy(data);
    let all: Vec<&str> = text.lines().collect();
    let mut kept = all[all.len().saturating_sub(count)..].join("\n");
    if !kept.is_empty() {
        kept.push('\n');
    }
    kept
}
