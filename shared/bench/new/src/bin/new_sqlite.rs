use fileid_sqlite as sql;

#[path = "../../../sqlite_cases.rs"]
mod cases;

fn main() {
    cases::main("fileid-sqlite");
}
