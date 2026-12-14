use std::fmt::Write as _;
use std::time::{Duration, SystemTime};

use crate::crash::{self, Crash};
use crate::folder::{self, Folder};
use crate::journal::{self, Entry};
use crate::time;

const FIELDS: &str = "--output-fields=MESSAGE,COREDUMP_PID,COREDUMP_UID,COREDUMP_COMM,\
COREDUMP_EXE,COREDUMP_SIGNAL_NAME,COREDUMP_UNIT,COREDUMP_USER_UNIT,_UID,_SYSTEMD_UNIT";
const SUMMARY_MOST: usize = 256 << 10;
const HOURLY: usize = 3;
const HOUR: Duration = Duration::from_secs(60 * 60);

struct Seen {
    program: String,
    uid: Option<u32>,
    when: SystemTime,
}

pub fn cursor(text: &str) -> bool {
    !text.is_empty()
        && text.split(';').all(|part| {
            let bytes = part.as_bytes();
            bytes.len() > 2
                && bytes[0].is_ascii_lowercase()
                && bytes[1] == b'='
                && bytes[2..]
                    .iter()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
}

pub fn safe(name: &str) -> String {
    name.chars()
        .map(|letter| match letter {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '+' | '-' => letter,
            _ => '_',
        })
        .collect()
}

fn cut(text: &str, most: usize) -> (&str, bool) {
    if text.len() <= most {
        return (text, false);
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

fn summary(crash: &Crash, entry: &Entry, when: SystemTime) -> String {
    let mut text = format!("Program  {}, process {}\n", crash.program, crash.pid);
    let fields = [
        ("Signal", "COREDUMP_SIGNAL_NAME"),
        ("User", "COREDUMP_UID"),
        ("Path", "COREDUMP_EXE"),
        ("Unit", "COREDUMP_UNIT"),
        ("Unit", "COREDUMP_USER_UNIT"),
        ("Boot", "_BOOT_ID"),
    ];
    for (label, field) in fields {
        let value = journal::field(entry, field);
        if !value.trim().is_empty() {
            let _ = writeln!(text, "{label:<8} {}", value.trim());
        }
    }
    let _ = writeln!(text, "When     {}\n", time::local(when));
    let message = journal::field(entry, "MESSAGE");
    let (message, cut_short) = cut(&message, SUMMARY_MOST);
    text.push_str(message.trim_end_matches('\n'));
    text.push_str(if cut_short { "\n…\n" } else { "\n" });
    text
}

pub fn program(name: &str) -> Option<&str> {
    let rest = name.get(16..)?.strip_prefix("-crash-")?;
    Some(rest.rsplit_once('-')?.0)
}

fn seen(folder: &Folder) -> Vec<Seen> {
    folder
        .kept()
        .into_iter()
        .filter(|one| folder::kind(&one.name) == "crash")
        .filter_map(|one| {
            Some(Seen {
                program: program(&one.name)?.to_string(),
                uid: folder.owner(&one.name),
                when: one.when,
            })
        })
        .collect()
}

fn often(seen: &[Seen], program: &str, uid: Option<u32>, when: SystemTime) -> bool {
    let within = |at: SystemTime| when.duration_since(at).is_ok_and(|since| since < HOUR);
    let count = seen
        .iter()
        .filter(|one| one.program == program && one.uid == uid && within(one.when))
        .count();
    count >= HOURLY
}

fn keep_one(
    folder: &Folder,
    entry: &Entry,
    floor: SystemTime,
    seen: &mut Vec<Seen>,
) -> Result<(), String> {
    let Some(crash) = crash::crash(entry) else {
        return Ok(());
    };
    let Ok(micros) = journal::field(entry, "__REALTIME_TIMESTAMP").parse::<i64>() else {
        return Ok(());
    };
    let when = time::from_micros(micros);
    let stamp = time::stamp(when);
    let program = safe(&crash.program);
    let name = format!("{stamp}-crash-{program}-{}.txt", crash.pid);
    let uid = journal::field(entry, "COREDUMP_UID").parse().ok();
    if when < floor || folder.has(&name) || often(seen, &program, uid, when) {
        return Ok(());
    }
    folder
        .write(&name, summary(&crash, entry, when).as_bytes(), when)
        .map_err(|error| format!("{name}: {error}"))?;
    seen.push(Seen { program, uid, when });
    Ok(())
}

pub fn keep(folder: &Folder, floor: SystemTime) -> Vec<String> {
    let from = match folder.cursor() {
        Some(cursor) => format!("--after-cursor={cursor}"),
        None => format!("--since=@{}", time::seconds(floor)),
    };
    let matched = format!("MESSAGE_ID={}", journal::COREDUMP);
    let read = journal::read(&["--all", "--output=json", FIELDS, &from, &matched]);
    let mut problems = Vec::new();
    if let Some(problem) = &read.problem {
        problems.push(format!("journalctl can't list the crashes: {problem}"));
    }
    let mut seen = seen(folder);
    let mut last = None;
    for entry in read.entries() {
        if let Err(problem) = keep_one(folder, &entry, floor, &mut seen) {
            problems.push(problem);
            break;
        }
        let at = journal::field(&entry, "__CURSOR");
        if cursor(&at) {
            last = Some(at);
        }
    }
    if let Some(last) = last {
        if let Err(error) = folder.set_cursor(&last) {
            problems.push(format!("the crashes' cursor: {error}"));
        }
    }
    problems
}
