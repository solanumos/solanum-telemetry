use std::io::{self, Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use solanum_common::fs as files;
use zip::result::ZipError;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

use crate::time;

const TRIES: u32 = 100;
const MODE: u32 = 0o600;

pub struct Part {
    pub name: String,
    pub text: String,
}

impl Part {
    pub fn new(name: &str, text: String) -> Part {
        Part {
            name: name.to_string(),
            text,
        }
    }
}

fn free(folder: &Path, raw: bool, now: SystemTime) -> io::Result<PathBuf> {
    let at = time::clock(now, true);
    let stem = format!(
        "solanum-report-{}{:04}{:02}{:02}-{:02}{:02}{:02}",
        if raw { "raw-" } else { "" },
        at.year,
        at.month,
        at.day,
        at.hour,
        at.minute,
        at.second
    );
    for count in 1..=TRIES {
        let name = match count {
            1 => format!("{stem}.zip"),
            _ => format!("{stem}-{count}.zip"),
        };
        let path = folder.join(name);
        if path.symlink_metadata().is_err() {
            return Ok(path);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("{stem}.zip and {TRIES} more are there already"),
    ))
}

fn stamp(now: SystemTime) -> DateTime {
    let at = time::clock(now, true);
    let small = |value: u32| u8::try_from(value).unwrap_or(0);
    let year = u16::try_from(at.year).unwrap_or(1980);
    DateTime::from_date_and_time(
        year,
        small(at.month),
        small(at.day),
        small(at.hour),
        small(at.minute),
        small(at.second),
    )
    .unwrap_or_default()
}

fn cause(error: ZipError) -> io::Error {
    match error {
        ZipError::Io(error) => error,
        other => io::Error::other(other),
    }
}

fn zipped(parts: &[Part], now: SystemTime) -> io::Result<Vec<u8>> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(MODE)
        .last_modified_time(stamp(now));
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    if let Some(first) = parts.first() {
        zip.set_comment(first.text.lines().next().unwrap_or(""));
    }
    for part in parts {
        zip.start_file(part.name.as_str(), options).map_err(cause)?;
        zip.write_all(part.text.as_bytes())?;
    }
    Ok(zip.finish().map_err(cause)?.into_inner())
}

pub fn pack(folder: &Path, raw: bool, parts: &[Part]) -> io::Result<PathBuf> {
    let now = SystemTime::now();
    let path = free(folder, raw, now)?;
    files::install(&path, &zipped(parts, now)?, MODE)?;
    Ok(path)
}
