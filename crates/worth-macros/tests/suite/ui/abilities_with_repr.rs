#[derive(Clone, Copy, PartialEq, Eq, worth_macros::WorthAbilities)]
#[worth(name = "acme.abilities")]
#[repr(u8)]
pub enum Acme {
    Publish,
    Archive,
}

fn main() {}
