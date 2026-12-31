//! A gate decides, and an approval trigger watches, the exact entity
//! declaration it was written for. A same-named twin shares the table and
//! fields of the program's entity but declares it otherwise, so assembly
//! refuses a gate or a trigger over the twin.

use std::num::NonZeroU8;

use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchGateDecl, BranchPolicyDecl, InvariantScope, WorthEntity,
};
use worth_query_decl::{
    lowering::ProgramParts, Ability, Landing, ProgramDecl, QuorumExpr, WorthEntity,
};

#[derive(WorthEntity)]
#[worth(name = "shelf.book")]
pub struct Book {
    pub pages: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

/// `shelf.book` with its page count declared unique.
#[derive(WorthEntity)]
#[worth(name = "shelf.book", unique(pages))]
pub struct TwinBook {
    pub pages: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

fn whole(_: &Landing) -> InvariantScope {
    InvariantScope::Table
}

const PAGED: BranchGateDecl =
    BranchGateDecl::expression::<Book>("shelf.paged", whole, "pages >= 0");
const TWIN_PAGED: BranchGateDecl =
    BranchGateDecl::expression::<TwinBook>("shelf.paged", whole, "pages >= 0");

const ONE: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

fn assembled(gate: BranchGateDecl) -> Result<ProgramDecl, worth_query_decl::Error> {
    assembled_policy(&[gate], &[])
}

fn approved(trigger: ApprovalTrigger) -> Result<ProgramDecl, worth_query_decl::Error> {
    assembled_policy(&[], &[ApprovalRule::new("shelf.reviewed", trigger, ONE)])
}

fn assembled_policy(
    gates: &[BranchGateDecl],
    approvals: &[ApprovalRule],
) -> Result<ProgramDecl, worth_query_decl::Error> {
    let gates: &'static [BranchGateDecl] = Box::leak(gates.into());
    let approvals: &'static [ApprovalRule] = Box::leak(approvals.into());
    let policies: &'static [BranchPolicyDecl] = Box::leak(Box::new([BranchPolicyDecl::new(
        "shelf.release",
        gates,
        approvals,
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
        TWIN_PAGED.subject().map(|e| (e.name(), e.table())),
        PAGED.subject().map(|e| (e.name(), e.table()))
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

#[test]
fn a_trigger_over_the_declared_entity_or_its_open_field_assembles() {
    approved(ApprovalTrigger::entity::<Book>()).unwrap();
    approved(ApprovalTrigger::field(Book::PAGES)).unwrap();
}

#[test]
fn a_trigger_over_a_same_named_twin_or_its_field_is_refused() {
    for trigger in [
        ApprovalTrigger::entity::<TwinBook>(),
        ApprovalTrigger::field(TwinBook::PAGES),
    ] {
        let refused = approved(trigger).unwrap_err().to_string();
        assert!(refused.contains("shelf.reviewed"), "{refused}");
        assert!(refused.contains("declared otherwise"), "{refused}");
    }
}
