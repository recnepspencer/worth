#[derive(Clone, Copy, worth_macros::WorthAbilities)]
#[worth(name = "acme.abilities")]
pub enum Acme {
    SeeSalary,
}

#[derive(worth_macros::WorthEntity)]
#[worth(name = "acme.employee")]
pub struct Employee {
    #[worth(sensitive, capability = Acme::SeeSalary)]
    pub salary: u64,
}

fn main() {}
