use std::fmt::Write as _;
use std::io;
use std::path::Path;
use std::time::SystemTime;

use solanum_common::fs as files;
use solanum_common::run::Limit;

use crate::journal;
use crate::time;

const SECONDS: u64 = 60;
const MOST: usize = 16 << 20;

pub fn heading(text: &mut String, title: &str) {
    let _ = write!(text, "\n==== {title}\n\n");
}

pub fn command(text: &mut String, program: &str, args: &[&str]) {
    heading(text, &[&[program], args].concat().join(" "));
    match Limit::secs(SECONDS)
        .most(MOST)
        .english()
        .capture(program, args)
    {
        Ok(output) => {
            for said in [output.text(), output.errors()] {
                if !said.trim().is_empty() {
                    let _ = writeln!(text, "{}", said.trim_end());
                }
            }
            if output.timed_out {
                let _ = writeln!(text, "({program} took longer than {SECONDS} seconds)");
            } else if output.cut_short {
                let _ = writeln!(text, "({program} said more than {} MB)", MOST >> 20);
            } else if let Some(code) = output.code.filter(|code| *code != 0) {
                let _ = writeln!(text, "({program} ended with code {code})");
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let _ = writeln!(text, "({program} isn't installed)");
        }
        Err(error) => {
            let _ = writeln!(text, "({program} couldn't run: {error})");
        }
    }
}

pub fn system() -> String {
    let mut text = String::new();
    let _ = writeln!(text, "Made     {}", time::local(SystemTime::now()));
    let _ = writeln!(
        text,
        "By       solanum-telemetry {}",
        env!("CARGO_PKG_VERSION")
    );
    heading(&mut text, "/etc/os-release");
    match files::read_text(Path::new("/etc/os-release"), 1 << 16) {
        Ok(release) => text.push_str(&release),
        Err(error) => {
            let _ = writeln!(text, "It can't be read: {error}");
        }
    }
    command(&mut text, "uname", &["-srvmo"]);
    let packages = "${Package} ${Version}\\n";
    command(
        &mut text,
        "dpkg-query",
        &[
            "-W",
            "-f",
            packages,
            "solanum*",
            "sway",
            "swaybg",
            "xwayland",
            "linux-image-*",
            "firmware-*",
            "mesa-*",
            "nvidia-driver*",
        ],
    );
    command(&mut text, "lspci", &["-nnk"]);
    command(&mut text, "lsusb", &[]);
    command(
        &mut text,
        "lsblk",
        &["-o", "NAME,SIZE,TYPE,FSTYPE,MOUNTPOINTS"],
    );
    command(&mut text, "free", &["-h"]);
    command(&mut text, "ip", &["-brief", "address"]);
    command(&mut text, "nmcli", &["general", "status"]);
    command(
        &mut text,
        "systemctl",
        &["--failed", "--no-pager", "--plain"],
    );
    text
}

pub fn journal(full: bool) -> String {
    let mut text = String::new();
    let (boots, count): (&[(&str, &str)], &str) = if full {
        (
            &[
                ("The start before", "--boot=-1"),
                ("This start", "--boot=0"),
            ],
            "--lines=20000",
        )
    } else {
        (&[("This start", "--boot=0")], "--lines=1000")
    };
    for (title, boot) in boots {
        heading(&mut text, title);
        let args = ["--user", boot, count, "--output=short-iso", "--no-hostname"];
        text.push_str(&journal::read(&args).said());
    }
    text
}
