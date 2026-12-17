#[derive(Clone, Copy, PartialEq, Eq, worth_macros::WorthAbilities)]
#[worth(abilities = "acme.abilities")]
pub enum Ability {
    Read,
}

fn main() {}
