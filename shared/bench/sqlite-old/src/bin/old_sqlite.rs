use rusqlite as sql;

#[path = "../../../sqlite_cases.rs"]
mod cases;

fn main() {
    cases::main("rusqlite");
}
