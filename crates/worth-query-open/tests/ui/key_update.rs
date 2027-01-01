use worth::prelude::*;
#[entity(name = "bank.entry", key(account, code), edits(set(code)))]
pub struct Entry {
    pub account: u64,
    pub code: u64,
}
fn main() {}
