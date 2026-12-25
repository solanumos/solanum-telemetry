use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime};

use solanum_common::events::{self, Event, Kind};
use solanum_common::paths;
use solanum_common::print::{self, Told, folded};
use solanum_common::words::t;
use solanum_telemetry::gather::{DEVICES, WIFI, safe_name};
use solanum_telemetry::mask;
use solanum_telemetry::names::Names;
use solanum_telemetry::pack::{self, Part};
use solanum_telemetry::{report, time};

use crate::{helper, reason, refused, why};

const TICK: Duration = Duration::from_millis(100);
const QUIET: Duration = Duration::from_secs(30);

const PARTS: [(&str, &str); 8] = [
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
        "each start's kernel errors and failed services, your crashes and your logins' Sway logs",
    ),
    ("install/", "the installer's logs"),
];

type Make = fn(bool) -> String;

#[derive(Default)]
struct Asked {
    full: bool,
    raw: bool,
    to: Option<PathBuf>,
    events: bool,
    page: bool,
}

struct Steps {
    events: bool,
    page: bool,
    told: RefCell<Told>,
    part: RefCell<String>,
}

impl Steps {
    fn said(&self, kind: Kind, text: &str) -> bool {
        !self.events && self.told.borrow_mut().heard(&Event::new(kind, text))
    }

    fn part(&self, name: &str) {
        if self.events || !print::lit() {
            return self.say(Kind::Ok, name);
        }
        let what = PARTS.iter().find(|(part, _)| name.starts_with(part));
        let what = what.map_or(name.to_string(), |(_, what)| {
            let what = t(what, &[]);
            let mut letters = what.chars();
            let first = letters.next().into_iter().flat_map(char::to_uppercase);
            first.chain(letters).collect()
        });
        if self.part.replace(what.clone()) != what {
            self.said(Kind::Ok, &what);
        }
    }

    fn say(&self, kind: Kind, text: &str) {
        if self.page && print::lit() && matches!(kind, Kind::Warn | Kind::Fail | Kind::Skip) {
            eprintln!("{text}");
        }
        match kind {
            _ if self.events => events::send(&Event::new(kind, text)),
            _ if self.said(kind, text) => {}
            Kind::Warn | Kind::Fail | Kind::Skip => eprintln!("{text}"),
            _ => println!("{text}"),
        }
    }

    fn asked_to_stop(&self) -> bool {
        self.events && events::stopped()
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
            "--page" => asked.page = true,
            "--to" => asked.to = Some(PathBuf::from(words.next()?)),
            _ => return None,
        }
    }
    Some(asked)
}

fn part_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    parts.len() <= 2 && parts.iter().all(|part| safe_name(part))
}

fn plain(name: &str) -> String {
    name.chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() || "._+-/".contains(letter) {
                letter
            } else {
                '_'
            }
        })
        .collect()
}

fn unique(taken: &mut HashSet<String>, name: String) -> String {
    let start = name.rfind('/').map_or(0, |slash| slash + 1);
    let (stem, end) = match name.rfind('.') {
        Some(at) if at > start => name.split_at(at),
        _ => (name.as_str(), ""),
    };
    let mut tried = name.clone();
    let mut count = 1;
    while !taken.insert(tried.clone()) {
        count += 1;
        tried = format!("{stem}-{count}{end}");
    }
    tried
}

struct Gathered {
    parts: Vec<Part>,
    wifi: Vec<String>,
    devices: Vec<String>,
    notes: Vec<String>,
    named: bool,
}

fn root_parts(asked: &Asked, steps: &Steps, gathered: &mut Gathered) -> Result<(), ExitCode> {
    let left_out = |why: &str| t("The root-only parts are left out: %s", &[&why]);
    let incomplete = |why: &str| t("The root-only parts are incomplete: %s", &[&why]);
    let scope = if asked.full { "full" } else { "brief" };
    let mut events = match helper("gather", "report", &[scope]) {
        Ok(events) => events,
        Err(error) => {
            steps.say(Kind::Warn, &left_out(&error.to_string()));
            let fixed = t("The helper couldn't be started", &[]);
            gathered.notes.push(left_out(&fixed));
            return Ok(());
        }
    };
    let mut current: Option<Part> = None;
    let mut received = false;
    let mut told = None;
    let mut passed = false;
    let mut heard: Option<Instant> = None;
    loop {
        if !passed && steps.asked_to_stop() {
            passed = true;
            events.stop();
        }
        let Some(event) = events.wait(TICK) else {
            if events.ended() {
                break;
            }
            if heard.is_some_and(|heard| heard.elapsed() >= QUIET) {
                heard = None;
                steps.say(
                    Kind::Note,
                    &t(
                        "The helper has sent nothing for 30 seconds. It's still running; Ctrl+C stops the report.",
                        &[],
                    ),
                );
            }
            continue;
        };
        heard = Some(Instant::now());
        match event.kind {
            Kind::Result if event.text == WIFI => {
                gathered.named = true;
                gathered.wifi.extend(event.items);
            }
            Kind::Result if event.text == DEVICES => gathered.devices.extend(event.items),
            Kind::Rule => {
                if let Some(part) = current.take() {
                    steps.part(&part.name);
                    gathered.parts.push(part);
                }
                if part_name(&event.text) {
                    current = Some(Part::new(&event.text, String::new()));
                    received = true;
                }
            }
            Kind::Text => {
                if let Some(part) = current.as_mut() {
                    for line in &event.items {
                        part.text.push_str(line);
                        part.text.push('\n');
                    }
                }
            }
            Kind::Note => {
                steps.say(Kind::Note, &event.text);
                gathered.notes.push(event.text);
            }
            Kind::Fail => told = Some(event.text),
            _ => {}
        }
    }
    let ending = events.end();
    if passed {
        return Err(steps.stopped());
    }
    if ending.ok() {
        gathered.parts.extend(current);
        return Ok(());
    }
    if let Some(mut part) = current {
        part.text.push_str(&t(
            "(The helper stopped here, so this part is cut short.)",
            &[],
        ));
        part.text.push('\n');
        gathered.parts.push(part);
    }
    let say = if received { incomplete } else { left_out };
    let told = match refused(&ending) {
        true => reason(&ending),
        false => told.unwrap_or_else(|| why(&ending)),
    };
    steps.say(Kind::Skip, &say(&told));
    gathered.notes.push(say(&reason(&ending)));
    Ok(())
}

