use std::error::Error;
use std::process::ExitCode;

use solanum_common::events::{self, Event, Kind};
use solanum_common::privilege::{Call, Helper};
use solanum_common::words::{self, t};
use solanum_telemetry::folder::Folder;
use solanum_telemetry::{gather, time};

type Done = Result<(), Box<dyn Error>>;

const NAME: &str = r"[0-9]{8}-[0-9]{6}Z-[A-Za-z0-9.+_-]{1,200}\.(?:txt|log)";

fn kind(name: &str) -> &'static str {
    if name.ends_with("-start.txt") {
        "start"
    } else if name.contains("-crash-") {
        "crash"
    } else if name.contains("-session-") {
        "session"
    } else {
        "other"
    }
}

fn list(_: &Call) -> Done {
    for one in Folder::open()?.kept() {
        let when = time::seconds(one.when).to_string();
        let size = one.size.to_string();
        let items = [kind(&one.name), when.as_str(), size.as_str()];
        events::send(&Event::new(Kind::Result, &one.name).with(&items));
    }
    Ok(())
}

fn show(call: &Call) -> Done {
    let data = Folder::open()?.read(&call.args[0])?;
    gather::send_part(&call.args[0], &String::from_utf8_lossy(&data));
    Ok(())
}

fn report(call: &Call) -> Done {
    Ok(gather::report(call.args[0] == "full")?)
}

fn main() -> ExitCode {
    words::start("solanum-telemetry");
    Helper::new("telemetry")
        .verb("list", "", list)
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
        .serve()
}
