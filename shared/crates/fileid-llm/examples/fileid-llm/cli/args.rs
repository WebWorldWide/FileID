// SPDX-License-Identifier: Apache-2.0
use std::collections::HashMap;

use fileid_llm::error::{LlmError, Result};

/// `--key value` pairs and bare `--flag`s after the sub-command.
pub struct Args {
    values: HashMap<String, String>,
    flags: Vec<String>,
}

impl Args {
    pub fn parse(args: &[String], flag_names: &[&str]) -> Result<Self> {
        let mut values = HashMap::new();
        let mut flags = Vec::new();
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            let key = arg
                .strip_prefix("--")
                .ok_or_else(|| LlmError::format(format!("unexpected argument {arg}")))?;
            if flag_names.contains(&key) {
                flags.push(key.to_string());
            } else {
                let value = iter
                    .next()
                    .ok_or_else(|| LlmError::format(format!("--{key} needs a value")))?;
                values.insert(key.to_string(), value.clone());
            }
        }
        Ok(Self { values, flags })
    }

    pub fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f == name)
    }

    pub fn required(&self, name: &str) -> Result<&str> {
        self.values
            .get(name)
            .map(String::as_str)
            .ok_or_else(|| LlmError::Missing(format!("--{name}")))
    }

    pub fn optional(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    pub fn number<T: std::str::FromStr>(&self, name: &str, default: T) -> Result<T> {
        match self.values.get(name) {
            None => Ok(default),
            Some(text) => text
                .parse()
                .map_err(|_| LlmError::format(format!("--{name} {text} is not a valid number"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_values_flags_and_defaults() {
        let a = Args::parse(
            &strings(&["--model", "m.gguf", "--chat", "--threads", "6"]),
            &["chat"],
        )
        .unwrap();
        assert_eq!(a.required("model").unwrap(), "m.gguf");
        assert!(a.flag("chat") && !a.flag("other"));
        assert_eq!(a.number("threads", 4usize).unwrap(), 6);
        assert_eq!(a.number("ctx", 2048usize).unwrap(), 2048);
        assert!(a.required("prompt").is_err());
        assert_eq!(a.optional("prompt"), None);
    }

    #[test]
    fn bad_input_is_an_error() {
        assert!(Args::parse(&strings(&["model"]), &[]).is_err());
        assert!(Args::parse(&strings(&["--model"]), &[]).is_err());
        let a = Args::parse(&strings(&["--threads", "x"]), &[]).unwrap();
        assert!(a.number("threads", 1usize).is_err());
    }
}
