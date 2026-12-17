use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthAbilities};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "acme.abilities")]
pub enum Publishing {
    Publish,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "acme.abilities")]
pub enum Payroll {
    SeeSalary,
}

worth_program! {
    pub struct Acme;
    name: "acme.app",
    abilities: [Publishing, Payroll],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() {}
