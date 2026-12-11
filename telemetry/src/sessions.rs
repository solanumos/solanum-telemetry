use std::time::SystemTime;

use crate::accounts;
use crate::folder::Folder;
use crate::tail::tail;
use crate::time;

const TAIL: u64 = 1 << 20;
pub const LOGS: [&str; 2] = [
    ".local/state/solanum/session/sway.log",
    ".local/state/solanum/session/sway.log.1",
];

pub fn keep(folder: &Folder, floor: SystemTime) -> Vec<String> {
    let mut problems = Vec::new();
    for person in accounts::people() {
        for log in LOGS {
            let Ok(found) = tail(&person.home.join(log), Some(person.uid), TAIL) else {
                continue;
            };
            let (Ok(born), Ok(changed)) = (found.info.created(), found.info.modified()) else {
                continue;
            };
            let changed = changed.min(SystemTime::now());
            let name = format!("{}-session-{}.log", time::stamp(born), person.uid);
            if changed < floor || !folder.older(&name, changed) {
                continue;
            }
            if let Err(error) = folder.write(&name, &found.data, changed) {
                problems.push(format!("{name}: {error}"));
            }
        }
    }
    problems
}
