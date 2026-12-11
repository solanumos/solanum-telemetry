use std::io::{BufRead, BufReader};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};

use solanum_common::bus::Bus;
use solanum_common::bus::dunst::{Answer, Dunst, Notice};
use solanum_common::words::t;
use solanum_common::{fs, log, paths, run, words};
use solanum_telemetry::crash::{self, Crash};
use solanum_telemetry::journal;
use solanum_telemetry::notice::{self, Limit, Tell};
use solanum_telemetry::settings::Settings;

const APP: &str = "solanum-crashes";
const DESKTOP: &str = "sway";
const SHOWN: u32 = 30;
const WAIT: Duration = Duration::from_secs(10 * 60);
const STATE: &str = "crash-notices";
const TOLD: &str = "crash-logs-told";

static TELLING: AtomicBool = AtomicBool::new(false);

fn kept() -> Option<String> {
    let settings = Settings::read();
    let told = paths::state().join(TOLD).exists();
    if !settings.on || told || TELLING.swap(true, Ordering::SeqCst) {
        return None;
    }
    Some(notice::kept(settings.days))
}

fn told(shown: bool) {
    if !shown {
        TELLING.store(false, Ordering::SeqCst);
        return;
    }
    let folder = paths::state();
    let made =
        std::fs::create_dir_all(&folder).and_then(|()| fs::install(&folder.join(TOLD), b"", 0o600));
    if let Err(error) = made {
        log::warn(format_args!(
            "that crash logs are kept can't be noted: {error}"
        ));
    }
}
const FIELDS: &str = "--output-fields=COREDUMP_PID,COREDUMP_COMM,COREDUMP_EXE,_SYSTEMD_UNIT";

fn tell(bus: &Bus, limit: &Mutex<Limit>, crash: Crash, tell: Tell) {
    let (summary, missed) = match tell {
        Tell::Program(missed) => (notice::summary(&crash.program), Some(missed)),
        Tell::Others => (notice::others(), None),
    };
    let mut body = notice::body(missed.unwrap_or(0));
    let kept = kept();
    if let Some(kept) = &kept {
        body = format!("{body} {kept}");
    }
    let notice = Notice::new(APP, &summary, &body)
        .action("default", &t("What happened", &[]))
        .seconds(SHOWN);
    let answer = Dunst::new(bus).ask(&notice, WAIT);
    if kept.is_some() {
        told(answer.is_ok());
    }
    match answer {
        Ok(Answer::Clicked(key)) if key == "default" => {
            if let Err(error) = run::detach("solanum-settings", &["open", "check"]) {
                log::warn(format_args!("the Check page can't be opened: {error}"));
            }
        }
        Ok(_) => {}
        Err(error) => {
            log::warn(format_args!(
                "the notice for {} can't be shown: {error}",
                crash.program
            ));
            if let Some(missed) = missed {
                let mut limit = limit.lock().unwrap_or_else(PoisonError::into_inner);
                limit.unshown(&crash.program, missed);
            }
        }
    }
}

fn main() -> ExitCode {
    log::start("solanum-crashes");
    words::start("solanum-telemetry");
    if std::env::args().len() > 1 {
        eprintln!("usage: crashes");
        return ExitCode::from(2);
    }
    let bus = match Bus::session() {
        Ok(bus) => bus,
        Err(error) => {
            log::error(format_args!("the session bus can't be reached: {error}"));
            return ExitCode::FAILURE;
        }
    };
    let uid = unsafe { libc::getuid() };
    let child = Command::new("journalctl")
        .args([
            "--follow",
            "--lines=0",
            "--quiet",
            "--no-pager",
            "--output=json",
            FIELDS,
        ])
        .arg(format!("MESSAGE_ID={}", journal::COREDUMP))
        .arg(format!("COREDUMP_UID={uid}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            log::error(format_args!("journalctl can't follow the journal: {error}"));
            return ExitCode::FAILURE;
        }
    };
    let limit = Limit::load(Some(paths::runtime().join(STATE)));
    let limit = Arc::new(Mutex::new(limit));
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).split(b'\n') {
            let Ok(line) = line else {
                break;
            };
            let line = String::from_utf8_lossy(&line);
            let Some(crash) = journal::entry(&line).and_then(|entry| crash::crash(&entry)) else {
                continue;
            };
            if crash.program == DESKTOP {
                continue;
            }
            let taken = limit
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(&crash.program, SystemTime::now());
            if let Some(told) = taken {
                let (bus, limit) = (bus.clone(), Arc::clone(&limit));
                thread::spawn(move || tell(&bus, &limit, crash, told));
            }
        }
    }
    let _ = child.kill();
    let ended = child.wait();
    log::error(format_args!(
        "journalctl stopped following the journal: {ended:?}"
    ));
    ExitCode::FAILURE
}
