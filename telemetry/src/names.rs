use std::env;
use std::ffi::CStr;
use std::fs;
use std::path::{Path, PathBuf};

use solanum_common::fs as files;

use crate::accounts;
use crate::mask::{HIDDEN, PUBLIC, word};

pub const HOME: &str = "~";
pub const COMPUTER: &str = "(this computer)";
pub const YOU: &str = "(you)";
pub const SOMEONE: &str = "(someone else)";
pub const SOURCE: &str = "(a package source)";
pub const WIFI: &str = "(a Wi-Fi network)";
pub const DEVICE: &str = "(a device)";
const STAND_INS: [&str; 8] = [HIDDEN, PUBLIC, COMPUTER, YOU, SOMEONE, SOURCE, WIFI, DEVICE];
const GENERIC: &str = "debian solanum localhost user admin root live test guest demo default \
linux computer laptop desktop pc home dev wifi wlan network internet wireless hotspot router \
modem android iphone office free public private hidden";
const DEBIAN: [&str; 2] = ["deb.debian.org", "security.debian.org"];
const MOST: u64 = 1 << 20;
const MACHINE: &str = "/etc/machine-id";
const SHORT: usize = 5;

struct Name {
    word: String,
    with: &'static str,
    path: bool,
    exact: bool,
    part: bool,
}

impl Name {
    fn new(word: String, with: &'static str) -> Name {
        Name {
            word,
            with,
            path: false,
            exact: false,
            part: false,
        }
    }
}

pub struct Names {
    names: Vec<Name>,
    starts: Vec<char>,
    you: bool,
}

fn lower(letter: char) -> char {
    letter.to_lowercase().next().unwrap_or(letter)
}

fn telling(name: &str) -> bool {
    let lower = name.to_lowercase();
    name.chars().count() > 2 && !GENERIC.split(' ').any(|word| word == lower)
}

fn same(one: char, other: char) -> bool {
    one == other || one.to_lowercase().eq(other.to_lowercase())
}

fn prefix(text: &str, name: &Name) -> usize {
    if name.exact {
        return if text.starts_with(&name.word) {
            name.word.len()
        } else {
            0
        };
    }
    let mut size = 0;
    let mut letters = text.chars();
    for want in name.word.chars() {
        match letters.next() {
            Some(got) if same(got, want) => size += got.len_utf8(),
            _ => return 0,
        }
    }
    size
}

fn joins(letter: char, name: &Name) -> bool {
    if name.path {
        word(letter)
    } else {
        letter.is_alphanumeric() && name.word.chars().count() < SHORT
    }
}

fn goes_on(rest: &str, name: &Name) -> bool {
    let mut letters = rest.chars();
    match letters.next() {
        Some('.') if name.path => letters.next().is_some_and(word),
        Some('-') if name.path => true,
        Some(next) => joins(next, name),
        None => false,
    }
}

fn came_after(before: &str, name: &Name) -> bool {
    before
        .chars()
        .next_back()
        .is_some_and(|last| joins(last, name) || (name.path && (last == '-' || last == '.')))
}

fn meant(text: &str, at: usize, size: usize, name: &Name) -> bool {
    let found = &text[at..at + size];
    let tied = |letter: Option<char>| {
        letter.is_some_and(|letter| matches!(letter, '_' | '-') || letter.is_ascii_digit())
    };
    !name.part
        || found == name.word
        || found.chars().next().is_some_and(char::is_uppercase)
        || tied(text[..at].chars().next_back())
        || tied(text[at + size..].chars().next())
}

fn hostnames() -> Vec<String> {
    let mut found = Vec::new();
    if let Ok(text) = files::read_text(Path::new("/etc/hostname"), 4096) {
        found.push(text.trim().to_string());
    }
    let mut buffer = [0 as libc::c_char; 256];
    if unsafe { libc::gethostname(buffer.as_mut_ptr(), buffer.len() - 1) } == 0 {
        let host = unsafe { CStr::from_ptr(buffer.as_ptr()) };
        found.push(host.to_string_lossy().into_owned());
    }
    let short: Vec<String> = found
        .iter()
        .filter_map(|host| Some(host.split_once('.')?.0.to_string()))
        .collect();
    found.extend(short);
    found
}

fn machine() -> Option<String> {
    let text = files::read_text(Path::new(MACHINE), 4096).ok()?;
    let id = text.trim();
    (!id.is_empty()).then(|| id.to_string())
}

fn host(uri: &str) -> Option<String> {
    let rest = uri.split_once("://")?.1;
    let rest = rest.split('/').next()?;
    let rest = rest.rsplit('@').next()?;
    let host = rest.split(':').next()?.trim_matches(['[', ']']);
    (!host.is_empty()).then(|| host.to_lowercase())
}

fn sources() -> Vec<String> {
    let mut paths = vec![Path::new("/etc/apt/sources.list").to_path_buf()];
    if let Ok(entries) = fs::read_dir("/etc/apt/sources.list.d") {
        paths.extend(entries.flatten().map(|entry| entry.path()));
    }
    let mut found = Vec::new();
    for path in paths {
        let Ok(text) = files::read_text(&path, MOST) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            let words: Vec<&str> = if let Some(uris) = line.strip_prefix("URIs:") {
                uris.split_whitespace().collect()
            } else if line.starts_with("deb") {
                line.split_whitespace().collect()
            } else {
                Vec::new()
            };
            found.extend(words.into_iter().filter_map(host));
        }
    }
    found.retain(|host| !DEBIAN.contains(&host.as_str()));
    found
}

