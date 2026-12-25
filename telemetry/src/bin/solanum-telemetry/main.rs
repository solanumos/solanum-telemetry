mod report;
mod screen;

use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

use serde_json::{Value, json};
use solanum_common::events::{self, Ending, Events, Kind};
use solanum_common::print::{self, Told};
use solanum_common::privilege::{self, DISMISSED, NOT_ALLOWED, Root};
use solanum_common::words::{self, t};
use solanum_common::{log, run, tui};
use solanum_telemetry::folder;
use solanum_telemetry::settings::Settings;
use solanum_telemetry::time;

const PROGRAM: &str = "solanum-telemetry";
const HELP: &str = "\
solanum-telemetry: a report of what went wrong, and the crash logs behind it

Nothing is sent: a report is a zip for you to read and to send yourself.

Usage: solanum-telemetry [COMMAND]

  (no command)            open the Check page in Settings, or in the terminal
  --tui                   open it in this terminal

A report
  report                  make one in your home folder, with addresses masked
    --full                with the start before this one, and more of each log
    --to FOLDER           in another folder
    --raw                 with nothing masked; don't post that one

Crash logs
  crashes                 the ones that are kept
  show NAME               read one
  forget                  delete them all, now

How they're kept
  keep                    whether they are, how long and in how much room
  keep on | off           keep them, or don't: off deletes the ones kept so far
  keep days N             delete them after N days
  keep space MB           when they take more, the oldest go first

For other programs
  --json                  crashes and keep as JSON; crashes --json --logs holds
                          each log's text too
  --events                report, forget and keep as they go";

pub struct Listed {
    pub name: String,
    pub kind: String,
    pub when: i64,
    pub size: u64,
    pub text: Option<String>,
}

pub fn root(action: &str, verb: &str, args: &[&str]) -> Root {
    let root = privilege::root("telemetry").verb(verb, args);
    if action == verb {
        root
    } else {
        root.action(action)
    }
}

pub fn helper(action: &str, verb: &str, args: &[&str]) -> io::Result<Events> {
    root(action, verb, args).run()
}

pub fn why(ending: &Ending) -> String {
    match ending.code {
        Some(DISMISSED) => t("The administrator's password was dismissed", &[]),
        Some(NOT_ALLOWED) => t("An administrator's password wasn't given", &[]),
        _ if !ending.errors.trim().is_empty() => ending.errors.trim().to_string(),
        _ => ending.to_string(),
    }
}

