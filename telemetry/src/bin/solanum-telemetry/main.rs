use std::env;
use std::io;
use std::process::ExitCode;

use serde_json::json;
use solanum_common::events::{self, Ending, Events, Kind};
use solanum_common::log;
use solanum_common::privilege::{self, DISMISSED, NOT_ALLOWED};
use solanum_common::words::{self, t};
use solanum_telemetry::settings::Settings;

const USAGE: &str = "usage: solanum-telemetry [--tui]
       solanum-telemetry report [--full] [--raw] [--to FOLDER] [--events]
       solanum-telemetry crashes [--json]
       solanum-telemetry show NAME
       solanum-telemetry forget [--events]
       solanum-telemetry keep [--json]
       solanum-telemetry keep on|off|days N|space MB [--events]

Nothing is sent: a report is a zip for you to read and send yourself.";

pub fn helper(action: &str, verb: &str, args: &[&str]) -> io::Result<Events> {
    let root = privilege::root("telemetry").verb(verb, args);
    if action == verb {
        root.run()
    } else {
        root.action(action).run()
    }
}

pub fn why(ending: &Ending) -> String {
    match ending.code {
        Some(DISMISSED) => t("The administrator's password was dismissed", &[]),
        Some(NOT_ALLOWED) => t("An administrator's password wasn't given", &[]),
        _ if !ending.errors.trim().is_empty() => ending.errors.trim().to_string(),
        _ => ending.to_string(),
    }
}

fn code(ending: &Ending) -> ExitCode {
    let code = ending
        .code
        .and_then(|code| u8::try_from(code).ok())
        .filter(|code| *code != 0)
        .unwrap_or(1);
    ExitCode::from(code)
}

fn finish(ending: &Ending, told: bool) -> ExitCode {
    if ending.ok() {
        return ExitCode::SUCCESS;
    }
    if !told {
        eprintln!("{}", why(ending));
    }
    code(ending)
}

fn working(events: Events, relayed: bool) -> ExitCode {
    if relayed {
        return match events::relay(events) {
            Ok(()) => ExitCode::SUCCESS,
            Err(ending) => code(&ending),
        };
    }
    let mut events = events;
    let mut told = false;
    for event in events.by_ref() {
        match event.kind {
            Kind::Ok | Kind::Done | Kind::Note | Kind::Text => println!("{}", event.text),
            Kind::Warn | Kind::Fail => {
                eprintln!("{}", event.text);
                told |= event.kind == Kind::Fail;
            }
            _ => {}
        }
    }
    finish(&events.end(), told)
}

fn run_helper(action: &str, verb: &str, args: &[&str], relayed: bool) -> ExitCode {
    match helper(action, verb, args) {
        Ok(events) => working(events, relayed),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn kept(json: bool) -> ExitCode {
    let settings = Settings::read();
    if json {
        let shown = json!({"keep": settings.on, "days": settings.days, "space": settings.space});
        println!("{shown}");
        return ExitCode::SUCCESS;
    }
    let on = if settings.on {
        t("on", &[])
    } else {
        t("off", &[])
    };
    println!("{}", t("Keep crash logs: %s", &[&on]));
    println!("{}", t("Delete them after: %d days", &[&settings.days]));
    println!("{}", t("Space for them: %d MB", &[&settings.space]));
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    log::start("solanum-telemetry");
    words::start("solanum-telemetry");
    let args: Vec<String> = env::args().skip(1).collect();
    let mut words: Vec<&str> = args.iter().map(String::as_str).collect();
    let relayed = words.first() != Some(&"report") && words.last() == Some(&"--events");
    if relayed {
        words.pop();
    }
    match words[..] {
        ["-h" | "--help"] => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        ["forget"] => run_helper("forget", "forget", &[], relayed),
        ["keep"] => kept(false),
        ["keep", "--json"] => kept(true),
        ["keep", verb @ ("on" | "off")] => run_helper("keep", verb, &[], relayed),
        ["keep", verb @ ("days" | "space"), value] => run_helper("keep", verb, &[value], relayed),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
