//! One ledger program released twice. `Before` declares the ledger's
//! abilities in one order; `After` reorders them, adds one before both
//! and lists the payroll namespace first. Both namespaces name an `audit`
//! ability, which is a different ability in each.

use worth_query_decl::WorthAbilities;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "payroll.abilities")]
pub enum Payroll {
    Audit,
}

pub mod before {
    use super::Payroll;
    use worth_query_decl::{
        worth_program, BranchAuthorization, RebacPolicy, WorthAbilities, WorthAction, WorthSchema,
    };

    #[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
    #[worth(abilities = "ledger.abilities")]
    pub enum Ledger {
        Audit,
        Publish,
    }

    #[derive(WorthSchema)]
    #[worth(entity = "ledger.slip")]
    pub struct Slip {
        pub amount: i64,
        #[worth(capability = Ledger::Audit)]
        pub note: i64,
    }

    #[derive(WorthSchema)]
    #[worth(entity = "ledger.payslip")]
    pub struct Payslip {
        #[worth(capability = Payroll::Audit)]
        pub salary: i64,
    }

    #[derive(WorthAction)]
    #[worth(action = "ledger.keep", writes(Slip, Payslip))]
    pub struct Keep {}

    worth_program! {
        pub struct Books;
        name: "ledger",
        entities: [Slip, Payslip],
        actions: [Keep],
        abilities: [Ledger, Payroll],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
}

pub mod after {
    use super::Payroll;
    use worth_query_decl::{
        worth_program, BranchAuthorization, RebacPolicy, WorthAbilities, WorthAction, WorthSchema,
    };

    #[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
    #[worth(abilities = "ledger.abilities")]
    pub enum Ledger {
        Export,
        Publish,
        Audit,
    }

    #[derive(WorthSchema)]
    #[worth(entity = "ledger.slip")]
    pub struct Slip {
        pub amount: i64,
        #[worth(capability = Ledger::Audit)]
        pub note: i64,
    }

    #[derive(WorthSchema)]
    #[worth(entity = "ledger.payslip")]
    pub struct Payslip {
        #[worth(capability = Payroll::Audit)]
        pub salary: i64,
    }

    #[derive(WorthAction)]
    #[worth(action = "ledger.keep", writes(Slip, Payslip))]
    pub struct Keep {}

    worth_program! {
        pub struct Books;
        name: "ledger",
        entities: [Slip, Payslip],
        actions: [Keep],
        abilities: [Payroll, Ledger],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
}
