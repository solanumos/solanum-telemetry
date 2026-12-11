use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use regex::Regex;
use solanum_common::events::{self, Event, Kind};
use solanum_common::fs as files;
use solanum_common::words::t;

use crate::folder::{self, Folder, Kept};
use crate::names;
use crate::tail::{lines, tail};
use crate::{journal, starts};

const RECENT: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const LINE: usize = 8 << 10;
const BLOCK: usize = 8 << 10;
pub const CAP: u64 = 50 << 20;
const TAIL: u64 = 1 << 20;
const APT: [(&str, &str, usize); 2] = [
    (
        "What apt installed, removed and updated",
        "/var/log/apt/history.log",
        200,
    ),
    ("What dpkg said", "/var/log/apt/term.log", 400),
];
const INSTALL: &str = "/var/log/solanum/install";
const MOST_INSTALL: usize = 20;
const CONNECTIONS: &str = "/etc/NetworkManager/system-connections";
const BLUETOOTH: &str = "/var/lib/bluetooth";
pub const WIFI: &str = "wifi";
pub const DEVICES: &str = "devices";

type Gather = fn(bool, u32) -> String;

static CRASHED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(.*?\bsystemd-coredump(?:\[[0-9]+\])?: Process [0-9]+ )\((.*)\) of user ([0-9]+)( .*)$",
    )
    .expect("the pattern is fixed")
});

fn cut(line: &str) -> &str {
    if line.len() <= LINE {
        return line;
    }
    let mut end = LINE;
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    &line[..end]
}

pub fn send_part(name: &str, text: &str) {
    events::send(&Event::new(Kind::Rule, name));
    let mut block: Vec<&str> = Vec::new();
    let mut size = 0;
    for line in text.lines().map(cut) {
        if !block.is_empty() && size + line.len() > BLOCK {
            events::send(&Event::new(Kind::Text, "").with(&block));
            block.clear();
            size = 0;
        }
        block.push(line);
        size += line.len() + 1;
    }
    if !block.is_empty() {
        events::send(&Event::new(Kind::Text, "").with(&block));
    }
    events::send(&Event::new(Kind::Rule, ""));
}

pub fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte))
}

fn heading(text: &mut String, title: &str) {
    let _ = write!(text, "\n==== {title}\n\n");
}

fn wifi() -> Vec<String> {
    let Ok(entries) = fs::read_dir(CONNECTIONS) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| files::read_text(&entry.path(), TAIL).ok())
        .flat_map(|text| names::wifi_names(&text))
        .filter(|name| !name.trim().is_empty())
        .collect()
}

fn devices() -> Vec<String> {
    let Ok(adapters) = fs::read_dir(BLUETOOTH) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for adapter in adapters.flatten() {
        let Ok(entries) = fs::read_dir(adapter.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_name() == "cache" {
                let cached = fs::read_dir(entry.path()).into_iter().flatten().flatten();
                files.extend(cached.map(|entry| entry.path()));
            } else {
                files.push(entry.path().join("info"));
            }
        }
    }
    files
        .iter()
        .filter_map(|path| files::read_text(path, TAIL).ok())
        .flat_map(|text| names::device_names(&text))
        .collect()
}

fn others_crashes(text: &str, uid: u32) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut hiding = false;
    for line in text.split_inclusive('\n') {
        if hiding && line.starts_with(char::is_whitespace) {
            continue;
        }
        hiding = false;
        let bare = line.trim_end_matches('\n');
        match CRASHED.captures(bare) {
            Some(found) if found[3].parse::<u32>().ok() != Some(uid) => {
                let (head, owner, rest) = (&found[1], &found[3], &found[4]);
                let _ = writeln!(
                    kept,
                    "{head}(another account's program) of user {owner}{rest}"
                );
                hiding = true;
            }
            _ => kept.push_str(line),
        }
    }
    kept
}

fn apt(_: bool, _: u32) -> String {
    let mut text = String::new();
    for (title, path, count) in APT {
        heading(
            &mut text,
            &format!("{title}: {path}, the last {count} lines"),
        );
        match tail(Path::new(path), None, TAIL) {
            Ok(found) => text.push_str(&lines(&found.data, count)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => text.push_str("None.\n"),
            Err(error) => {
                let _ = writeln!(text, "It can't be read: {error}");
            }
        }
    }
    text
}

fn boots(full: bool) -> &'static [(&'static str, &'static str)] {
    if full {
        &[
            ("The start before", "--boot=-1"),
            ("This start", "--boot=0"),
        ]
    } else {
        &[("This start", "--boot=0")]
    }
}