pub fn reason(ending: &Ending) -> String {
    match ending.code {
        Some(DISMISSED | NOT_ALLOWED) => why(ending),
        _ => t("The helper stopped", &[]),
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
    let mut out = Told::new();
    for event in events.by_ref() {
        told |= event.kind == Kind::Fail;
        if out.heard(&event) {
            continue;
        }
        match event.kind {
            Kind::Ok | Kind::Done | Kind::Note | Kind::Text => println!("{}", event.text),
            Kind::Warn | Kind::Fail => eprintln!("{}", event.text),
            _ => {}
        }
    }
    let ending = events.end();
    out.end(ending.ok());
    finish(&ending, told)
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

pub fn listed(logs: bool) -> Result<Vec<Listed>, ExitCode> {
    let args: &[&str] = if logs { &["logs"] } else { &[] };
    let mut events = helper("gather", "list", args).map_err(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })?;
    let mut found: Vec<Listed> = Vec::new();
    let mut part: Option<usize> = None;
    let mut told = false;
    for event in events.by_ref() {
        match (event.kind, &event.items[..]) {
            (Kind::Result, [kind, when, size]) => found.push(Listed {
                name: event.text.clone(),
                kind: kind.clone(),
                when: when.parse().unwrap_or(0),
                size: size.parse().unwrap_or(0),
                text: None,
            }),
            (Kind::Rule, _) => {
                part = found.iter().position(|one| one.name == event.text);
                if let Some(at) = part {
                    found[at].text = Some(String::new());
                }
            }
            (Kind::Text, lines) => {
                if let Some(at) = part {
                    let text = found[at].text.get_or_insert_with(String::new);
                    for line in lines {
                        text.push_str(line);
                        text.push('\n');
                    }
                }
            }
            (Kind::Fail, _) => {
                eprintln!("{}", event.text);
                told = true;
            }
            _ => {}
        }
    }
    let ending = events.end();
    if ending.ok() {
        Ok(found)
    } else {
        Err(finish(&ending, told))
    }
}

fn program(one: &Listed) -> Option<&str> {
    let rest = one.name.get(16..)?.strip_prefix("-crash-")?;
    Some(rest.rsplit_once('-')?.0)
}

fn crashes(json: bool, logs: bool) -> ExitCode {
    let all = match listed(logs) {
        Ok(all) => all,
        Err(code) => return code,
    };
    if json {
        let all: Vec<Value> = all
            .iter()
            .map(|one| {
                let mut each = json!({
                    "name": one.name, "kind": one.kind, "when": one.when, "size": one.size,
                });
                if let Some(program) = program(one) {
                    each["program"] = Value::from(program);
                }
                if let Some(text) = &one.text {
                    each["text"] = Value::from(text.as_str());
                }
                each
            })
            .collect();
        println!("{}", Value::Array(all));
        return ExitCode::SUCCESS;
    }
    if all.is_empty() {
        println!("{}", t("No crash logs are kept.", &[]));
        return ExitCode::SUCCESS;
    }
    let rows = all.iter().map(|one| {
        let when = match print::lit() {
            true => print::when(one.when),
            false => time::local(time::from_micros(one.when.saturating_mul(1_000_000))),
        };
        let size = format!("{:>6} KB", one.size.div_ceil(1024));
        vec![when, one.kind.clone(), size, one.name.clone()]
    });
    print::columns(0, &rows.collect::<Vec<_>>());
    if print::lit() {
        println!();
        print::aside(0, &t("solanum-telemetry show NAME reads one", &[]));
    }
    ExitCode::SUCCESS
}

fn show(name: &str) -> ExitCode {
    if !folder::named(name) {
        eprintln!("{}", t("%s isn't a crash log's name", &[&name]));
        return ExitCode::from(2);
    }
    let mut events = match helper("gather", "show", &[name]) {
        Ok(events) => events,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let mut out = io::stdout().lock();
    let mut told = false;
    for event in events.by_ref() {
        match event.kind {
            Kind::Text => {
                for line in &event.items {
                    let _ = writeln!(out, "{line}");
                }
            }
            Kind::Fail => {
                eprintln!("{}", event.text);
                told = true;
            }
            _ => {}
        }
    }
    finish(&events.end(), told)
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
    let rows = [
        (t("Keep crash logs", &[]), on),
        (
            t("Delete crash logs after", &[]),
            t("%d days", &[&settings.days]),
        ),
        (
            t("Most space for crash logs", &[]),
            t("%d MB", &[&settings.space]),
        ),
    ];
    print::pairs(0, &rows);
    ExitCode::SUCCESS
}

fn none() -> ExitCode {
    if env::var_os("WAYLAND_DISPLAY").is_some() {
        match run::detach("solanum-settings", &["open", "check"]) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
            Err(_) => {}
        }
    }
    if tui::usable() {
        return screen::open();
    }
    misused(&[])
}

fn misused(words: &[&str]) -> ExitCode {
    print::misused(PROGRAM, &t(HELP, &[]), words);
    ExitCode::from(2)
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
        [] if !relayed => none(),
        ["--tui"] => screen::open(),
        ["-h" | "--help"] => {
            print::help(&t(HELP, &[]));
            ExitCode::SUCCESS
        }
        ["report", ref rest @ ..] => report::run(rest).unwrap_or_else(|| misused(&words)),
        ["crashes"] => crashes(false, false),
        ["crashes", "--json"] => crashes(true, false),
        ["crashes", "--json", "--logs"] => crashes(true, true),
        ["show", name] => show(name),
        ["forget"] => run_helper("forget", "forget", &[], relayed),
        ["keep"] => kept(false),
        ["keep", "--json"] => kept(true),
        ["keep", verb @ ("on" | "off")] => run_helper("keep", verb, &[], relayed),
        ["keep", verb @ ("days" | "space"), value] => run_helper("keep", verb, &[value], relayed),
        _ => misused(&words),
    }
}
