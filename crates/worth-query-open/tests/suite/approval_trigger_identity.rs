//! An approval trigger watches the exact entity declaration it was written
//! for. A same-named twin shares the program entity's table and fields but
//! declares it otherwise, so a home whose policy triggers on the twin, or
//! on the twin's field, refuses to open.

use std::num::NonZeroU8;

use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchPolicyDecl, WorthBranchPolicy, WorthEntity,
};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, QuorumExpr, RebacPolicy, WorthBranch, WorthEntity,
    WorthProgram,
};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

use super::fixture::{clock, HOME};

#[derive(WorthEntity)]
#[worth(name = "ledger.sheet")]
pub struct Sheet {
    pub total: i64,
}

/// `ledger.sheet` with its total declared unique.
#[derive(WorthEntity)]
#[worth(name = "ledger.sheet", unique(total))]
pub struct TwinSheet {
    pub total: i64,
}

const ONE: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

macro_rules! program {
    ($program:ident, $policy:ident, $main:ident, $trigger:expr) => {
        pub struct $policy;
        impl worth_query_decl::__macro::WorthDeclaration for $policy {
            type Kind = worth_query_decl::lowering::Policy;
            type Binding = worth_query_decl::__macro::ManualBound;
            const ENTRY: worth_query_decl::__macro::ProgramEntry =
                worth_query_decl::__macro::ProgramEntry::Policy(
                    <Self as WorthBranchPolicy>::POLICY,
                );
        }
        impl WorthBranchPolicy for $policy {
            const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
                "ledger.release",
                &[],
                &[ApprovalRule::new("ledger.reviewed", $trigger, ONE)],
            );
        }
        #[derive(WorthBranch)]
        #[worth(name = "main", policy = $policy, forbid_direct_writes)]
        pub struct $main;
        worth_program! {
                pub struct $program;
                name: "ledger",

        declare: [$policy, $main, Sheet],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
            }
    };
}

program!(
    Declared,
    DeclaredRelease,
    DeclaredMain,
    ApprovalTrigger::entity::<Sheet>()
);
program!(
    Fielded,
    FieldedRelease,
    FieldedMain,
    ApprovalTrigger::field(Sheet::TOTAL)
);
program!(
    Twinned,
    TwinnedRelease,
    TwinnedMain,
    ApprovalTrigger::entity::<TwinSheet>()
);
program!(
    TwinField,
    TwinFieldRelease,
    TwinFieldMain,
    ApprovalTrigger::field(TwinSheet::TOTAL)
);

/// Why the home refused to open, if it did.
fn refusal<P: WorthProgram>() -> Option<String>
where
    P::Parts: worth_query_open::InstallParts<P>,
{
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    worth_query_open::HomeBuilder::<P>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .err()
        .map(|refused| refused.to_string())
}

#[test]
fn a_twin_shares_the_table_and_fields_but_not_the_declaration() {
    assert_eq!(TwinSheet::ENTITY.table(), Sheet::ENTITY.table());
    assert_eq!(TwinSheet::ENTITY.field_decls(), Sheet::ENTITY.field_decls());
    assert_ne!(TwinSheet::ENTITY, Sheet::ENTITY);
}

#[test]
fn a_trigger_on_the_declared_entity_or_its_field_opens() {
    assert_eq!(refusal::<Declared>(), None);
    assert_eq!(refusal::<Fielded>(), None);
}

#[test]
fn a_trigger_on_a_same_named_twin_or_its_field_refuses_the_open() {
    for refused in [refusal::<Twinned>(), refusal::<TwinField>()] {
        let refused = refused.unwrap_or_default();
        assert!(refused.contains("ledger.reviewed"), "{refused}");
        assert!(refused.contains("declared otherwise"), "{refused}");
    }
}
