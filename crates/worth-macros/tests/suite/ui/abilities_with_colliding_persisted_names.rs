#[derive(Clone, Copy, PartialEq, Eq, worth_macros::WorthAbilities)]
#[worth(abilities = "acme.abilities")]
#[allow(non_camel_case_types)]
pub enum Acme {
    ReadSymbol,
    read_symbol,
}

fn main() {}
