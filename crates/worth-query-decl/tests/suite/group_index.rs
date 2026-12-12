//! Handwritten declarations pass through the same shape and class checks.
use worth_query_decl::{
    Counter, EntityRef, IndexDecl, IndexKind, ProgramDecl, ProgramParts, WorthEntity, WorthSchema,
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
    pub alternate: EntityRef<Account>,
    pub narrow: i32,
    pub missing: Option<i64>,
    #[worth(sensitive)]
    pub private: i64,
    pub count: Counter,
    #[worth(derived = "amount + pocket")]
    pub formula: i64,
}

const fn index(
    name: &'static str,
    owner: u16,
    bucket: u16,
    amount: u16,
    unit: &'static str,
) -> IndexDecl {
    IndexDecl::new(
        name,
        "bank.entry",
        IndexKind::GroupSum {
            owner,
            bucket,
            amount,
            unit,
        },
    )
}

fn assemble(indexes: &'static [IndexDecl]) -> Result<ProgramDecl, worth_query_decl::Error> {
    let parts = ProgramParts::new()
        .entities(&[Account::ENTITY, Entry::ENTITY])
        .indexes(indexes);
    ProgramDecl::assemble("bank", 1, &parts)
}

#[test]
fn class_link_numeric_width_and_unit_are_checked_even_without_a_derive() {
    const VALID: IndexDecl = index("bank.sum", 0, 1, 2, "bank.cent");
    assert!(!VALID.kind().is_multikey());
    assert_eq!(VALID.open_leading_key(Entry::ENTITY.field_decls()), None);
    assemble(&[VALID]).unwrap();
    const INVALID: &[IndexDecl] = &[
        index("bank.owner", 3, 1, 2, "bank.cent"),
        index("bank.alias", 0, 1, 1, "bank.cent"),
        index("bank.narrow", 0, 1, 4, "bank.cent"),
        index("bank.missing", 0, 5, 2, "bank.cent"),
        index("bank.private", 0, 1, 6, "bank.cent"),
        index("bank.counter", 0, 7, 2, "bank.cent"),
        index("bank.formula", 0, 1, 8, "bank.cent"),
        index("bank.unit", 0, 1, 2, ""),
        index("bank.ordinal", 0, 1, 99, "bank.cent"),
    ];
    for bad in INVALID {
        assert!(assemble(std::slice::from_ref(bad)).is_err(), "{bad:?}");
    }
    const OTHER: IndexDecl = index("bank.other", 0, 1, 2, "bank.dollar");
    assert!(assemble(&[VALID, OTHER]).is_err());
}
