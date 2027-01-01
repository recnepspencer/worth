//! One ledger program released twice. `Before` declares the ledger's
//! abilities in one order; `After` reorders them, adds one before both
//! and lists the payroll namespace first. Both namespaces name an `audit`
//! ability, which is a different ability in each.

use worth_query_decl::WorthAbilities;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "payroll.abilities")]
pub enum Payroll {
    Audit,
}

pub mod before {
    use super::Payroll;
    use worth_query_decl::{
        worth_program, BranchAuthorization, EntityId, RebacPolicy, WorthAbilities, WorthEntity,
    };
    use worth_query_host::{Draft, Error};

    #[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
    #[worth(name = "ledger.abilities")]
    pub enum Ledger {
        Audit,
        Publish,
    }

    #[derive(WorthEntity)]
    #[worth(name = "ledger.slip")]
    pub struct Slip {
        pub amount: i64,
        #[worth(capability = Ledger::Audit)]
        pub note: i64,
    }

    #[derive(WorthEntity)]
    #[worth(name = "ledger.payslip")]
    pub struct Payslip {
        #[worth(capability = Payroll::Audit)]
        pub salary: i64,
    }

    #[worth_query_host::action(ephemeral, name = "ledger.keep", writes(Slip, Payslip))]
    pub fn keep(
        w: &mut Draft<'_, Books, Keep>,
        amount: i64,
        note: i64,
        salary: i64,
    ) -> Result<(EntityId, EntityId), Error> {
        let slip = w.insert(Slip { amount, note })?;
        let payslip = w.insert(Payslip { salary })?;
        Ok((slip.id(), payslip.id()))
    }

    worth_program! {
        pub struct Books;
        name: "ledger",



    declare: [Slip, Payslip, Ledger, Payroll, Keep],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
}

pub mod after {
    use super::Payroll;
    use worth_query_decl::{
        worth_program, BranchAuthorization, EntityId, RebacPolicy, WorthAbilities, WorthEntity,
    };
    use worth_query_host::{Draft, Error};

    #[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
    #[worth(name = "ledger.abilities")]
    pub enum Ledger {
        Export,
        Publish,
        Audit,
    }

    #[derive(WorthEntity)]
    #[worth(name = "ledger.slip")]
    pub struct Slip {
        pub amount: i64,
        #[worth(capability = Ledger::Audit)]
        pub note: i64,
    }

    #[derive(WorthEntity)]
    #[worth(name = "ledger.payslip")]
    pub struct Payslip {
        #[worth(capability = Payroll::Audit)]
        pub salary: i64,
    }

    #[worth_query_host::action(ephemeral, name = "ledger.keep", writes(Slip, Payslip))]
    pub fn keep(
        w: &mut Draft<'_, Books, Keep>,
        amount: i64,
        note: i64,
        salary: i64,
    ) -> Result<(EntityId, EntityId), Error> {
        let slip = w.insert(Slip { amount, note })?;
        let payslip = w.insert(Payslip { salary })?;
        Ok((slip.id(), payslip.id()))
    }

    worth_program! {
        pub struct Books;
        name: "ledger",



    declare: [Slip, Payslip, Payroll, Ledger, Keep],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
}
