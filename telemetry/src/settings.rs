use std::io;
use std::ops::RangeInclusive;
use std::path::Path;

use solanum_common::fs;

pub const FILE: &str = "/etc/solanum/telemetry.conf";
pub const DAYS: RangeInclusive<u64> = 1..=3650;
pub const SPACE: RangeInclusive<u64> = 10..=100_000;
const MOST: u64 = 64 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub on: bool,
    pub days: u64,
    pub space: u64,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            on: true,
            days: 30,
            space: 100,
        }
    }
}

impl Settings {
    pub fn read() -> Settings {
        let mut settings = Settings::default();
        let Ok(text) = fs::read_text(Path::new(FILE), MOST) else {
            return settings;
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let number = value.trim().parse::<u64>().ok();
            match (key.trim(), value.trim()) {
                ("keep", "yes") => settings.on = true,
                ("keep", "no") => settings.on = false,
                ("days", _) => {
                    settings.days = number.filter(|n| DAYS.contains(n)).unwrap_or(settings.days)
                }
                ("space", _) => {
                    settings.space = number
                        .filter(|n| SPACE.contains(n))
                        .unwrap_or(settings.space)
                }
                _ => {}
            }
        }
        settings
    }

    pub fn save(&self) -> io::Result<()> {
        let text = format!(
            "keep={}\ndays={}\nspace={}\n",
            if self.on { "yes" } else { "no" },
            self.days,
            self.space
        );
        let path = Path::new(FILE);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        fs::install(path, text.as_bytes(), 0o644)
    }

    pub fn bytes(&self) -> u64 {
        self.space << 20
    }
}
