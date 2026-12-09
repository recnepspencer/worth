#[derive(Clone, Copy, PartialEq, Eq, worth_macros::WorthAbilities)]
#[worth(abilities = "acme.abilities")]
#[repr(u8)]
pub enum Acme {
    Publish = 0,
    Archive = 64,
}

fn main() {}
