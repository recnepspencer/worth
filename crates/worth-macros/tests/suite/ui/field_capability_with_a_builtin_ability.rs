#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.employee")]
pub struct Employee {
    #[worth(capability = Ability::ReadSensitive)]
    pub salary: u64,
}

fn main() {}
