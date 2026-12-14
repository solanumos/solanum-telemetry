use std::io::{BufRead, BufReader};
use std::process::{self, Command, ExitCode, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use solanum_common::log;
use solanum_telemetry::journal;
use solanum_telemetry::keep::{self, Outcome};

const SETTLE: Duration = Duration::from_secs(5);
const LONGEST: Duration = Duration::from_secs(5 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

enum Kept {
    On,
    Off,
    Failed,
}

fn kept() -> Kept {
    match keep::pass() {
        Ok(Outcome::Kept(problems)) => {
            for problem in problems {
                log::warn(problem);
            }
            Kept::On
        }
        Ok(Outcome::Off) => Kept::Off,
        Err(error) => {
            log::error(format_args!("no crash logs are kept: {error}"));
            Kept::Failed
        }
    }
}

fn work(queue: Receiver<()>) {
    let mut gap = SETTLE;
    let mut waiting = false;
    loop {
        if !waiting && queue.recv_timeout(DAY) == Err(RecvTimeoutError::Disconnected) {
            return;
        }
        thread::sleep(gap);
        let _ = queue.try_recv();
        if let Kept::Off = kept() {
            process::exit(0);
        }
        waiting = queue.try_recv().is_ok();
        gap = if waiting {
            (gap * 2).min(LONGEST)
        } else {
            SETTLE
        };
    }
}

fn follow() -> ExitCode {
    let coredump = format!("MESSAGE_ID={}", journal::COREDUMP);
    let stopped = format!("MESSAGE_ID={}", journal::SESSION_STOPPED);
    let child = Command::new("journalctl")
        .args([
            "--follow",
            "--lines=0",
            "--quiet",
            "--no-pager",
            "--output=json",
        ])
        .args(["--output-fields=MESSAGE_ID", &coredump, &stopped])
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
    let first = kept();
    if !matches!(first, Kept::On) {
        let _ = child.kill();
        let _ = child.wait();
        return match first {
            Kept::Off => ExitCode::SUCCESS,
            _ => ExitCode::FAILURE,
        };
    }
    let (soon, queue) = mpsc::sync_channel(1);
    thread::spawn(move || work(queue));
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).split(b'\n') {
            if line.is_err() {
                break;
            }
            let _ = soon.try_send(());
        }
    }
    let _ = child.kill();
    let ended = child.wait();
    log::error(format_args!(
        "journalctl stopped following the journal: {ended:?}"
    ));
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    log::start("solanum-crash-logs");
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => follow(),
        ["once"] => match kept() {
            Kept::Failed => ExitCode::FAILURE,
            _ => ExitCode::SUCCESS,
        },
        _ => {
            eprintln!("usage: crash-logs [once]");
            ExitCode::from(2)
        }
    }
}
