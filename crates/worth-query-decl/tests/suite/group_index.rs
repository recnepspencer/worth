//! Handwritten declarations pass through the same shape and class checks,
//! and a floor's group owner is the program's own declaration of it.
use worth_query_decl::{
    Counter, EntityRef, GroupIndex, IndexDecl, IndexKind, ProgramDecl, ProgramParts, RuleDecl,
    WorthEntity, WorthIndex, WorthSchema,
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
    floored(indexes, &[])
}

fn floored(
    indexes: &'static [IndexDecl],
    rules: &'static [RuleDecl],
) -> Result<ProgramDecl, worth_query_decl::Error> {
    let parts = ProgramParts::new()
        .entities(&[Account::ENTITY, Entry::ENTITY])
        .indexes(indexes)
        .rules(rules);
    ProgramDecl::assemble("bank", 1, &parts)
}

/// `bank.account` with its number declared unique.
#[derive(WorthSchema)]
#[worth(entity = "bank.account", unique(number))]
pub struct TwinAccount {
    pub number: i64,
}

const POCKETS: IndexDecl = index("bank.pockets", 0, 1, 2, "bank.cent");

/// The pockets of each account, grouped by the declared account.
pub struct Pockets;
impl WorthIndex for Pockets {
    type On = Entry;
    const INDEX: IndexDecl = POCKETS;
}
impl GroupIndex for Pockets {
    type Owner = Account;
}

/// The same index, grouped by the twin account.
pub struct TwinPockets;
impl WorthIndex for TwinPockets {
    type On = Entry;
    const INDEX: IndexDecl = POCKETS;
}
impl GroupIndex for TwinPockets {
    type Owner = TwinAccount;
}

#[test]
fn a_floor_grouped_by_a_twin_owner_is_refused_at_assembly() {
    const FLOOR: &[RuleDecl] = &[RuleDecl::nonnegative::<Pockets>("bank.floor")];
    const TWIN_FLOOR: &[RuleDecl] = &[RuleDecl::nonnegative::<TwinPockets>("bank.floor")];
    assert_eq!(TwinAccount::ENTITY.table(), Account::ENTITY.table());
    assert_ne!(TwinAccount::ENTITY, Account::ENTITY);
    floored(&[POCKETS], FLOOR).unwrap();
    let refused = floored(&[POCKETS], TWIN_FLOOR).unwrap_err().to_string();
    assert!(refused.contains("bank.floor"), "{refused}");
    assert!(refused.contains("foreign group class"), "{refused}");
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
