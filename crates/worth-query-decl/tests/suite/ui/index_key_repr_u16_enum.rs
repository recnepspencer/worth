use worth_query_decl::{WorthBinaryValue, WorthEntity, WorthIndex};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "acme.wide_code")]
#[repr(u16)]
pub enum WideCode {
    Low = 2,
    High = 256,
}

#[derive(WorthEntity)]
#[worth(name = "acme.entry")]
pub struct Entry {
    pub code: WideCode,
}

#[derive(WorthIndex)]
#[worth(name = "acme.entry_by_code", on = Entry, ordered(code))]
pub struct EntryByCode;

fn main() {}