impl Names {
    pub fn new(you: u32, wifi: &[String], devices: &[String]) -> Names {
        let mut people = accounts::people();
        let listed = people.iter().position(|person| person.uid == you);
        let listed = listed.map(|at| people.remove(at));
        let me = accounts::account(you).or(listed);
        let homes = me.iter().map(|me| me.home.clone());
        let mut first = Vec::new();
        for home in homes.chain(env::var_os("HOME").map(PathBuf::from)) {
            let home = home.to_string_lossy().trim_end_matches('/').to_string();
            if home.len() > 1 {
                first.push(Name {
                    path: true,
                    exact: true,
                    ..Name::new(home, HOME)
                });
            }
        }
        let mut names: Vec<Name> = Vec::new();
        names.extend(
            hostnames()
                .into_iter()
                .map(|host| Name::new(host, COMPUTER)),
        );
        names.extend(machine().map(|id| Name::new(id, COMPUTER)));
        names.extend(sources().into_iter().map(|host| Name {
            path: true,
            ..Name::new(host, SOURCE)
        }));
        for person in me.iter().chain(&people) {
            let with = if person.uid == you { YOU } else { SOMEONE };
            names.push(Name {
                exact: person.uid == you && person.name.chars().count() == 2,
                ..Name::new(person.name.clone(), with)
            });
            if person.full.split_whitespace().nth(1).is_some() {
                names.push(Name::new(person.full.clone(), with));
            }
            names.extend(person.full.split_whitespace().map(|part| Name {
                part: true,
                ..Name::new(part.to_string(), with)
            }));
        }
        names.extend(wifi.iter().map(|name| Name::new(name.clone(), WIFI)));
        names.extend(devices.iter().map(|name| Name::new(name.clone(), DEVICE)));
        let mut found: Vec<Name> = Vec::new();
        for name in first.into_iter().chain(names) {
            let lower = name.word.to_lowercase();
            match found
                .iter_mut()
                .find(|one| one.word.to_lowercase() == lower)
            {
                Some(known) => known.part &= name.part,
                None if name.exact || telling(&name.word) => found.push(name),
                None => {}
            }
        }
        found.sort_by(|one, other| other.word.len().cmp(&one.word.len()));
        let starts = found
            .iter()
            .filter_map(|name| name.word.chars().next().map(lower))
            .chain(['('])
            .collect();
        Names {
            names: found,
            starts,
            you: me.is_some(),
        }
    }

    pub fn knows_you(&self) -> bool {
        self.you
    }

    fn matched(&self, text: &str, at: usize) -> Option<(usize, &'static str)> {
        let rest = &text[at..];
        if let Some(stand_in) = STAND_INS
            .iter()
            .find(|stand_in| rest.starts_with(**stand_in))
        {
            return Some((stand_in.len(), stand_in));
        }
        self.names.iter().find_map(|name| {
            let size = prefix(rest, name);
            let fits = size > 0
                && !came_after(&text[..at], name)
                && !goes_on(&text[at + size..], name)
                && meant(text, at, size, name);
            fits.then_some((size, name.with))
        })
    }

    pub fn hide(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        let mut at = 0;
        while let Some(letter) = text[at..].chars().next() {
            if !self.starts.contains(&lower(letter)) {
                at += letter.len_utf8();
                continue;
            }
            match self.matched(text, at) {
                Some((size, with)) => {
                    if with != &text[at..at + size] {
                        out.push_str(&text[last..at]);
                        out.push_str(with);
                        last = at + size;
                    }
                    at += size;
                }
                None => at += letter.len_utf8(),
            }
        }
        out.push_str(&text[last..]);
        out
    }
}

pub fn wifi_names(text: &str) -> Vec<String> {
    let (mut id, mut ssid, mut wifi) = (String::new(), String::new(), false);
    for line in text.lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        match key.trim() {
            "id" => id = unescape(value),
            "type" => wifi = matches!(value.trim(), "wifi" | "802-11-wireless"),
            "ssid" => ssid = ssid_text(value),
            _ => {}
        }
    }
    if wifi {
        vec![spelled(&ssid), ssid, id]
    } else {
        Vec::new()
    }
}

fn spelled(name: &str) -> String {
    name.bytes()
        .map(|byte| match byte {
            b'"' | b'\\' => format!("\\{}", char::from(byte)),
            b' '..=b'~' => char::from(byte).to_string(),
            _ => format!("\\x{byte:02x}"),
        })
        .collect()
}

fn unescape(value: &str) -> String {
    value
        .replace("\\s", " ")
        .replace("\\t", "\t")
        .replace("\\\\", "\\")
}

fn ssid_text(value: &str) -> String {
    let parts: Option<Vec<u8>> = value
        .trim_end_matches(';')
        .split(';')
        .map(|part| part.parse::<u8>().ok())
        .collect();
    match parts {
        Some(bytes) if value.contains(';') => String::from_utf8_lossy(&bytes).into_owned(),
        _ => unescape(value),
    }
}

pub fn device_names(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.trim().split_once('='))
        .filter(|(key, _)| matches!(key.trim(), "Name" | "Alias"))
        .map(|(_, value)| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect()
}
