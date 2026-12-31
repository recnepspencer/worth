#[derive(worth_macros::WorthIndex)]
#[worth(name = "acme.by_code", on = Account, ordered(code), extra = 1)]
pub struct ByCode;

#[derive(worth_macros::WorthIndex)]
#[worth(name = "acme.terms", on = Account, bm25(title), extra = 1)]
pub struct Terms;

fn main() {}
