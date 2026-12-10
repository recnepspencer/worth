#[derive(Clone, Copy, worth_macros::WorthAbilities)]
#[worth(abilities = "acme.abilities")]
#[repr(u8)]
pub enum Acme {
    SeeSalary = 0,
}

#[derive(worth_macros::WorthSchema)]
#[worth(entity = "acme.employee")]
pub struct Employee {
    #[worth(sensitive, capability = Acme::SeeSalary)]
    pub salary: u64,
}

fn main() {}
