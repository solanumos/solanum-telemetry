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
