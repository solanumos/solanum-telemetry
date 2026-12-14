use std::ffi::CStr;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use solanum_common::fs;

const PASSWD: &str = "/etc/passwd";
const MOST: u64 = 8 << 20;
pub const HUMAN: RangeInclusive<u32> = 1000..=59999;

pub struct Account {
    pub name: String,
    pub uid: u32,
    pub full: String,
    pub home: PathBuf,
}

pub fn people() -> Vec<Account> {
    let Ok(text) = fs::read_text(Path::new(PASSWD), MOST) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(':').collect();
            let [name, _, uid, _, gecos, home, ..] = fields[..] else {
                return None;
            };
            let uid: u32 = uid.parse().ok()?;
            let full = gecos.split(',').next().unwrap_or("").trim();
            (HUMAN.contains(&uid) && !name.is_empty() && home.starts_with('/')).then(|| Account {
                name: name.to_string(),
                uid,
                full: full.to_string(),
                home: PathBuf::from(home),
            })
        })
        .collect()
}

pub fn account(uid: u32) -> Option<Account> {
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buffer = vec![0u8; 64 << 10];
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    let status = unsafe {
        libc::getpwuid_r(
            uid,
            &mut entry,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &mut found,
        )
    };
    if status != 0 || found.is_null() {
        return None;
    }
    let text = |field: *const libc::c_char| {
        if field.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(field) }
                .to_string_lossy()
                .into_owned()
        }
    };
    let gecos = text(entry.pw_gecos);
    Some(Account {
        name: text(entry.pw_name),
        uid,
        full: gecos.split(',').next().unwrap_or("").trim().to_string(),
        home: PathBuf::from(text(entry.pw_dir)),
    })
}
