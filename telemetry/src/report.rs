use std::fmt::Write as _;
use std::io;
use std::path::Path;
use std::time::SystemTime;

use solanum_common::fs as files;
use solanum_common::paths;
use solanum_common::run::Limit;
use solanum_common::sway::{Input, Node, NodeType, Output, Sway};

use crate::journal;
use crate::sessions::LOGS;
use crate::tail::{lines, tail};
use crate::time;

const SECONDS: u64 = 60;
const MOST: usize = 16 << 20;
const LOG_TAIL: u64 = 512 << 10;
const LOG_LINES: usize = 400;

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

fn program(node: &Node) -> Option<String> {
    if let Some(app) = node.app_id.as_deref().filter(|app| !app.is_empty()) {
        return Some(app.to_string());
    }
    let properties = node.window_properties.as_ref()?;
    let class = properties
        .class
        .as_deref()
        .or(properties.instance.as_deref())?;
    Some(format!("{class} (X11)"))
}

fn node(text: &mut String, node: &Node, depth: usize) {
    let named = || node.name.clone().unwrap_or_default();
    let mut line = match node.node_type {
        NodeType::Root => "root".to_string(),
        NodeType::Output => format!("output {}", named()),
        NodeType::Workspace => match node.num.filter(|num| *num >= 0) {
            Some(num) => format!("workspace {num}"),
            None => "workspace (named)".to_string(),
        },
        NodeType::Con | NodeType::FloatingCon => match program(node) {
            Some(program) => format!("window {program}"),
            None => format!("split {:?}", node.layout).to_lowercase(),
        },
        _ => "other".to_string(),
    };
    let floating = node.node_type == NodeType::FloatingCon;
    let fullscreen = node.fullscreen_mode.unwrap_or(0) > 0;
    for (on, word) in [
        (node.focused, "focused"),
        (node.urgent, "urgent"),
        (floating, "floating"),
        (fullscreen, "fullscreen"),
    ] {
        if on {
            line.push(' ');
            line.push_str(word);
        }
    }
    if let Some(pid) = node.pid {
        let _ = write!(line, " pid {pid}");
    }
    let rect = &node.rect;
    let _ = writeln!(
        text,
        "{}{line} {}x{}+{}+{}",
        "  ".repeat(depth),
        rect.width,
        rect.height,
        rect.x,
        rect.y
    );
    for child in node.nodes.iter().chain(&node.floating_nodes) {
        self::node(text, child, depth + 1);
    }
}

fn output(text: &mut String, output: &Output) {
    let mode = output
        .current_mode
        .as_ref()
        .map_or("off".to_string(), |mode| {
            let refresh = f64::from(mode.refresh) / 1000.0;
            format!("{}x{}@{refresh:.2}Hz", mode.width, mode.height)
        });
    let scale = output
        .scale
        .map_or("-".to_string(), |scale| scale.to_string());
    let _ = writeln!(
        text,
        "{} \"{}\" \"{}\" active {} power {} scale {scale} transform {} {mode}",
        output.name,
        output.make,
        output.model,
        output.active,
        output.dpms,
        output.transform.as_deref().unwrap_or("-"),
    );
}

fn input(text: &mut String, input: &Input) {
    let layout = input.xkb_active_layout_name.as_deref().unwrap_or("");
    let (vendor, product) = (input.vendor, input.product);
    let _ = writeln!(
        text,
        "{} {vendor:04x}:{product:04x} {layout}",
        input.input_type
    );
}

fn sway(text: &mut String) {
    let mut sway = match Sway::connect() {
        Ok(sway) => sway,
        Err(error) => {
            heading(text, "Sway");
            let _ = writeln!(text, "Sway can't be reached: {error}");
            return;
        }
    };
    heading(text, "Sway's windows, by program");
    match sway.tree() {
        Ok(tree) => node(text, &tree, 0),
        Err(error) => {
            let _ = writeln!(text, "Sway didn't answer: {error}");
        }
    }
    heading(text, "Sway's outputs");
    match sway.outputs() {
        Ok(all) => all.iter().for_each(|each| output(text, each)),
        Err(error) => {
            let _ = writeln!(text, "Sway didn't answer: {error}");
        }
    }
    heading(text, "Sway's inputs");
    match sway.inputs() {
        Ok(all) => all.iter().for_each(|each| input(text, each)),
        Err(error) => {
            let _ = writeln!(text, "Sway didn't answer: {error}");
        }
    }
}

pub fn desktop() -> String {
    let mut text = String::new();
    sway(&mut text);
    command(&mut text, "sway", &["--version"]);
    let units = [
        "--user",
        "--no-pager",
        "--plain",
        "--all",
        "list-units",
        "solanum*",
    ];
    command(&mut text, "systemctl", &units);
    command(
        &mut text,
        "systemctl",
        &["--user", "--no-pager", "--plain", "--failed"],
    );
    heading(&mut text, "The bar's log, this start");
    let bar = [
        "--user",
        "--boot=0",
        "--user-unit=solanum-bar.service",
        "--lines=300",
        "--output=short-iso",
        "--no-hostname",
    ];
    text.push_str(&journal::read(&bar).said());
    let uid = unsafe { libc::getuid() };
    for (title, log) in [("this login", LOGS[0]), ("the login before", LOGS[1])] {
        heading(&mut text, &format!("Sway's log, {title}"));
        match tail(&paths::home().join(log), Some(uid), LOG_TAIL) {
            Ok(found) => text.push_str(&lines(&found.data, LOG_LINES)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => text.push_str("None.\n"),
            Err(error) => {
                let _ = writeln!(text, "It can't be read: {error}");
            }
        }
    }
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
