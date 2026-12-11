use std::ffi::CStr;
use std::path::Path;

use solanum_common::fs as files;

use crate::accounts;
use crate::mask::{HIDDEN, PUBLIC, word};

pub const HOME: &str = "~";
pub const COMPUTER: &str = "(this computer)";
pub const YOU: &str = "(you)";
pub const SOMEONE: &str = "(someone else)";
const STAND_INS: [&str; 5] = [HIDDEN, PUBLIC, COMPUTER, YOU, SOMEONE];
const GENERIC: &str = "debian solanum localhost user admin root live test guest demo default \
linux computer laptop desktop pc home dev wifi wlan network internet wireless hotspot router \
modem android iphone office free public private hidden";

struct Name {
    word: String,
    with: &'static str,
    path: bool,
    exact: bool,
}

pub struct Names {
    names: Vec<Name>,
    starts: Vec<char>,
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

fn goes_on(rest: &str, path: bool) -> bool {
    let mut letters = rest.chars();
    match letters.next() {
        Some('.') if path => letters.next().is_some_and(word),
        Some('-') if path => true,
        Some(next) => word(next),
        None => false,
    }
}

fn came_after(before: &str, path: bool) -> bool {
    before
        .chars()
        .next_back()
        .is_some_and(|last| word(last) || (path && (last == '-' || last == '.')))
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

impl Names {
    pub fn new(you: u32) -> Names {
        let people = accounts::people();
        let mut first = Vec::new();
        if let Some(person) = people.iter().find(|person| person.uid == you) {
            let home = person
                .home
                .to_string_lossy()
                .trim_end_matches('/')
                .to_string();
            if home.len() > 1 {
                first.push((home, HOME, true, true));
            }
        }
        let mut names: Vec<(String, &'static str, bool, bool)> = Vec::new();
        names.extend(
            hostnames()
                .into_iter()
                .map(|host| (host, COMPUTER, false, false)),
        );
        let (yours, others): (Vec<_>, Vec<_>) = people.iter().partition(|person| person.uid == you);
        for person in yours.into_iter().chain(others) {
            let with = if person.uid == you { YOU } else { SOMEONE };
            names.push((person.name.clone(), with, false, false));
            names.push((person.full.clone(), with, false, false));
            let parts = person.full.split_whitespace();
            names.extend(parts.map(|part| (part.to_string(), with, false, false)));
        }
        let mut found: Vec<Name> = Vec::new();
        for (word, with, path, exact) in first.into_iter().chain(names) {
            let known = found
                .iter()
                .any(|name| name.word.to_lowercase() == word.to_lowercase());
            if (exact || telling(&word)) && !known {
                found.push(Name {
                    word,
                    with,
                    path,
                    exact,
                });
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
        }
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
                && !came_after(&text[..at], name.path)
                && !goes_on(&text[at + size..], name.path);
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
