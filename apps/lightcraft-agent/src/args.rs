//! A command's arguments: words, `--name value` options and flags.

use std::collections::{HashMap, VecDeque};

/// Options without a value.
const FLAGS: &[&str] = &["window", "remove", "rejected"];
const OPTIONS: &[&str] = &["photo", "search", "rating", "flag", "limit", "offset", "size", "out", "quality", "format", "amount", "title", "caption"];

#[derive(Default)]
pub struct Args {
    words: VecDeque<String>,
    options: HashMap<String, Vec<String>>,
    pub help: bool,
}

impl Args {
    pub fn parse(mut argv: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut args = Self::default();
        while let Some(arg) = argv.next() {
            if arg == "--" {
                args.words.extend(argv);
                break;
            }
            if matches!(arg.as_str(), "-h" | "--help") {
                args.help = true;
                continue;
            }
            let Some(option) = arg.strip_prefix("--") else {
                args.words.push_back(arg);
                continue;
            };
            let (name, value) = match option.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (option, None),
            };
            let value = if FLAGS.contains(&name) {
                String::new()
            } else if OPTIONS.contains(&name) {
                value.or_else(|| argv.next()).ok_or_else(|| format!("--{name} needs a value"))?
            } else {
                return Err(format!("unknown option --{name} (put `--` before text that starts with --)"));
            };
            args.options.entry(name.into()).or_default().push(value);
        }
        Ok(args)
    }

    /// The next word, which has to be there: `what` it is.
    pub fn next(&mut self, what: &str) -> Result<String, String> {
        self.next_if_any().ok_or_else(|| format!("missing {what}"))
    }

    pub fn next_if_any(&mut self) -> Option<String> {
        self.words.pop_front()
    }

    /// All the words left.
    pub fn rest(&mut self) -> Vec<String> {
        self.words.drain(..).collect()
    }

    /// The last value given for `--name`.
    pub fn option(&mut self, name: &str) -> Option<String> {
        self.options.remove(name).and_then(|mut values| values.pop())
    }

    pub fn flag(&mut self, name: &str) -> bool {
        self.options.remove(name).is_some()
    }

    pub fn number(&mut self, name: &str) -> Result<Option<u64>, String> {
        self.option(name).map(|value| value.parse().map_err(|_| format!("--{name} {value:?} is not a whole number"))).transpose()
    }

    /// The photo ids of every `--photo`, which may also be a comma-separated list.
    pub fn photos(&mut self) -> Result<Vec<u64>, String> {
        let given = self.options.remove("photo").unwrap_or_default();
        given.iter().flat_map(|value| value.split(',')).map(|id| photo_id(id.trim())).collect()
    }

    /// Nothing may be left over: an argument that does nothing is a mistake to hear about.
    pub fn finish(&self) -> Result<(), String> {
        if let Some(word) = self.words.front() {
            return Err(format!("{word:?} is one argument too many (put text with spaces in quotes)"));
        }
        match self.options.keys().next() {
            Some(name) => Err(format!("--{name} has no meaning here")),
            None => Ok(()),
        }
    }
}

pub fn photo_id(text: &str) -> Result<u64, String> {
    text.parse().map_err(|_| format!("{text:?} is not a photo id (`lightcraft photos` lists them)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(args.iter().map(ToString::to_string))
    }

    #[test]
    fn options_may_stand_anywhere_and_leftovers_are_refused() {
        let mut args = parse(&["a", "--photo", "3,4", "--window", "b", "--photo=7"]).unwrap();
        assert_eq!(args.next("first"), Ok("a".into()));
        assert_eq!(args.next("second"), Ok("b".into()));
        assert!(args.finish().is_err(), "nobody asked for the photos yet");
        assert_eq!(args.photos(), Ok(vec![3, 4, 7]));
        assert!(args.flag("window"));
        assert!(args.finish().is_ok());
        assert!(parse(&["--colour", "red"]).is_err());
        assert!(parse(&["--photo"]).is_err());
        assert!(parse(&["--photo", "x"]).unwrap().photos().is_err());
    }
}
