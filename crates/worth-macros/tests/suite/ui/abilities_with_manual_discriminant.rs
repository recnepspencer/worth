#[derive(Clone, Copy, PartialEq, Eq, worth_macros::WorthAbilities)]
#[worth(abilities = "acme.abilities")]
pub enum Acme {
    Publish,
    Archive = 3,
}

fn main() {}
