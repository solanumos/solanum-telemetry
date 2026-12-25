use std::io;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::folder::Folder;
use crate::settings::Settings;
use crate::{dumps, sessions, starts};

const UNSYNCED: libc::c_long = 16_000_000;
const DAY: u64 = 24 * 60 * 60;

pub enum Outcome {
    Kept(Vec<String>),
    Off,
}

pub fn synced() -> bool {
    let mut clock: libc::timex = unsafe { std::mem::zeroed() };
    let state = unsafe { libc::adjtimex(&mut clock) };
    state >= 0 && clock.maxerror < UNSYNCED
}

pub fn oldest(settings: &Settings, now: SystemTime) -> SystemTime {
    now.checked_sub(Duration::from_secs(settings.days.saturating_mul(DAY)))
        .unwrap_or(UNIX_EPOCH)
}

pub fn trim(folder: &Folder, settings: &Settings) -> Vec<String> {
    let now = if synced() {
        Some(SystemTime::now())
    } else {
        folder.kept().last().map(|newest| newest.when)
    };
    let oldest = now.map(|now| oldest(settings, now));
    folder
        .trim(oldest, settings.bytes())
        .into_iter()
        .map(|error| error.to_string())
        .collect()
}

pub fn pass() -> io::Result<Outcome> {
    let settings = Settings::read();
    let folder = Folder::open()?;
    if !settings.on {
        folder.forget()?;
        return Ok(Outcome::Off);
    }
    let now = SystemTime::now();
    let mut since = oldest(&settings, now);
    if let Some(mark) = folder.forgotten() {
        since = since.max(mark);
    }
    let since = since.min(now);
    let kept = folder.kept();
    let floor = kept
        .first()
        .map_or(since, |first| since.max(first.when.min(now)));
    let mut problems = starts::keep(&folder, floor);
    problems.extend(dumps::keep(&folder, since));
    problems.extend(sessions::keep(&folder, floor));
    problems.extend(trim(&folder, &settings));
    Ok(Outcome::Kept(problems))
}
