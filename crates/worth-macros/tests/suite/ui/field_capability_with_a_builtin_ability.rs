#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.employee")]
pub struct Employee {
    #[worth(capability = Ability::ReadSensitive)]
    pub salary: u64,
}

fn main() {}
