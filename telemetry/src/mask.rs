use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::LazyLock;

use regex::{Captures, Regex};
use solanum_common::log;

pub const HIDDEN: &str = "(hidden)";
pub const PUBLIC: &str = "(public)";
const HOST: u128 = u64::MAX as u128;
const OPENS: &str =
    r"-----BEGIN (?:[A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?|OpenVPN Static key V1)-----|\bPrivate-Lines:";
const CLOSES: &str = r"-----END (?:[A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?|OpenVPN Static key V1)-----|\bPrivate-MAC:[ \t]*[0-9a-fA-F]+";
const LONG: &str = r#"(?:[^\n]*[ \t"'])?[A-Za-z0-9+/=]{16,}["',;\\]{0,4}[ \t\r]*"#;
const SHORT: &str = r"(?:[^\n]*[ \t])?[A-Za-z0-9+/=]+[ \t\r]*";
const BODY: std::ops::RangeInclusive<usize> = 60..=76;
const RUN: usize = 8;
const LONGEST: usize = 400;

static DETAILS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(?m)^(.*?(?:(?i:serial(?:[ _-]?(?:number|no))?|s/n|wwn|uuid|machine[ _-]?id)"?\s*[:=]|\b(?i:sn|wwn|uuid)\s)|\s*(?i:description):|.*?(?i:title)"?(?:\s*[:=]|\s+(?:to|changed)\b)).*$"#,
    )
});
static CREDENTIALS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(?i)(token|api[_-]?key|access[_-]?key|private[_-]?key|session[_-]?id|authorization|cookie|credentials?|auth)["']?\s*[:=]|\b(bearer)\s"#,
    )
});
static VALUES: LazyLock<Regex> = LazyLock::new(|| {
    let value = r#"(?:"[^"\n]*(?:"|$)|'[^'\n]*(?:'|$)|[^\s/~]\S*)"#;
    pattern(&format!(
        r#"(?im)((?:\b|_)(?:token|api[_-]?key|access[_-]?key|private[_-]?key|session[_-]?id|authorization|cookie|credentials?|auth))["']?\s+["']?[a-z0-9_+-][a-z0-9._~+/=-]{{15,}}["']?|((?:\b|_)(?:passwd|pass|pwd))["']?\s*=\s*{value}|(["'](?:passwd|pass|pwd)["'])\s*:\s*{value}|(--pass)\s+{value}"#
    ))
});
static COMMAND: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\b(COMMAND=[^\s\]]+)[ \t]+[^\s;][^\n]*"));
static LOGIN: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)\b([a-z][a-z0-9+.-]*://)[^\s/@:]*(?::[^\s/@]*)?@"));
static QUERY: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(?i)([?&](?:code|sig)=)[^&#\s"']{8,}|([?&](?:x-amz-|x-goog-)?signature=)[^&#\s"']+|(\bhooks\.slack\.com/[a-z]+/|\bdiscord(?:app)?\.com/api/webhooks/)[^\s"'<>]+"#,
    )
});
static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|glp(?:at|tt)-[A-Za-z0-9_-]{20,}|xox[abposr]-[A-Za-z0-9-]{10,}|xapp-[A-Za-z0-9-]{10,}|sk-[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}|[rs]k_live_[A-Za-z0-9]{16,}|whsec_[A-Za-z0-9+/=]{20,}|AIza[0-9A-Za-z_-]{35}|ya29\.[A-Za-z0-9_-]{20,}|npm_[A-Za-z0-9]{36,}|pypi-[A-Za-z0-9_-]{50,}|hf_[A-Za-z0-9]{30,}|hvs\.[A-Za-z0-9_-]{20,}|SG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}|dop_v1_[0-9a-f]{40,}|eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]*)|\b(SHA256:)[A-Za-z0-9+/]{16,}={0,2}|\b(MD5:)[0-9a-fA-F]{2}(?::[0-9a-fA-F]{2}){15}|\b(bot)[0-9]{6,}:[A-Za-z0-9_-]{30,}",
    )
});
static KEY_ENDS: LazyLock<Regex> = LazyLock::new(|| pattern(&format!(r"({OPENS})|{CLOSES}")));
static KEY_START: LazyLock<Regex> = LazyLock::new(|| {
    pattern(&format!(
        r"(?m)(?:{OPENS})[^\n]*(?:\n(?:[^\n]*[ \t])?(?:(?:Version|Comment|Hash|Charset|MessageID|Proc-Type|DEK-Info):[^\n]*)?$){{0,6}}(?:(?:\n{LONG}$)+(?:\n{SHORT}$){{0,2}})?"
    ))
});
static KEY_END: LazyLock<Regex> = LazyLock::new(|| {
    pattern(&format!(
        r"(?m)^((?:[^\n]*[ \t])?)(?:[A-Za-z0-9+/=]{{16,}}[ \t\r]*\n(?:{LONG}\n)*(?:{SHORT}\n){{0,2}}[^\n]*?)?(?:{CLOSES})"
    ))
});
static UUID: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b")
});
static JOURNAL: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)(/(?:var|run)/log/journal/)[0-9a-f]{32}"));
static INET6: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)\b[0-9a-f]{1,4}(?::[0-9a-f]{0,4}){2,7}(?:(?:\.[0-9]{1,3}){3})?")
});
static INET4: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?:^|[^\w.])((?:[0-9]{1,3}\.){3}[0-9]{1,3})"));
static HARDWARE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)\b([0-9a-f]{2}(?::[0-9a-f]{2}){2}:)[0-9a-f]{2}(?::[0-9a-f]{2}){16}\b|\b([0-9a-f]{2}(?::[0-9a-f]{2}){2}:)[0-9a-f]{2}(?::[0-9a-f]{2}){10}\b|\b([0-9a-f]{2}(?::[0-9a-f]{2}){2}:)[0-9a-f]{2}(?::[0-9a-f]{2}){4}\b|\b([0-9a-f]{2}(?::[0-9a-f]{2}){2}:)[0-9a-f]{2}(?::[0-9a-f]{2}){2}\b|\b([0-9a-f]{2}(?:-[0-9a-f]{2}){2}-)[0-9a-f]{2}(?:-[0-9a-f]{2}){2}\b",
    )
});
static LABELED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(\b(?:dev_|bssid\W{0,2}|addr\W{0,2}|(?:en|wl|ww)x)[0-9a-f]{2}[_:-]?[0-9a-f]{2}[_:-]?[0-9a-f]{2}[_:-]?)[0-9a-f]{2}[_:-]?[0-9a-f]{2}[_:-]?[0-9a-f]{2}\b",
    )
});

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("the pattern is fixed")
}

