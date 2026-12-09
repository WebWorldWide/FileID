//! The engine's `util::uuid`, built from the engine's source (see build.rs).
#![allow(dead_code)]

use std::fmt::Write;

mod platform {
    include!(concat!(env!("OUT_DIR"), "/fill_random.rs"));
}

mod uuid {
    include!(concat!(env!("OUT_DIR"), "/uuid.rs"));
}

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
    cases::main("in-house");
}
