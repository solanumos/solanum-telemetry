use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use solanum_common::fs;
use solanum_common::words::t;

use crate::time;

pub const WINDOW: Duration = Duration::from_secs(60 * 60);
pub const BURST: Duration = Duration::from_secs(10 * 60);
pub const MOST: usize = 3;
const STATE: u64 = 64 << 10;

pub enum Tell {
    Program(u32),
    Others,
}

#[derive(Default)]
pub struct Limit {
    shown: HashMap<String, SystemTime>,
    missed: HashMap<String, u32>,
    recent: VecDeque<SystemTime>,
    others: Option<SystemTime>,
    path: Option<PathBuf>,
}

fn within(at: SystemTime, now: SystemTime, window: Duration) -> bool {
    now.duration_since(at).map_or(true, |since| since < window)
}

fn seconds(at: SystemTime) -> u64 {
    u64::try_from(time::seconds(at)).unwrap_or(0)
}

impl Limit {
    pub fn load(path: Option<PathBuf>) -> Limit {
        let mut limit = Limit {
            path,
            ..Limit::default()
        };
        let read = limit.path.as_deref().map(|path| fs::read_text(path, STATE));
        let Some(Ok(text)) = read else {
            return limit;
        };
        for line in text.lines() {
            let mut fields = line.splitn(3, '\t');
            let (Some(kind), Some(Ok(seconds))) = (fields.next(), fields.next().map(str::parse))
            else {
                continue;
            };
            let at = UNIX_EPOCH + Duration::from_secs(seconds);
            match (kind, fields.next()) {
                ("shown", Some(program)) => {
                    limit.shown.insert(program.to_string(), at);
                }
                ("recent", None) => limit.recent.push_back(at),
                ("others", None) => limit.others = Some(at),
                _ => {}
            }
        }
        limit
    }

    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let mut text = String::new();
        for (program, at) in &self.shown {
            let _ = writeln!(text, "shown\t{}\t{program}", seconds(*at));
        }
        for at in &self.recent {
            let _ = writeln!(text, "recent\t{}", seconds(*at));
        }
        if let Some(at) = self.others {
            let _ = writeln!(text, "others\t{}", seconds(at));
        }
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = fs::install(path, text.as_bytes(), 0o600);
    }

    fn forget_old(&mut self, now: SystemTime) {
        self.shown.retain(|_, at| within(*at, now, WINDOW));
        self.recent.retain(|at| within(*at, now, BURST));
        if self.others.is_some_and(|at| !within(at, now, BURST)) {
            self.others = None;
        }
    }

    pub fn take(&mut self, program: &str, now: SystemTime) -> Option<Tell> {
        self.forget_old(now);
        if self.shown.contains_key(program) {
            *self.missed.entry(program.to_string()).or_default() += 1;
            return None;
        }
        self.shown.insert(program.to_string(), now);
        let told = if self.recent.len() < MOST {
            self.recent.push_back(now);
            Some(Tell::Program(self.missed.remove(program).unwrap_or(0)))
        } else if self.others.is_none() {
            self.others = Some(now);
            Some(Tell::Others)
        } else {
            None
        };
        self.save();
        told
    }

    pub fn unshown(&mut self, program: &str, missed: u32) {
        self.shown.remove(program);
        *self.missed.entry(program.to_string()).or_default() += missed + 1;
        self.save();
    }
}

pub fn summary(program: &str) -> String {
    t("%s stopped unexpectedly", &[&program])
}

pub fn others() -> String {
    t("Other programs stopped unexpectedly", &[])
}

pub fn kept(days: u64) -> String {
    t(
        "Crash logs are kept on this computer for %d days; you can change that there.",
        &[&days],
    )
}

pub fn body(missed: u32) -> String {
    let hint = t("Click it to see what happened.", &[]);
    match missed {
        0 => hint,
        1 => format!(
            "{} {hint}",
            t("It stopped once more since the last notice.", &[])
        ),
        _ => format!(
            "{} {hint}",
            t(
                "It stopped %d more times since the last notice.",
                &[&missed]
            )
        ),
    }
}
