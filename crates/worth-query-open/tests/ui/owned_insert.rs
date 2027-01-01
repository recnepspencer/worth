use worth::prelude::*;
#[entity(name = "bank.entry", owned_by = Parent, edits(insert))]
pub struct Entry {
    pub account: u64,
    pub code: u64,
}
fn main() {}
