//! Handwritten declarations pass through the same shape and class checks,
//! and a floor's group owner is the program's own declaration of it.
use worth_query_decl::{
    Counter, EntityRef, ProgramDecl, ProgramParts, ReductionDecl, RuleDecl, WorthEntity,
    WorthGroup, WorthReduction, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "bank.account")]
pub struct Account {
    pub number: i64,
}

#[derive(WorthSchema)]
#[worth(entity="bank.entry",disclosed_with=Account,via=account)]
pub struct Entry {
    pub account: EntityRef<Account>,
    pub pocket: i64,
    pub amount: i64,
    #[worth(weak_ref = "previous account assignment")]
    pub alternate: EntityRef<Account>,
    pub narrow: i32,
    pub missing: Option<i64>,
    #[worth(sensitive)]
    pub private: i64,
    pub count: Counter,
    #[worth(derived = "amount + pocket")]
    pub formula: i64,
}

#[derive(WorthGroup)]
#[worth(group="bank.pockets",groups(Entry by (Entry::POCKET)))]
pub struct Pockets;

#[derive(WorthReduction)]
#[worth(reduction="bank.total",group=Pockets,leaf(Entry::AMOUNT),summary=worth_query_decl::ExactSum<i64>)]
pub struct Total;

#[derive(WorthReduction)]
#[worth(reduction="bank.private",group=Pockets,leaf(Entry::PRIVATE),summary=worth_query_decl::ExactSum<i64>)]
pub struct Private;

fn assemble(
    reductions: &'static [ReductionDecl],
    rules: &'static [RuleDecl],
) -> Result<ProgramDecl, worth_query_decl::Error> {
    let parts = ProgramParts::new()
        .entities(&[Account::ENTITY, Entry::ENTITY])
        .reductions(reductions)
        .rules(rules);
    ProgramDecl::assemble("bank", 1, &parts)
}

const TOTAL: ReductionDecl = ReductionDecl::of::<Total>();
#[test]
fn floor_requires_its_declared_reduction() {
    const FLOOR: &[RuleDecl] = &[RuleDecl::nonnegative::<Total>("bank.floor")];
    assemble(&[TOTAL], FLOOR).unwrap();
    assert!(assemble(&[], FLOOR).is_err());
}
#[test]
fn protected_scalar_is_valid_but_foreign_optional_and_derived_inputs_are_not() {
    const VALID: &[ReductionDecl] = &[TOTAL, ReductionDecl::of::<Private>()];
    assemble(VALID, &[]).unwrap();
    const INVALID: &[ReductionDecl] = &{
        let mut cases = [TOTAL; 6];
        cases[0].via = 3;
        cases[1].keys = &[6];
        cases[2].leaf = &[5];
        cases[3].leaf = &[7];
        cases[4].leaf = &[8];
        cases[5].leaf = &[99];
        cases
    };
    for bad in INVALID {
        assert!(assemble(std::slice::from_ref(bad), &[]).is_err(), "{bad:?}");
    }
}
