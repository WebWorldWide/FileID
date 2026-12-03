// SPDX-License-Identifier: Apache-2.0
//! Tiny helpers for writing one-line JSON objects.

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[derive(Default)]
pub struct Object {
    fields: Vec<String>,
}

impl Object {
    pub fn raw(mut self, key: &str, value: impl std::fmt::Display) -> Self {
        self.fields.push(format!("{}:{value}", escape(key)));
        self
    }

    pub fn string(self, key: &str, value: &str) -> Self {
        self.raw(key, escape(value))
    }

    pub fn number(self, key: &str, value: f64) -> Self {
        if value.is_finite() {
            self.raw(key, format!("{value:.4}"))
        } else {
            self.raw(key, "null")
        }
    }

    pub fn ids(self, key: &str, ids: &[u32]) -> Self {
        let list: Vec<String> = ids.iter().map(u32::to_string).collect();
        self.raw(key, format!("[{}]", list.join(",")))
    }

    pub fn finish(self) -> String {
        format!("{{{}}}", self.fields.join(","))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fileid_llm::json::Json;

    #[test]
    fn output_parses_back_with_the_json_reader() {
        let line = Object::default()
            .string("text", "a\"b\\c\n\t\u{1}é😀")
            .number("rate", 12.3456)
            .number("bad", f64::NAN)
            .ids("ids", &[1, 22, 333])
            .raw("n", 7)
            .finish();
        let parsed = Json::parse(&line).unwrap();
        assert_eq!(
            parsed.get("text").unwrap().as_str(),
            Some("a\"b\\c\n\t\u{1}é😀")
        );
        assert_eq!(parsed.get("rate").unwrap().as_f64(), Some(12.3456));
        assert_eq!(parsed.get("bad"), Some(&Json::Null));
        assert_eq!(parsed.get("ids").unwrap().as_array().unwrap().len(), 3);
        assert_eq!(parsed.get("n").unwrap().as_f64(), Some(7.0));
    }
}