fn readme(asked: &Asked, notes: &[String]) -> String {
    let first = if asked.raw {
        t(
            "RAW: nothing in this report is masked. It holds addresses, names, titles and serial numbers. Don't post it.",
            &[],
        )
    } else {
        t(
            "Read it before you post it: the masks hide addresses, titles, serial numbers, the names they know and the passwords and tokens they know the shape of, but the logs can still hold other accounts' names, file names, passwords and tokens a program printed, and other private details.",
            &[],
        )
    };
    let made = time::local(SystemTime::now());
    let about = t(
        "A report from solanum-telemetry, made %s. Nothing was sent: this zip is yours to read and to send yourself.",
        &[&made],
    );
    let mut text = format!("{}\n\n{}\n\n", folded(&first, 0), folded(&about, 0));
    text.push_str(&t("What's in it:", &[]));
    text.push('\n');
    for (name, what) in PARTS {
        let start = format!("  {name:<18}");
        let what = folded(&t(what, &[]), start.len());
        text.push_str(&format!("{start}{what}\n"));
    }
    for note in notes {
        text.push_str(&format!("\n{}\n", folded(note, 0)));
    }
    text
}

pub fn run(rest: &[&str]) -> Option<ExitCode> {
    asked(rest).map(made)
}

fn made(asked: Asked) -> ExitCode {
    let steps = Steps {
        events: asked.events,
        page: asked.page,
        told: RefCell::default(),
        part: RefCell::default(),
    };
    let folder = asked.to.clone().unwrap_or_else(paths::home);
    if !folder.is_dir() {
        steps.say(Kind::Fail, &t("%s isn't a folder", &[&folder.display()]));
        return ExitCode::FAILURE;
    }
    let mut gathered = Gathered {
        parts: Vec::new(),
        wifi: Vec::new(),
        devices: Vec::new(),
        notes: Vec::new(),
        named: false,
    };
    let yours: [(&str, Make); 3] = [
        ("system.txt", |_| report::system()),
        ("desktop.txt", |_| report::desktop()),
        ("your-journal.txt", report::journal),
    ];
    for (name, make) in yours {
        if steps.asked_to_stop() {
            return steps.stopped();
        }
        gathered.parts.push(Part::new(name, make(asked.full)));
        steps.part(name);
    }
    if let Err(code) = root_parts(&asked, &steps, &mut gathered) {
        return code;
    }
    let mut parts = gathered.parts;
    if !asked.raw {
        let uid = unsafe { libc::getuid() };
        let names = Names::new(uid, &gathered.wifi, &gathered.devices);
        for note in &mut gathered.notes {
            *note = names.hide(&mask::hide(note));
        }
        if !names.knows_you() {
            gathered.notes.push(t(
                "Your account isn't known here, so the masks can't hide its name.",
                &[],
            ));
        }
        if !gathered.named {
            let note = t(
                "Wi-Fi and Bluetooth names couldn't be read, so they aren't hidden. Look for them before you post it.",
                &[],
            );
            steps.say(Kind::Warn, &note);
            gathered.notes.push(note);
        }
        let mut taken = HashSet::new();
        for part in &mut parts {
            part.text = names.hide(&mask::hide(&part.text));
            part.name = unique(&mut taken, plain(&names.hide(&part.name)));
        }
    }
    parts.insert(0, Part::new("README.txt", readme(&asked, &gathered.notes)));
    match pack::pack(&folder, asked.raw, &parts) {
        Ok(path) => {
            let path = path.display().to_string();
            let saved = t("Saved %s", &[&path]);
            match asked.events {
                true => events::send(&Event::new(Kind::Result, &saved).with(&["PASS"])),
                false if print::lit() => {
                    println!();
                    steps.say(Kind::Ok, &saved);
                }
                false => steps.say(Kind::Result, &saved),
            }
            let last = if asked.raw {
                t("Nothing in it is masked. Don't post it.", &[])
            } else {
                t(
                    "Read it before you post it: the logs can still hold other accounts' names, file names, passwords and tokens a program printed, and other private details.",
                    &[],
                )
            };
            match !asked.events && print::lit() {
                true => steps.say(Kind::Note, &last),
                false => steps.say(Kind::Done, &last),
            }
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