fn system(full: bool, uid: u32) -> String {
    let mut text = String::new();
    let (priority, count) = if full {
        ("--priority=debug", "--lines=30000")
    } else {
        ("--priority=warning", "--lines=3000")
    };
    for (title, boot) in boots(full) {
        heading(&mut text, title);
        let args = [
            "--system",
            boot,
            priority,
            count,
            "--output=short-iso",
            "--no-hostname",
        ];
        text.push_str(&others_crashes(&journal::read(&args).said(), uid));
    }
    text
}

fn ours(full: bool, _: u32) -> String {
    let found = journal::read(&["--system", "--field=SYSLOG_IDENTIFIER"]);
    let mut matches: Vec<String> = found
        .text
        .lines()
        .map(str::trim)
        .filter(|name| name.starts_with("solanum") && safe_name(name))
        .map(|name| format!("SYSLOG_IDENTIFIER={name}"))
        .collect();
    matches.sort();
    matches.dedup();
    if matches.is_empty() {
        return found.said();
    }
    let mut text = String::new();
    for (title, boot) in boots(full) {
        heading(&mut text, title);
        let mut args = vec!["--system", boot, "--lines=5000", "--output=short-iso"];
        args.push("--no-hostname");
        args.extend(matches.iter().map(String::as_str));
        text.push_str(&journal::read(&args).said());
    }
    text
}

pub fn newest(all: Vec<Kept>, most: u64) -> (Vec<Kept>, Vec<Kept>) {
    let mut taken = Vec::new();
    let mut left = Vec::new();
    let mut total = 0;
    for one in all.into_iter().rev() {
        if left.is_empty() && total + one.size <= most {
            total += one.size;
            taken.push(one);
        } else {
            left.push(one);
        }
    }
    taken.reverse();
    (taken, left)
}

fn crash_logs(full: bool, uid: u32) -> io::Result<()> {
    let folder = Folder::open()?;
    let since = SystemTime::now()
        .checked_sub(RECENT)
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let all = folder.kept().into_iter();
    let yours = all.filter(|one| (full || one.when >= since) && folder.yours(&one.name, uid));
    let (taken, left) = newest(yours.collect(), CAP);
    for one in taken {
        if events::stopped() {
            break;
        }
        if let Ok(data) = folder.read(&one.name) {
            let mut text = String::from_utf8_lossy(&data).into_owned();
            if folder::kind(&one.name) == "start" {
                text = starts::for_account(&text, uid);
            }
            send_part(&format!("crash-logs/{}", one.name), &text);
        }
    }
    if !left.is_empty() {
        let size = left
            .iter()
            .map(|one| one.size)
            .sum::<u64>()
            .div_ceil(1 << 20);
        let note = t(
            "The oldest crash logs are left out of this report: %d of them, %d MB.",
            &[&left.len(), &size],
        );
        events::send(&Event::new(Kind::Note, &note));
    }
    Ok(())
}

fn install() {
    let Ok(entries) = fs::read_dir(INSTALL) else {
        return;
    };
    let mut found: Vec<(SystemTime, String)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let info = entry.metadata().ok()?;
            let when = info.modified().ok()?;
            (safe_name(&name) && info.file_type().is_file()).then_some((when, name))
        })
        .collect();
    found.sort_by(|one, other| other.cmp(one));
    for (_, name) in found.into_iter().take(MOST_INSTALL) {
        if events::stopped() {
            break;
        }
        if let Ok(found) = tail(&Path::new(INSTALL).join(&name), None, TAIL) {
            let text = String::from_utf8_lossy(&found.data);
            send_part(&format!("install/{name}"), &text);
        }
    }
}

pub fn report(full: bool, uid: u32) -> io::Result<()> {
    let names = wifi();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    events::send(&Event::new(Kind::Result, WIFI).with(&names));
    let found = devices();
    let found: Vec<&str> = found.iter().map(String::as_str).collect();
    events::send(&Event::new(Kind::Result, DEVICES).with(&found));
    let parts: [(&str, Gather); 3] = [
        ("apt.txt", apt),
        ("journal.txt", system),
        ("solanum.txt", ours),
    ];
    for (name, gather) in parts {
        if events::stopped() {
            return Ok(());
        }
        send_part(name, &gather(full, uid));
    }
    crash_logs(full, uid)?;
    install();
    Ok(())
}
