use crate::journal::{self, Entry};

const DELETED: &str = " (deleted)";
const LONGEST: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crash {
    pub pid: u32,
    pub program: String,
}

pub fn coredump_unit(unit: &str) -> bool {
    unit.strip_prefix("systemd-coredump@")
        .and_then(|rest| rest.strip_suffix(".service"))
        .is_some_and(|middle| !middle.is_empty() && !middle.contains('/'))
}

fn printable(text: &str) -> String {
    let clean: String = text.chars().filter(|letter| !letter.is_control()).collect();
    if clean.chars().count() <= LONGEST {
        return clean;
    }
    let kept: String = clean.chars().take(LONGEST).collect();
    format!("{kept}…")
}

pub fn program(exe: &str, comm: &str) -> String {
    let exe = exe.strip_suffix(DELETED).unwrap_or(exe);
    match exe.rsplit('/').next() {
        Some(base) if !base.is_empty() => printable(base),
        _ => printable(comm),
    }
}

pub fn crash(entry: &Entry) -> Option<Crash> {
    if !coredump_unit(&journal::field(entry, "_SYSTEMD_UNIT")) {
        return None;
    }
    let pid = journal::field(entry, "COREDUMP_PID").parse::<u32>().ok()?;
    let exe = journal::field(entry, "COREDUMP_EXE");
    let program = program(&exe, &journal::field(entry, "COREDUMP_COMM"));
    (pid > 0 && !program.is_empty()).then_some(Crash { pid, program })
}
