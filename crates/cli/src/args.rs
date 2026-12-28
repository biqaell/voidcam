//! Small argument parser: `--name value`, `--name=value`, switches, and positional arguments.

use panggung_core::{Error, Result};
use std::path::PathBuf;

/// (long name, takes a value). `-o` is short for `--out`.
pub type Flags = &'static [(&'static str, bool)];

#[derive(Debug, Default)]
pub struct Args {
    pub plain: Vec<String>,
    named: Vec<(&'static str, String)>,
}

impl Args {
    pub fn parse(list: &[String], flags: Flags) -> Result<Self> {
        let mut out = Self::default();
        let mut list = list.iter();
        while let Some(word) = list.next() {
            if word == "--" {
                out.plain.extend(list.cloned());
                break;
            }
            let word = if word == "-o" { "--out" } else { word };
            let Some(rest) = word.strip_prefix("--") else {
                if word.len() > 1 && word.starts_with('-') && word.parse::<f64>().is_err() {
                    return Err(unknown(word, flags));
                }
                out.plain.push(word.into());
                continue;
            };
            let (name, inline) = match rest.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (rest, None),
            };
            let (name, takes) = *flags
                .iter()
                .find(|f| f.0 == name)
                .ok_or_else(|| unknown(word, flags))?;
            let value = match (takes, inline) {
                (true, Some(value)) => value,
                (true, None) => list
                    .next()
                    .cloned()
                    .ok_or_else(|| Error::new(format!("--{name} needs a value")))?,
                (false, None) => String::new(),
                (false, Some(_)) => {
                    return Err(Error::new(format!("--{name} does not take a value")));
                }
            };
            out.named.push((name, value));
        }
        Ok(out)
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.named
            .iter()
            .filter(move |n| n.0 == name)
            .map(|n| n.1.as_str())
    }

    /// The last value wins, so an option can be overridden at the end of the command.
    pub fn text<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        self.all(name).last()
    }

    pub fn has(&self, name: &str) -> bool {
        self.all(name).next().is_some()
    }

    pub fn number<T: std::str::FromStr>(&self, name: &str) -> Result<Option<T>> {
        self.text(name)
            .map(|text| {
                text.parse().map_err(|_| {
                    Error::new(format!("--{name} needs a valid number, not \"{text}\""))
                })
            })
            .transpose()
    }

    /// Positional argument number `index`, or an error that says what is missing.
    pub fn path(&self, index: usize, what: &str) -> Result<PathBuf> {
        self.plain
            .get(index)
            .map(PathBuf::from)
            .ok_or_else(|| Error::new(format!("Missing argument: {what}")))
    }

    pub fn at_most(&self, count: usize) -> Result<()> {
        match self.plain.get(count) {
            Some(extra) => Err(Error::new(format!(
                "Unknown argument \"{extra}\". Paths that contain spaces must be quoted"
            ))),
            None => Ok(()),
        }
    }
}

fn unknown(word: &str, flags: Flags) -> Error {
    let known: Vec<_> = flags.iter().map(|f| format!("--{}", f.0)).collect();
    Error::new(if known.is_empty() {
        format!("Unknown option {word}; this command has no options")
    } else {
        format!("Unknown option {word}. Available: {}", known.join(" "))
    })
}

/// `1280x720`.
pub fn size(text: &str) -> Result<(u32, u32)> {
    text.split_once(['x', 'X'])
        .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)))
        .filter(|(w, h)| (1..=16384).contains(w) && (1..=16384).contains(h))
        .ok_or_else(|| {
            Error::new(format!(
                "Invalid size \"{text}\"; a correct example: 1280x720"
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Args> {
        let list: Vec<String> = line.split(' ').map(Into::into).collect();
        Args::parse(&list, &[("out", true), ("time", true), ("json", false)])
    }

    #[test]
    fn reads_every_form() {
        let a = parse("a.luau --time 1 --time=2.5 -o x.png --json -3").unwrap();
        assert_eq!(a.plain, ["a.luau", "-3"]);
        assert_eq!(a.all("time").collect::<Vec<_>>(), ["1", "2.5"]);
        assert_eq!(a.number::<f64>("time").unwrap(), Some(2.5));
        assert_eq!(a.text("out"), Some("x.png"));
        assert!(a.has("json") && a.at_most(1).is_err());
        assert_eq!(parse("-- --json").unwrap().plain, ["--json"]);
    }

    #[test]
    fn rejects_mistakes() {
        for line in ["--tiem 1", "-x", "--time", "--json=1"] {
            assert!(parse(line).is_err(), "{line}");
        }
        assert!(parse("--time one").unwrap().number::<f64>("time").is_err());
        assert_eq!(size("1280x720").unwrap(), (1280, 720));
        for text in ["720p", "0x10", "10x", "99999x1", "-1x5"] {
            assert!(size(text).is_err(), "{text}");
        }
    }
}
