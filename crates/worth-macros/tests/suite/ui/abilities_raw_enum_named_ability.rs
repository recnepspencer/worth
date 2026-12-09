#[derive(Clone, Copy, PartialEq, Eq, worth_macros::WorthAbilities)]
#[worth(abilities = "acme.abilities")]
#[repr(u8)]
pub enum r#Ability {
    Read = 0,
}

fn main() {}
