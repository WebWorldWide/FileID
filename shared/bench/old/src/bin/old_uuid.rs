//! uuid 1.29.3 with the `v4` feature, as the engine used it before 155c9f5a.
use std::fmt::Write;

#[path = "../../../uuid_cases.rs"]
mod cases;

pub type Id = uuid::Uuid;

pub fn new_v4() -> Id {
    Id::new_v4()
}

pub fn parse(text: &str) -> Option<Id> {
    Id::parse_str(text).ok()
}

pub fn write_hyphenated(id: &Id, out: &mut String) {
    write!(out, "{id}").unwrap();
}

pub fn write_simple(id: &Id, out: &mut String) {
    write!(out, "{}", id.simple()).unwrap();
}

pub fn first_byte(id: &Id) -> u8 {
    id.as_bytes()[0]
}

fn main() {
    cases::main("uuid");
}
