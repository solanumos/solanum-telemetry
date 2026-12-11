use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn seconds(at: SystemTime) -> i64 {
    match at.duration_since(UNIX_EPOCH) {
        Ok(since) => i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

pub fn from_micros(micros: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_micros(u64::try_from(micros).unwrap_or(0))
}

fn broken(at: SystemTime, local: bool) -> libc::tm {
    let time: libc::time_t = seconds(at);
    let mut parts: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        if local {
            libc::localtime_r(&time, &mut parts);
        } else {
            libc::gmtime_r(&time, &mut parts);
        }
    }
    parts
}

pub struct Clock {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

pub fn clock(at: SystemTime, local: bool) -> Clock {
    let parts = broken(at, local);
    let part = |value: libc::c_int| u32::try_from(value).unwrap_or(0);
    Clock {
        year: parts.tm_year + 1900,
        month: part(parts.tm_mon + 1),
        day: part(parts.tm_mday),
        hour: part(parts.tm_hour),
        minute: part(parts.tm_min),
        second: part(parts.tm_sec),
    }
}

pub fn stamp(at: SystemTime) -> String {
    let at = clock(at, false);
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}Z",
        at.year, at.month, at.day, at.hour, at.minute, at.second
    )
}

pub fn local(at: SystemTime) -> String {
    let at = clock(at, true);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        at.year, at.month, at.day, at.hour, at.minute, at.second
    )
}

pub fn parse_stamp(text: &str) -> Option<SystemTime> {
    let bytes = text.as_bytes();
    if bytes.len() != 16 || bytes[8] != b'-' || bytes[15] != b'Z' {
        return None;
    }
    let number = |from: usize, to: usize| -> Option<libc::c_int> {
        let part = text.get(from..to)?;
        part.bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let mut parts: libc::tm = unsafe { std::mem::zeroed() };
    parts.tm_year = number(0, 4)? - 1900;
    parts.tm_mon = number(4, 6)? - 1;
    parts.tm_mday = number(6, 8)?;
    parts.tm_hour = number(9, 11)?;
    parts.tm_min = number(11, 13)?;
    parts.tm_sec = number(13, 15)?;
    let seconds = unsafe { libc::timegm(&mut parts) };
    u64::try_from(seconds)
        .ok()
        .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds))
}
