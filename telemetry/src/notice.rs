use std::collections::HashMap;
use std::time::{Duration, Instant};

use solanum_common::words::t;

pub const WINDOW: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
pub struct Limit {
    shown: HashMap<String, Instant>,
    missed: HashMap<String, u32>,
}

impl Limit {
    pub fn take(&mut self, program: &str, now: Instant) -> Option<u32> {
        let recent = self
            .shown
            .get(program)
            .is_some_and(|last| now.saturating_duration_since(*last) < WINDOW);
        if recent {
            *self.missed.entry(program.to_string()).or_default() += 1;
            return None;
        }
        self.shown.insert(program.to_string(), now);
        Some(self.missed.remove(program).unwrap_or(0))
    }

    pub fn unshown(&mut self, program: &str, missed: u32) {
        self.shown.remove(program);
        *self.missed.entry(program.to_string()).or_default() += missed + 1;
    }
}

pub fn summary(program: &str) -> String {
    t("%s stopped unexpectedly", &[&program])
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
