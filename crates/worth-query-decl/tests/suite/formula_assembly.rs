//! Assembly admits a co-disclosure class only when the spine can hold it,
//! and a derived field only when its expression reads, by name and type,
//! fields of its row's class disclosed no more strictly than it is, and
//! never itself; each refusal names the declaration at fault.

use worth_query_decl::{
    Counter, Decimal, EntityRef, Error, FormulaField, ProgramDecl, ProgramParts, WorthEntity,
    WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "formula.account")]
pub struct Account {
    pub limit: i64,
    pub rate: Decimal,
    #[worth(sensitive)]
    pub score: i64,
    #[worth(derived = "limit * 2")]
    pub headroom: i64,
    pub fee: FormulaField<Decimal>,
}

#[derive(WorthSchema)]
#[worth(entity = "formula.sub_account", disclosed_with = Account)]
pub struct SubAccount {
    pub parent: EntityRef<Account>,
    pub principal: Decimal,
    #[worth(derived = "principal * parent.rate")]
    pub interest: Decimal,
}

/// Nested classes: a row disclosed with a sub-account, itself disclosed.
#[derive(WorthSchema)]
#[worth(entity = "formula.entry", disclosed_with = SubAccount)]
pub struct Entry {
    pub sub: EntityRef<SubAccount>,
}

#[derive(WorthSchema)]
#[worth(entity = "formula.open_over_sensitive")]
pub struct OpenOverSensitive {
    #[worth(sensitive)]
    pub score: i64,
    #[worth(derived = "score + 1")]
    pub shown: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "formula.chain")]
pub struct Chain {
    #[worth(derived = "b + 1")]
    pub a: i64,
    #[worth(derived = "a + 1")]
    pub b: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "formula.typo")]
pub struct Typo {
    pub limit: i64,
    #[worth(derived = "limt * 2")]
    pub headroom: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "formula.over_formula")]
pub struct OverFormula {
    pub fee: FormulaField<i64>,
    #[worth(derived = "fee + 1")]
    pub doubled: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "formula.whole_owner", disclosed_with = Account)]
pub struct WholeOwner {
    pub parent: EntityRef<Account>,
    #[worth(derived = "parent == parent")]
    pub same: bool,
}

/// A derived interval bound: the host derives the interval from the
/// written row, which never holds the settled value.
#[derive(WorthSchema)]
#[worth(entity = "formula.span")]
pub struct Span {
    #[worth(index(interval = end))]
    pub start: i64,
    #[worth(derived = "start + 1")]
    pub end: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "formula.slot", owned_by = Account, key = slot)]
pub struct Slot {
    pub base: u32,
    #[worth(derived = "base")]
    pub slot: u32,
}

#[derive(WorthSchema)]
#[worth(entity = "formula.tally")]
pub struct Tally {
    pub base: i64,
    #[worth(derived = "base + 1")]
    pub visits: Counter,
}

fn refused_as(entities: &'static [worth_query_decl::EntityDecl], item: &str, reason: &str) {
    let parts = ProgramParts::new().entities(entities);
    match ProgramDecl::assemble("formula.program", 1, &parts) {
        Err(Error::InvalidDeclaration {
            item: found,
            reason: why,
        }) => {
            assert_eq!(found, item);
            assert!(why.contains(reason), "`{why}` should mention `{reason}`");
        }
        other => panic!("expected a refusal of `{item}`, got {other:?}"),
    }
}

#[test]
fn a_class_and_its_derived_fields_assemble() {
    const LAWFUL: ProgramParts =
        ProgramParts::new().entities(&[Account::ENTITY, SubAccount::ENTITY]);
    let program = ProgramDecl::assemble("formula.program", 1, &LAWFUL).unwrap();
    let sub = program.entity("formula.sub_account").unwrap();
    assert_eq!(
        sub.disclosure_owner().map(|class| class.owner()),
        Some("formula.account")
    );
}

#[test]
fn assembly_refuses_a_class_the_spine_cannot_hold() {
    refused_as(
        &[Account::ENTITY, SubAccount::ENTITY, Entry::ENTITY],
        "formula.entry",
        "an owner is disclosed with no other entity",
    );
}

#[test]
fn assembly_refuses_a_derived_field_reading_outside_what_it_may() {
    refused_as(&[Typo::ENTITY], "formula.typo", "field `headroom`");
    refused_as(
        &[OpenOverSensitive::ENTITY],
        "formula.open_over_sensitive",
        "field policy",
    );
    refused_as(&[Chain::ENTITY], "formula.chain", "a cycle");
    refused_as(
        &[OverFormula::ENTITY],
        "formula.over_formula",
        "reads no formula field",
    );
    refused_as(
        &[Account::ENTITY, WholeOwner::ENTITY],
        "formula.whole_owner",
        "never the owner whole",
    );
}

#[test]
fn assembly_refuses_a_derived_field_the_written_row_would_key() {
    refused_as(&[Span::ENTITY], "formula.span", "composite index");
    refused_as(
        &[Account::ENTITY, Slot::ENTITY],
        "formula.slot",
        "owned key",
    );
    refused_as(&[Tally::ENTITY], "formula.tally", "not a counter");
}
