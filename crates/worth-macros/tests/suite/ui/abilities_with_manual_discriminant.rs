#[derive(Clone, Copy, PartialEq, Eq, worth_macros::WorthAbilities)]
#[worth(name = "acme.abilities")]
pub enum Acme {
    Publish,
    Archive = 3,
}

fn main() {}
