use serde_json::{Map, Value};
use solanum_common::run::Limit;

pub const COREDUMP: &str = "fc2e22bc6ee647b6b90729ab34a250b1";
pub const UNIT_FAILED: &str = "d9b373ed55a64feb8242e02dbe79a49c";
pub const SESSION_STOPPED: &str = "3354939424b4456d9802ca8333ed424a";
const SECONDS: u64 = 120;
const MOST: usize = 48 << 20;

pub type Entry = Map<String, Value>;

pub struct Read {
    pub text: String,
    pub problem: Option<String>,
}

pub fn read<S: AsRef<str>>(args: &[S]) -> Read {
    let mut all = vec!["--no-pager", "--quiet"];
    all.extend(args.iter().map(AsRef::as_ref));
    let output = match Limit::secs(SECONDS)
        .most(MOST)
        .english()
        .capture("journalctl", &all)
    {
        Ok(output) => output,
        Err(error) => {
            return Read {
                text: String::new(),
                problem: Some(error.to_string()),
            };
        }
    };
    let problem = if output.ok() {
        None
    } else if output.timed_out {
        Some(format!("it took longer than {SECONDS} seconds"))
    } else if output.cut_short {
        Some(format!("it wrote more than {} MB", MOST >> 20))
    } else {
        let errors = output.errors().trim().to_string();
        Some(match output.code {
            _ if !errors.is_empty() => errors,
            Some(code) => format!("it ended with code {code}"),
            None => "it was stopped".to_string(),
        })
    };
    Read {
        text: output.text(),
        problem,
    }
}

impl Read {
    pub fn said(&self) -> String {
        let text = self.text.trim_end_matches('\n');
        match &self.problem {
            Some(problem) => {
                format!("journalctl failed: {problem}\n{text}")
                    .trim_end()
                    .to_string()
                    + "\n"
            }
            None if text.trim().is_empty() => "None.\n".to_string(),
            None => format!("{text}\n"),
        }
    }

    pub fn entries(&self) -> Vec<Entry> {
        entries(&self.text)
    }
}

pub fn entries(text: &str) -> Vec<Entry> {
    text.lines().filter_map(entry).collect()
}

pub fn entry(line: &str) -> Option<Entry> {
    match serde_json::from_str::<Value>(line) {
        Ok(Value::Object(entry)) => Some(entry),
        _ => None,
    }
}

fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Array(items) if items.first().is_some_and(Value::is_number) => {
            let bytes: Vec<u8> = items
                .iter()
                .filter_map(|item| item.as_u64().and_then(|byte| u8::try_from(byte).ok()))
                .collect();
            String::from_utf8_lossy(&bytes).into_owned()
        }
        Value::Array(items) => items.first().map(text).unwrap_or_default(),
        _ => String::new(),
    }
}

pub fn field(entry: &Entry, name: &str) -> String {
    entry.get(name).map(text).unwrap_or_default()
}
