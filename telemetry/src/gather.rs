use std::fmt::Write as _;
use std::io;
use std::path::Path;

use solanum_common::events::{self, Event, Kind};

use crate::journal;
use crate::tail::{lines, tail};

const LINE: usize = 8 << 10;
const TAIL: u64 = 1 << 20;
const APT: [(&str, &str, usize); 2] = [
    (
        "What apt installed, removed and updated",
        "/var/log/apt/history.log",
        200,
    ),
    ("What dpkg said", "/var/log/apt/term.log", 400),
];

type Gather = fn(bool) -> String;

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
    for line in text.lines() {
        events::send(&Event::new(Kind::Text, cut(line)));
    }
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

fn apt(_: bool) -> String {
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

fn system(full: bool) -> String {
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
        text.push_str(&journal::read(&args).said());
    }
    text
}

fn ours(full: bool) -> String {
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

pub fn report(full: bool) -> io::Result<()> {
    let parts: [(&str, Gather); 3] = [
        ("apt.txt", apt),
        ("journal.txt", system),
        ("solanum.txt", ours),
    ];
    for (name, gather) in parts {
        if events::stopped() {
            return Ok(());
        }
        send_part(name, &gather(full));
    }
    Ok(())
}
