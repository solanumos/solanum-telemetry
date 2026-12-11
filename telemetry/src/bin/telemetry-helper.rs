use std::error::Error;
use std::process::ExitCode;

use solanum_common::events::{self, Event, Kind};
use solanum_common::privilege::{Call, Helper};
use solanum_common::run::Limit;
use solanum_common::words::{self, t};
use solanum_telemetry::folder::{self, Folder};
use solanum_telemetry::settings::Settings;
use solanum_telemetry::{gather, keep, time};

type Done = Result<(), Box<dyn Error>>;

const UNIT: &str = "solanum-crash-logs.service";
const NAME: &str = r"[0-9]{8}-[0-9]{6}Z-[A-Za-z0-9.+_-]{1,200}\.(?:txt|log)";
const DAYS: &str = r"[1-9][0-9]{0,2}|[1-2][0-9]{3}|3[0-5][0-9]{2}|36[0-4][0-9]|3650";
const SPACE: &str = r"[1-9][0-9]{1,2}|1000";
const SHOWN: u64 = 16 << 20;

fn say(kind: Kind, text: &str) {
    events::send(&Event::new(kind, text));
}

fn list(call: &Call) -> Done {
    let folder = Folder::open()?;
    let all = folder.kept();
    for one in &all {
        let when = time::seconds(one.when).to_string();
        let size = one.size.to_string();
        let items = [folder::kind(&one.name), when.as_str(), size.as_str()];
        events::send(&Event::new(Kind::Result, &one.name).with(&items));
    }
    if call.args.is_empty() {
        return Ok(());
    }
    for one in gather::newest(all, SHOWN).0 {
        if let Ok(data) = folder.read(&one.name) {
            gather::send_part(&one.name, &String::from_utf8_lossy(&data));
        }
    }
    Ok(())
}

fn show(call: &Call) -> Done {
    let data = Folder::open()?.read(&call.args[0])?;
    gather::send_part(&call.args[0], &String::from_utf8_lossy(&data));
    Ok(())
}

fn report(call: &Call) -> Done {
    Ok(gather::report(call.args[0] == "full", call.caller.uid)?)
}

fn service(verb: &str) {
    let mut args = vec![verb];
    if verb == "start" {
        args.push("--no-block");
    }
    args.push(UNIT);
    let done = Limit::secs(60).english().capture("systemctl", &args);
    let why = match done {
        Ok(output) if output.ok() => return,
        Ok(output) => output.errors().trim().to_string(),
        Err(error) => error.to_string(),
    };
    say(
        Kind::Warn,
        &t("systemctl couldn't %s %s: %s", &[&verb, &UNIT, &why]),
    );
}

fn change(change: impl FnOnce(&mut Settings)) -> Result<Settings, Box<dyn Error>> {
    let mut settings = Settings::read();
    change(&mut settings);
    settings.save()?;
    Ok(settings)
}

fn trimmed(settings: &Settings) -> Done {
    let folder = Folder::open()?;
    for problem in keep::trim(&folder, settings) {
        say(Kind::Warn, &problem);
    }
    Ok(())
}

fn on(_: &Call) -> Done {
    change(|settings| settings.on = true)?;
    say(Kind::Ok, &t("Crash logs are kept", &[]));
    service("start");
    Ok(())
}

fn off(_: &Call) -> Done {
    change(|settings| settings.on = false)?;
    service("stop");
    Folder::open()?.forget()?;
    say(
        Kind::Ok,
        &t("Crash logs aren't kept, and the kept ones are gone", &[]),
    );
    Ok(())
}

fn days(call: &Call) -> Done {
    let days: u64 = call.args[0].parse()?;
    let settings = change(|settings| settings.days = days)?;
    trimmed(&settings)?;
    say(Kind::Ok, &t("Crash logs are kept for %d days", &[&days]));
    Ok(())
}

fn space(call: &Call) -> Done {
    let space: u64 = call.args[0].parse()?;
    let settings = change(|settings| settings.space = space)?;
    trimmed(&settings)?;
    say(Kind::Ok, &t("Crash logs take at most %d MB", &[&space]));
    Ok(())
}

fn forget(_: &Call) -> Done {
    Folder::open()?.forget()?;
    say(Kind::Ok, &t("The kept crash logs are gone", &[]));
    Ok(())
}

fn main() -> ExitCode {
    words::start("solanum-telemetry");
    Helper::new("telemetry")
        .verb("list", "logs", list)
        .takes(0..=1)
        .action("gather")
        .kept()
        .describe(
            &t(
                "Read the crash logs and the root-only parts of a report",
                &[],
            ),
            &t(
                "An administrator's password is needed to read the crash logs",
                &[],
            ),
        )
        .verb("show", NAME, show)
        .action("gather")
        .verb("report", "brief|full", report)
        .action("gather")
        .verb("on", "", on)
        .action("keep")
        .kept()
        .describe(
            &t("Change how crash logs are kept", &[]),
            &t(
                "An administrator's password is needed to change how crash logs are kept",
                &[],
            ),
        )
        .verb("off", "", off)
        .action("keep")
        .verb("days", DAYS, days)
        .action("keep")
        .verb("space", SPACE, space)
        .action("keep")
        .verb("forget", "", forget)
        .describe(
            &t("Delete the kept crash logs", &[]),
            &t(
                "An administrator's password is needed to delete the kept crash logs",
                &[],
            ),
        )
        .serve()
}