pub fn word(letter: char) -> bool {
    letter.is_alphanumeric() || letter == '_'
}

fn public4(address: Ipv4Addr) -> bool {
    !(address.is_unspecified()
        || address.is_loopback()
        || address.is_multicast()
        || address.is_link_local()
        || address.is_broadcast()
        || address.is_private())
}

fn public6(address: Ipv6Addr) -> bool {
    if let Some(mapped) = address.to_ipv4_mapped() {
        return public4(mapped);
    }
    !(address.is_unspecified()
        || address.is_loopback()
        || address.is_multicast()
        || address.is_unicast_link_local()
        || address.is_unique_local())
}

fn dotted(rest: &str) -> bool {
    rest.chars()
        .take_while(|letter| letter.is_ascii_digit() || *letter == '.')
        .filter(|letter| *letter == '.')
        .count()
        >= 3
}

fn version_goes_on(rest: &str) -> bool {
    let mut letters = rest.chars();
    match letters.next() {
        Some('.') => letters.next().is_some_and(|next| next.is_ascii_digit()),
        Some('-') => {
            let after = letters.as_str();
            after.starts_with(|next: char| next.is_ascii_digit()) && !dotted(after)
        }
        Some(next) => word(next) || "~+".contains(next),
        None => false,
    }
}

pub fn ipv6(text: &str) -> String {
    INET6
        .replace_all(text, |found: &Captures| {
            let whole = found.get(0).map_or("", |whole| whole.as_str());
            let end = found.get(0).map_or(0, |whole| whole.end());
            if text[end..].chars().next().is_some_and(word) {
                return whole.to_string();
            }
            for candidate in [whole, whole.trim_end_matches(':')] {
                let Ok(address) = candidate.parse::<Ipv6Addr>() else {
                    continue;
                };
                let rest = &whole[candidate.len()..];
                if public6(address) {
                    return format!("{PUBLIC}{rest}");
                }
                if address.is_unicast_link_local() || address.is_unique_local() {
                    let network = Ipv6Addr::from(u128::from(address) & !HOST);
                    return format!("{network}{HIDDEN}{rest}");
                }
            }
            whole.to_string()
        })
        .into_owned()
}

