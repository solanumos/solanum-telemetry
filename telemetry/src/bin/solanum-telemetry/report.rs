use std::path::PathBuf;
use std::process::ExitCode;
use std::time::SystemTime;

use solanum_common::events::{self, Event, Kind};
use solanum_common::paths;
use solanum_common::words::t;
use solanum_telemetry::mask;
use solanum_telemetry::names::Names;
use solanum_telemetry::pack::{self, Part};
use solanum_telemetry::{report, time};

type Make = fn(bool) -> String;

#[derive(Default)]
struct Asked {
    full: bool,
    raw: bool,
    to: Option<PathBuf>,
    events: bool,
}

struct Steps {
    events: bool,
}

impl Steps {
    fn say(&self, kind: Kind, text: &str) {
        if self.events {
            events::send(&Event::new(kind, text));
        } else if matches!(kind, Kind::Warn | Kind::Fail | Kind::Skip) {
            eprintln!("{text}");
        } else {
            println!("{text}");
        }
    }

    fn stopped(&self) -> ExitCode {
        self.say(Kind::Fail, &t("It was stopped, so no report was made", &[]));
        ExitCode::FAILURE
    }
}

fn asked(rest: &[&str]) -> Option<Asked> {
    let mut asked = Asked::default();
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match *word {
            "--full" => asked.full = true,
            "--raw" => asked.raw = true,
            "--events" => asked.events = true,
            "--to" => asked.to = Some(PathBuf::from(words.next()?)),
            _ => return None,
        }
    }
    Some(asked)
}

fn readme(asked: &Asked, notes: &[String]) -> String {
    let first = if asked.raw {
        t(
            "RAW: nothing in this report is masked. It holds addresses, names, titles and serial numbers. Don't post it.",
            &[],
        )
    } else {
        t(
            "Read it before you post it: the masks hide addresses, titles, serial numbers and the names they know, but the logs can still hold other accounts' names, file names and other private details.",
            &[],
        )
    };
    let made = time::local(SystemTime::now());
    let mut text = format!("{first}\n\n");
    text.push_str(&t(
        "A report from solanum-telemetry, made %s. Nothing was sent: this zip is yours to read and to send yourself.",
        &[&made],
    ));
    text.push_str("\n\n");
    text.push_str(&t("What's in it:", &[]));
    text.push('\n');
    let rows = [
        ("system.txt", "the system, its packages and its hardware"),
        (
            "desktop.txt",
            "Sway's windows by program, its outputs and inputs, your units, the bar's log and Sway's log",
        ),
        ("your-journal.txt", "your journal"),
        ("apt.txt", "what apt and dpkg did"),
        ("journal.txt", "the system's journal"),
        ("solanum.txt", "what Solanum's own programs said"),
        (
            "crash-logs/",
            "each start's kernel errors and failed services, each crash and each login's Sway log",
        ),
        ("install/", "the installer's logs"),
    ];
    for (name, what) in rows {
        text.push_str(&format!("  {name:<18} {}\n", t(what, &[])));
    }
    for note in notes {
        text.push_str(&format!("\n{note}\n"));
    }
    text
}

pub fn run(rest: &[&str]) -> ExitCode {
    let Some(asked) = asked(rest) else {
        eprintln!("usage: solanum-telemetry report [--full] [--raw] [--to FOLDER] [--events]");
        return ExitCode::from(2);
    };
    let steps = Steps {
        events: asked.events,
    };
    let folder = asked.to.clone().unwrap_or_else(paths::home);
    if !folder.is_dir() {
        steps.say(Kind::Fail, &t("%s isn't a folder", &[&folder.display()]));
        return ExitCode::FAILURE;
    }
    let mut parts = Vec::new();
    let yours: [(&str, Make); 3] = [
        ("system.txt", |_| report::system()),
        ("desktop.txt", |_| report::desktop()),
        ("your-journal.txt", report::journal),
    ];
    for (name, make) in yours {
        if events::stopped() {
            return steps.stopped();
        }
        parts.push(Part::new(name, make(asked.full)));
        steps.say(Kind::Ok, name);
    }
    if !asked.raw {
        let names = Names::new(unsafe { libc::getuid() }, &[]);
        for part in &mut parts {
            part.text = names.hide(&mask::hide(&part.text));
        }
    }
    parts.insert(0, Part::new("README.txt", readme(&asked, &[])));
    match pack::pack(&folder, asked.raw, &parts) {
        Ok(path) => {
            let path = path.display().to_string();
            if asked.events {
                steps.say(Kind::Result, &path);
            } else {
                steps.say(Kind::Result, &t("Saved %s", &[&path]));
            }
            let last = if asked.raw {
                t("Nothing in it is masked. Don't post it.", &[])
            } else {
                t(
                    "Read it before you post it: the logs can still hold other accounts' names, file names and other private details.",
                    &[],
                )
            };
            steps.say(Kind::Done, &last);
            ExitCode::SUCCESS
        }
        Err(error) => {
            let shown = folder.display().to_string();
            steps.say(
                Kind::Fail,
                &t("The zip can't be written in %s: %s", &[&shown, &error]),
            );
            ExitCode::FAILURE
        }
    }
}
