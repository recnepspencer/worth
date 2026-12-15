//! A gate decides the exact entity declaration it was written for. A
//! same-named twin shares the table and fields of the program's entity but
//! declares it otherwise, so assembly refuses a gate over the twin.

use worth_query_decl::{
    BranchGateDecl, BranchPolicyDecl, Landing, ProgramDecl, ProgramParts, ScopeSelect, WorthEntity,
    WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "shelf.book")]
pub struct Book {
    pub pages: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

/// `shelf.book` with its page count declared unique.
#[derive(WorthSchema)]
#[worth(entity = "shelf.book", unique(pages))]
pub struct TwinBook {
    pub pages: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

fn whole(_: &Landing) -> ScopeSelect {
    ScopeSelect::Table
}

const PAGED: BranchGateDecl =
    BranchGateDecl::expression::<Book>("shelf.paged", whole, "pages >= 0");
const TWIN_PAGED: BranchGateDecl =
    BranchGateDecl::expression::<TwinBook>("shelf.paged", whole, "pages >= 0");

fn assembled(gate: BranchGateDecl) -> Result<ProgramDecl, worth_query_decl::Error> {
    let gates: &'static [BranchGateDecl] = Box::leak(Box::new([gate]));
    let policies: &'static [BranchPolicyDecl] = Box::leak(Box::new([BranchPolicyDecl::new(
        "shelf.release",
        gates,
        &[],
    )]));
    let parts = ProgramParts::new()
        .entities(&[Book::ENTITY])
        .policies(policies);
    ProgramDecl::assemble("shelf", 1, &parts)
}

#[test]
fn a_twin_shares_the_table_and_fields_but_not_the_declaration() {
    assert_eq!(TwinBook::ENTITY.table(), Book::ENTITY.table());
    assert_eq!(TwinBook::ENTITY.field_decls(), Book::ENTITY.field_decls());
    assert_ne!(TwinBook::ENTITY, Book::ENTITY);
    assert_eq!(
        (TWIN_PAGED.entity(), TWIN_PAGED.table()),
        (PAGED.entity(), PAGED.table())
    );
}

#[test]
fn a_gate_over_the_declared_entity_assembles_and_lowers() {
    assembled(PAGED).unwrap();
    PAGED.lower(&Book::ENTITY).unwrap();
}

#[test]
fn a_gate_over_a_same_named_twin_is_refused() {
    let refused = assembled(TWIN_PAGED).unwrap_err().to_string();
    assert!(refused.contains("shelf.paged"), "{refused}");
    assert!(refused.contains("declared otherwise"), "{refused}");
    let lowered = TWIN_PAGED.lower(&Book::ENTITY).unwrap_err().to_string();
    assert!(lowered.contains("declared otherwise"), "{lowered}");
}
