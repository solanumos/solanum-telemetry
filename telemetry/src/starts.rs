use std::fmt::Write as _;
use std::time::SystemTime;

use serde_json::Value;

use crate::accounts;
use crate::folder::Folder;
use crate::journal::{self, Entry};
use crate::time;

const KERNEL_LINES: &str = "--lines=2000";
const UNIT_LINES: &str = "--lines=30";
const MOST_UNITS: usize = 20;
const FAILED: &str = "==== Services that failed";

pub struct Boot {
    pub id: String,
    pub first: i64,
    pub last: i64,
}

struct Failure {
    unit: String,
    result: String,
    uid: u32,
}

pub fn boot_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn unit_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b":_.\\@-".contains(&byte))
}

pub fn boots() -> Result<Vec<Boot>, String> {
    let read = journal::read(&["--list-boots", "--output=json"]);
    if let Some(problem) = read.problem {
        return Err(format!("journalctl can't list the starts: {problem}"));
    }
    if read.text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let Ok(Value::Array(all)) = serde_json::from_str::<Value>(&read.text) else {
        return Err("journalctl's list of the starts can't be read".to_string());
    };
    Ok(all
        .iter()
        .filter_map(|one| {
            Some(Boot {
                id: one.get("boot_id")?.as_str()?.to_string(),
                first: one.get("first_entry")?.as_i64()?,
                last: one.get("last_entry")?.as_i64()?,
            })
        })
        .filter(|one| boot_id(&one.id))
        .collect())
}

fn name(boot: &Boot) -> String {
    format!("{}-start.txt", time::stamp(time::from_micros(boot.first)))
}

pub fn keep(folder: &Folder, floor: SystemTime) -> Vec<String> {
    let all = match boots() {
        Ok(all) => all,
        Err(problem) => return vec![problem],
    };
    let mut problems = Vec::new();
    for boot in all {
        let ended = time::from_micros(boot.last).min(SystemTime::now());
        let name = name(&boot);
        if ended < floor || !folder.older(&name, ended) {
            continue;
        }
        if let Err(error) = folder.write(&name, start(&boot).as_bytes(), ended) {
            problems.push(format!("{name}: {error}"));
        }
    }
    problems
}

fn start(boot: &Boot) -> String {
    let id = format!("--boot={}", boot.id);
    let mut text = String::new();
    let _ = writeln!(
        text,
        "Started  {}",
        time::local(time::from_micros(boot.first))
    );
    let _ = writeln!(
        text,
        "Until    {}",
        time::local(time::from_micros(boot.last))
    );
    let _ = writeln!(text, "Boot     {}", boot.id);
    let kernel = journal::read(&[
        "-k",
        &id,
        "--grep=^Linux version",
        "--output=cat",
        "--lines=1",
    ]);
    if kernel.problem.is_none() && !kernel.text.trim().is_empty() {
        let _ = writeln!(text, "Kernel   {}", kernel.text.trim());
    }
    text.push_str("\n==== The kernel's errors and warnings\n\n");
    let errors = [
        "-k",
        &id,
        "--priority=warning",
        KERNEL_LINES,
        "--output=short-iso",
        "--no-hostname",
    ];
    text.push_str(&journal::read(&errors).said());
    let _ = write!(text, "\n{FAILED}\n\n");
    text.push_str(&failed(&id));
    text
}

fn owner(header: &str) -> Option<u32> {
    let (_, rest) = header.split_once(" (user ")?;
    rest.split_once("): ")?.0.parse().ok()
}

pub fn for_account(text: &str, uid: u32) -> String {
    let mut kept = String::with_capacity(text.len());
    let (mut failures, mut hiding) = (false, false);
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches('\n');
        if bare.starts_with("==== ") {
            failures = bare == FAILED;
            hiding = false;
        } else if failures && !bare.starts_with(' ') {
            hiding = owner(bare).is_some_and(|owner| owner != uid);
        } else if hiding {
            continue;
        }
        kept.push_str(line);
    }
    kept
}

fn failed(id: &str) -> String {
    let matched = format!("MESSAGE_ID={}", journal::UNIT_FAILED);
    let fields = "--output-fields=UNIT,USER_UNIT,UNIT_RESULT,_UID";
    let read = journal::read(&[id, "--output=json", fields, &matched]);
    if read.problem.is_some() {
        return read.said();
    }
    let found = failures(&read.entries());
    if found.is_empty() {
        return "None.\n".to_string();
    }
    let mut text = String::new();
    for one in found.iter().take(MOST_UNITS) {
        if one.uid == 0 {
            let _ = writeln!(text, "{}: {}", one.unit, one.result);
        } else {
            let _ = writeln!(text, "{} (user {}): {}", one.unit, one.uid, one.result);
        }
        let lines = journal::read(&unit_log(id, one)).said();
        let _ = writeln!(text, "  {}\n", lines.trim_end().replace('\n', "\n  "));
    }
    text
}

fn failures(entries: &[Entry]) -> Vec<Failure> {
    let mut found: Vec<Failure> = Vec::new();
    for entry in entries {
        let Ok(uid) = journal::field(entry, "_UID").parse::<u32>() else {
            continue;
        };
        if uid != 0 && !accounts::HUMAN.contains(&uid) {
            continue;
        }
        let unit = journal::field(entry, if uid == 0 { "UNIT" } else { "USER_UNIT" });
        if !unit_name(&unit)
            || found
                .iter()
                .any(|seen| seen.unit == unit && seen.uid == uid)
        {
            continue;
        }
        let result = journal::field(entry, "UNIT_RESULT");
        found.push(Failure { unit, result, uid });
    }
    found
}

fn unit_log(id: &str, one: &Failure) -> Vec<String> {
    let mut args: Vec<String> = [id, UNIT_LINES, "--output=short-iso", "--no-hostname"]
        .map(String::from)
        .to_vec();
    if one.uid == 0 {
        args.push(format!("--unit={}", one.unit));
    } else {
        let owner = format!("_UID={}", one.uid);
        args.push(format!("_SYSTEMD_USER_UNIT={}", one.unit));
        args.push(owner.clone());
        args.push("+".to_string());
        args.push(format!("USER_UNIT={}", one.unit));
        args.push(owner);
    }
    args
}
