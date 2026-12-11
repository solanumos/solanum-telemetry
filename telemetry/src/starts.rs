use std::fmt::Write as _;
use std::time::SystemTime;

use serde_json::Value;

use crate::folder::Folder;
use crate::journal;
use crate::time;

const KERNEL_LINES: &str = "--lines=2000";

pub struct Boot {
    pub id: String,
    pub first: i64,
    pub last: i64,
}

pub fn boot_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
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
    text
}
