//! The reference embedded in the binary. Every `luau` block is run by the test below.

use panggung_core::{Error, Result};
use std::fmt::Write;

macro_rules! topics {
    ($($name:literal),+ $(,)?) => {
        &[$(($name, include_str!(concat!("../docs/", $name, ".md")))),+]
    };
}

const TOPICS: &[(&str, &str)] = topics![
    "start",
    "commands",
    "language",
    "instance",
    "part",
    "material",
    "camera",
    "lighting",
    "animation",
    "rig",
    "model",
    "import",
    "particles",
    "physics",
    "gui",
    "sound",
    "limits",
];

/// `None` = the list of topics, "all" = everything.
pub fn docs(topic: Option<&str>) -> Result<String> {
    let title = |text: &'static str| text.lines().next().unwrap_or("").trim_start_matches("# ");
    match topic {
        None => {
            let mut out = String::from("Topics (panggung docs <topic>, or \"all\"):\n\n");
            for (name, text) in TOPICS {
                let _ = writeln!(out, "  {name:<10} {}", title(text));
            }
            out.push_str("\nStart with \"start\", then read \"limits\" before planning a scene.\n");
            Ok(out)
        }
        Some("all") => {
            let all: Vec<_> = TOPICS.iter().map(|t| t.1).collect();
            Ok(all.join("\n"))
        }
        Some(name) => TOPICS
            .iter()
            .find(|t| t.0.eq_ignore_ascii_case(name))
            .map(|t| t.1.to_string())
            .ok_or_else(|| {
                let names: Vec<_> = TOPICS.iter().map(|t| t.0).collect();
                Error::new(format!(
                    "There is no topic \"{name}\". Available: {}, all",
                    names.join(", ")
                ))
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Player, Settings};
    use crate::testing::Temp;

    /// A wrong example is worse than no example: all of them must run cleanly.
    #[test]
    fn every_example_runs() {
        let mut count = 0;
        for (name, text) in TOPICS {
            for block in text.split("```luau\n").skip(1) {
                let source = block.split("```").next().unwrap();
                let temp = Temp::new();
                let mut p = Player::open(&temp.scene(source), Settings::default()).unwrap();
                for frame in 0..45 {
                    if !p.advance_frame(frame, 1, |_, _| Ok(())).unwrap() {
                        break;
                    }
                }
                p.scene();
                assert!(
                    p.log.errors.is_empty(),
                    "{name}: {:?}\n{source}",
                    p.log.errors
                );
                assert!(
                    p.log.warnings.is_empty(),
                    "{name}: {:?}\n{source}",
                    p.log.warnings
                );
                count += 1;
            }
        }
        assert!(count > 14, "only {count} examples found");
    }

    #[test]
    fn topics_are_listed_and_found() {
        let list = docs(None).unwrap();
        for (name, text) in TOPICS {
            assert!(list.contains(name) && text.starts_with("# "), "{name}");
            assert_eq!(docs(Some(name)).unwrap(), *text);
        }
        assert!(docs(Some("all")).unwrap().len() > list.len());
        assert!(docs(Some("missing")).unwrap_err().0.contains("start"));
    }
}
