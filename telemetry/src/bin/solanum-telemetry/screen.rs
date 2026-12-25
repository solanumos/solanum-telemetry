use std::env;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::fd::FromRawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use serde_json::Value;
use solanum_common::status::Status;
use solanum_common::tui::{self, Page, Row, Screen};
use solanum_common::words::t;
use solanum_common::{paths, print};
use solanum_telemetry::settings::Settings;

use crate::{root, why};

const DAYS: [u64; 4] = [7, 30, 90, 365];
const SPACE: [u64; 5] = [50, 100, 250, 500, 1000];

struct Log {
    name: String,
    what: String,
    when: String,
    text: Option<String>,
}

static LOGS: Mutex<Option<Vec<Log>>> = Mutex::new(None);

fn me() -> Command {
    let path = env::current_exe().unwrap_or_else(|_| PathBuf::from("/usr/bin/solanum-telemetry"));
    Command::new(path)
}

fn captured(
    screen: &mut Screen,
    command: &mut Command,
    errors: bool,
) -> io::Result<(bool, String)> {
    let fd = unsafe { libc::memfd_create(c"solanum-telemetry".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    let into = Stdio::from(file.try_clone()?);
    let status = screen.hand(match errors {
        true => command.stderr(into),
        false => command.stdout(into),
    })?;
    file.seek(SeekFrom::Start(0))?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok((status.success(), text))
}

fn newest(folder: &Path, since: SystemTime) -> Option<PathBuf> {
    fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with("solanum-report-") && name.ends_with(".zip")
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .filter(|(when, _)| *when >= since)
        .max()
        .map(|(_, path)| path)
}

fn make(screen: &mut Screen) {
    let home = paths::home();
    let since = SystemTime::now() - Duration::from_secs(1);
    let mut report = me();
    report.args(["report", "--page", "--to"]).arg(&home);
    let (made, why) = match captured(screen, &mut report, true) {
        Ok(found) => found,
        Err(error) => return screen.told(Status::Fail, &error.to_string()),
    };
    let why = why.trim().replace('\n', " ");
    if !made {
        let failed = t("The report couldn't be made", &[]);
        let why = if why.is_empty() { failed } else { why };
        return screen.told(Status::Fail, &why);
    }
    let saved = match newest(&home, since) {
        Some(path) => t("Saved %s. Read it before you post it.", &[&path.display()]),
        None => t("The report is made", &[]),
    };
    match why.is_empty() {
        true => screen.told(Status::Pass, &saved),
        false => screen.told(Status::Warn, &format!("{saved} {why}")),
    }
}

fn change(screen: &mut Screen, action: &str, verb: &str, args: &[&str]) {
    *LOGS.lock().unwrap_or_else(PoisonError::into_inner) = None;
    match screen.change(&t("Crash logs", &[]), root(action, verb, args)) {
        Ok(ending) if ending.ok() => {}
        Ok(ending) => screen.told(Status::Fail, &why(&ending)),
        Err(error) => screen.told(Status::Fail, &error.to_string()),
    }
}

fn read(screen: &mut Screen) -> Option<Vec<Log>> {
    let mut list = me();
    list.args(["crashes", "--json", "--logs"]);
    let (ok, text) = match captured(screen, &mut list, false) {
        Ok(found) => found,
        Err(error) => {
            screen.told(Status::Fail, &error.to_string());
            return None;
        }
    };
    let all = match serde_json::from_str::<Value>(&text) {
        Ok(Value::Array(all)) if ok => all,
        _ => {
            screen.told(Status::Fail, &t("The crash logs can't be read", &[]));
            return None;
        }
    };
    let mut logs = Vec::new();
    for one in all.iter().rev() {
        let (Some(name), Some(kind)) = (one["name"].as_str(), one["kind"].as_str()) else {
            continue;
        };
        let what = match (one["program"].as_str(), kind) {
            (Some(program), _) => t("%s crashed", &[&program]),
            (None, "start") => t("Errors while the computer started", &[]),
            (None, "session") => t("What the desktop wrote after login", &[]),
            (None, kind) => kind.to_string(),
        };
        logs.push(Log {
            name: name.to_string(),
            what,
            when: print::when(one["when"].as_i64().unwrap_or(0)),
            text: one["text"].as_str().map(String::from),
        });
    }
    Some(logs)
}

fn open_log(screen: &mut Screen, at: usize) {
    let mut cached = LOGS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(log) = cached.as_mut().and_then(|logs| logs.get_mut(at)) else {
        return;
    };
    if log.text.is_none() {
        let mut show = me();
        show.args(["show", &log.name]);
        match captured(screen, &mut show, false) {
            Ok((true, text)) => log.text = Some(text),
            Ok(_) => screen.told(Status::Fail, &t("The crash log can't be read", &[])),
            Err(error) => screen.told(Status::Fail, &error.to_string()),
        }
    }
    if let Some(text) = &log.text {
        let lines: Vec<String> = text.lines().map(String::from).collect();
        let _ = screen.view(&format!("{}  {}", log.what, log.when), &lines);
    }
}

fn log_rows() -> Vec<Row> {
    let cached = LOGS.lock().unwrap_or_else(PoisonError::into_inner);
    let logs = cached.iter().flatten().enumerate();
    logs.map(|(at, log)| {
        let row = Row::opens(&log.what).detail(&log.when);
        row.on_change(move |_, screen| open_log(screen, at))
    })
    .collect()
}

fn look(screen: &mut Screen) {
    let mut cached = LOGS.lock().unwrap_or_else(PoisonError::into_inner);
    if cached.is_none() {
        *cached = read(screen);
    }
    let kept = cached.as_ref().map(Vec::len);
    drop(cached);
    match kept {
        None => return,
        Some(0) => return screen.notice(&t("No crash logs are kept", &[])),
        Some(_) => {}
    }
    let page = Page::new(&t("Kept logs", &[])).fill(log_rows);
    if let Err(error) = screen.open(page) {
        screen.told(Status::Fail, &error.to_string());
    }
}

fn forget(screen: &mut Screen) {
    let ask = t("Delete every kept crash log?", &[]);
    let lines = [
        t("Every account's go, and it can't be undone.", &[]),
        t("What goes wrong next is kept as before.", &[]),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let yes = t("Delete them", &[]);
    if let Ok(true) = screen.confirm(&ask, &lines, &yes) {
        change(screen, "forget", "forget", &[]);
    }
}

fn choices(values: &[u64], unit: &str) -> Vec<(String, String)> {
    values
        .iter()
        .map(|value| (value.to_string(), t(unit, &[value])))
        .collect()
}

fn rows() -> Vec<Row> {
    let settings = Settings::read();
    let days = choices(&DAYS, "%d days");
    let space = choices(&SPACE, "%d MB");
    let days: Vec<(&str, &str)> = days.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect();
    let space: Vec<(&str, &str)> = space
        .iter()
        .map(|(v, l)| (v.as_str(), l.as_str()))
        .collect();
    vec![
        Row::button(&t("Make a report", &[]), &t("Make it", &[]))
            .help(&t(
                "One zip in your home folder, with addresses masked and names hidden",
                &[],
            ))
            .on_change(|_, screen| make(screen)),
        Row::heading(&t("Crash logs", &[])),
        Row::opens(&t("Read the crash logs", &[]))
            .keywords(&["crash", "logs"])
            .help(&t(
                "Each start's errors and failed services, each crash, each login's Sway log",
                &[],
            ))
            .on_change(|_, screen| look(screen)),
        Row::toggle(&t("Keep crash logs", &[]), settings.on)
            .help(&t(
                "On this computer, and only administrators can read them. Turning it off deletes the ones kept so far",
                &[],
            ))
            .on_change(|value, screen| {
                change(
                    screen,
                    "keep",
                    if value == "yes" { "on" } else { "off" },
                    &[],
                );
            }),
        Row::choice(
            &t("Delete crash logs after", &[]),
            &days,
            &settings.days.to_string(),
        )
        .help(&t("The oldest are deleted first", &[]))
        .on_change(|value, screen| change(screen, "keep", "days", &[value])),
        Row::choice(
            &t("Most space for crash logs", &[]),
            &space,
            &settings.space.to_string(),
        )
        .help(&t("When they take more, the oldest are deleted first", &[]))
        .on_change(|value, screen| change(screen, "keep", "space", &[value])),
        Row::button(&t("Delete all crash logs", &[]), &t("Delete", &[]))
            .help(&t("All that are kept now. New ones are still kept", &[]))
            .on_change(|_, screen| forget(screen)),
    ]
}

pub fn open() -> ExitCode {
    let about = "Nothing is sent: a report is yours to read, and to send yourself";
    let page = Page::new(&t("Crash logs and reports", &[]))
        .about(&t(about, &[]))
        .fill(rows);
    match tui::run(page) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