pub fn ipv4(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for found in INET4.captures_iter(text) {
        let Some(address) = found.get(1) else {
            continue;
        };
        let public = address.as_str().parse::<Ipv4Addr>().is_ok_and(public4);
        if !public || version_goes_on(&text[address.end()..]) {
            continue;
        }
        out.push_str(&text[last..address.start()]);
        out.push_str(PUBLIC);
        last = address.end();
    }
    out.push_str(&text[last..]);
    out
}

pub fn details(text: &str) -> String {
    DETAILS
        .replace_all(text, |found: &Captures| {
            format!("{} {HIDDEN}", found[1].trim_end())
        })
        .into_owned()
}

pub fn ids(text: &str) -> String {
    let text = JOURNAL.replace_all(text, format!("${{1}}{HIDDEN}"));
    UUID.replace_all(&text, HIDDEN).into_owned()
}

pub fn hardware(text: &str) -> String {
    let text = LABELED.replace_all(text, format!("${{1}}{HIDDEN}"));
    HARDWARE
        .replace_all(&text, |found: &Captures| {
            let kept = found.iter().skip(1).flatten().next();
            format!("{}{HIDDEN}", kept.map_or("", |kept| kept.as_str()))
        })
        .into_owned()
}

fn named(text: &str, rule: &Regex, gap: &str) -> String {
    rule.replace_all(text, |found: &Captures| {
        let kept = found.iter().skip(1).flatten().next();
        format!("{}{gap}{HIDDEN}", kept.map_or("", |kept| kept.as_str()))
    })
    .into_owned()
}

pub fn credentials(text: &str) -> String {
    let text = named(&named(text, &COMMAND, " "), &VALUES, " ");
    let mut hidden = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let Some(found) = CREDENTIALS.captures(line) else {
            hidden.push_str(line);
            continue;
        };
        let end = found
            .iter()
            .skip(1)
            .flatten()
            .next()
            .map_or(0, |word| word.end());
        hidden.push_str(&line[..end]);
        hidden.push(' ');
        hidden.push_str(HIDDEN);
        if line.ends_with('\n') {
            hidden.push('\n');
        }
    }
    hidden
}

fn split_body(line: &str) -> Option<&str> {
    let line = line.trim_end();
    let start = line.rfind([' ', '\t']).map_or(0, |at| at + 1);
    let word = &line[start..];
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte);
    (BODY.contains(&word.len()) && word.bytes().all(plain)).then_some(&line[..start])
}

fn bodies(text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut hidden = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(&line) = lines.get(at) {
        let rest = lines[at..].iter();
        let run = rest.take_while(|line| split_body(line).is_some()).count();
        match split_body(line).filter(|_| run >= RUN) {
            Some(before) => {
                hidden.push_str(before);
                hidden.push_str(HIDDEN);
                hidden.push_str(if text.ends_with('\n') || at + run < lines.len() {
                    "\n"
                } else {
                    ""
                });
            }
            None => lines[at..at + run.max(1)]
                .iter()
                .for_each(|line| hidden.push_str(line)),
        }
        at += run.max(1);
    }
    hidden
}

fn whole(text: &str) -> String {
    let mut hidden = String::with_capacity(text.len());
    let (mut last, mut opened) = (0, None);
    for found in KEY_ENDS.captures_iter(text) {
        let Some(end) = found.get(0) else {
            continue;
        };
        if found.get(1).is_some() {
            opened = Some(end.start());
            continue;
        }
        let near = |start: &usize| text[*start..end.start()].lines().count() <= LONGEST;
        if let Some(start) = opened.take().filter(near) {
            hidden.push_str(&text[last..start]);
            hidden.push_str(HIDDEN);
            last = end.end();
        }
    }
    hidden.push_str(&text[last..]);
    hidden
}

pub fn keys(text: &str) -> String {
    let text = whole(text);
    let text = KEY_START.replace_all(&text, HIDDEN);
    let text = KEY_END.replace_all(&text, format!("${{1}}{HIDDEN}"));
    bodies(&text)
}

pub fn tokens(text: &str) -> String {
    let text = LOGIN.replace_all(text, format!("${{1}}{HIDDEN}@"));
    named(&named(&text, &QUERY, ""), &TOKENS, "")
}

pub fn hide(text: &str) -> String {
    let text = tokens(&credentials(&log::redact(&keys(text))));
    ipv4(&ipv6(&hardware(&ids(&details(&text)))))
}
