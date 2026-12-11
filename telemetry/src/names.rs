use crate::accounts;
use crate::mask::{HIDDEN, PUBLIC, word};

pub const HOME: &str = "~";
const STAND_INS: [&str; 2] = [HIDDEN, PUBLIC];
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

impl Names {
    pub fn new(you: u32) -> Names {
        let mut found = Vec::new();
        let people = accounts::people();
        if let Some(person) = people.iter().find(|person| person.uid == you) {
            let home = person
                .home
                .to_string_lossy()
                .trim_end_matches('/')
                .to_string();
            if home.len() > 1 {
                found.push(Name {
                    word: home,
                    with: HOME,
                    path: true,
                    exact: true,
                });
            }
        }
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
