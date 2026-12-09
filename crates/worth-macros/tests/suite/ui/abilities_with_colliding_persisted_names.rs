#[derive(Clone, Copy, PartialEq, Eq, worth_macros::WorthAbilities)]
#[worth(abilities = "acme.abilities")]
#[allow(non_camel_case_types)]
#[repr(u8)]
pub enum Acme {
    ReadSymbol = 0,
    read_symbol = 1,
}

fn main() {}
