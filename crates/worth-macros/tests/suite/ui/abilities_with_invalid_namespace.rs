#[derive(Clone, Copy, PartialEq, Eq, worth_macros::WorthAbilities)]
#[worth(abilities = "")]
#[repr(u8)]
pub enum Acme {
    Publish = 0,
}

fn main() {}
