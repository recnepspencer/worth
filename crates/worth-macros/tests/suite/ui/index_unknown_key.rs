#[derive(worth_macros::WorthManagedIndex)]
#[worth(name = "acme.by_code", on = Account, ordered(code), extra = 1)]
pub struct ByCode;

#[derive(worth_macros::WorthMultikeyIndex)]
#[worth(name = "acme.terms", on = Account, bm25(title), extra = 1)]
pub struct Terms;

fn main() {}
