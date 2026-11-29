//! A schema refuses ownership that names no one owner, no child key, a deletion
//! law other than its own or a cascade that returns to its start.
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    worth_query_native_scalar_bindings, WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use ApplicationRelationOwnershipDenial as Cause;

worth_query_native_scalar_bindings!(pub Codecs);

/// Two kinds, each with one equality key and one plain field.
macro_rules! owned_pair {
    ($module:ident, $left_key:expr, $left_to:ident, left($($left_relation:ident)?), right($($right_relation:ident)?), $($item:item)*) => {
        mod $module {
            use super::*;

            #[derive(WorthQuerySchema)]
            #[worth_query(schema, owner = "worth.owned-pair", bindings = Codecs, members(Left, Right))]
            pub struct Pair;

            #[derive(WorthQuerySchema)]
            #[worth_query(entity, aspects(LeftFacts), relations(LeftOf $(, $left_relation)?))]
            pub struct Left;

            #[derive(WorthQuerySchema)]
            #[worth_query(entity, aspects(RightFacts), relations($($right_relation)?))]
            pub struct Right;

            #[derive(WorthQueryRecord)]
            #[worth_query(bindings = Codecs, aspect = LeftFacts, fragment = Pair, entity = Left)]
            pub struct LeftRow {
                #[worth_query(equality)]
                pub left_key: u64,
                pub left_note: u64,
            }

            #[derive(WorthQueryRecord)]
            #[worth_query(bindings = Codecs, aspect = RightFacts, fragment = Pair, entity = Right)]
            pub struct RightRow {
                #[worth_query(equality)]
                pub right_key: u64,
            }

            #[derive(WorthQueryRelation)]
            #[worth_query(
                from = Left,
                to = $left_to,
                cardinality = ApplicationRelationCardinality::exactly_one_target(),
                owned(key = $left_key, cascade_delete = true)
            )]
            pub struct LeftOf;

            $($item)*
        }
    };
}

owned_pair!(coherent, LeftRow::COL.left_key, Right, left(), right(),);
owned_pair!(foreign_key, RightRow::COL.right_key, Right, left(), right(),);
owned_pair!(
    unindexed_key,
    LeftRow::COL.left_note,
    Right,
    left(),
    right(),
);
owned_pair!(self_cycle, LeftRow::COL.left_key, Left, left(), right(),);
owned_pair!(
    cycle,
    LeftRow::COL.left_key,
    Right,
    left(),
    right(RightOf),
    #[derive(WorthQueryRelation)]
    #[worth_query(
        from = Right,
        to = Left,
        cardinality = ApplicationRelationCardinality::exactly_one_target(),
        owned(key = RightRow::COL.right_key, cascade_delete = true)
    )]
    pub struct RightOf;
);
// A cycle of owners that keep their children cascades nowhere.
owned_pair!(
    keeping_cycle,
    LeftRow::COL.left_key,
    Right,
    left(),
    right(RightOf),
    #[derive(WorthQueryRelation)]
    #[worth_query(
        from = Right,
        to = Left,
        cardinality = ApplicationRelationCardinality::exactly_one_target(),
        owned(key = RightRow::COL.right_key, cascade_delete = false)
    )]
    pub struct RightOf;
);
owned_pair!(
    second_owner,
    LeftRow::COL.left_key,
    Right,
    left(AlsoOf),
    right(),
    #[derive(WorthQueryRelation)]
    #[worth_query(
        from = Left,
        to = Right,
        cardinality = ApplicationRelationCardinality::exactly_one_target(),
        owned(key = LeftRow::COL.left_key, cascade_delete = false)
    )]
    pub struct AlsoOf;
);
owned_pair!(
    unowned_cascade,
    LeftRow::COL.left_key,
    Right,
    left(),
    right(RightOf),
    #[derive(WorthQueryRelation)]
    #[worth_query(
        from = Right,
        to = Left,
        deletion = ApplicationRelationDeletionPolicy::CascadeDeleteEntities
    )]
    pub struct RightOf;
);

/// An authored ownership beside a deletion law the derive would not emit.
macro_rules! authored_ownership {
    ($module:ident, $cascade_delete:literal, $deletion:ident) => {
        owned_pair!(
            $module,
            LeftRow::COL.left_key,
            Right,
            left(),
            right(RightOf),
            pub struct RightOf;
            impl Relation for RightOf {
                const NAME: &'static str = "RightOf";
                type To = Left;
                const CARDINALITY: ApplicationRelationCardinality =
                    ApplicationRelationCardinality::exactly_one_target();
                const DELETION: ApplicationRelationDeletionPolicy =
                    ApplicationRelationDeletionPolicy::$deletion;
                const OWNED: Option<ApplicationRelationOwnership> =
                    Some(ApplicationRelationOwnership::new(
                        RightRow::COL.right_key.owned_child_key(),
                        $cascade_delete,
                        Self::CARDINALITY,
                    ));
            }
        );
    };
}

authored_ownership!(cascade_that_rejects, true, RejectDeleteWithLiveRelations);
authored_ownership!(keeping_that_cascades, false, CascadeDeleteEntities);
authored_ownership!(keeping_that_dangles, false, RetainDanglingForAudit);
authored_ownership!(keeping_that_unlinks, false, CascadeDeleteRelations);

macro_rules! refusal {
    ($module:ident) => {
        match declaration_builder($module::Pair).and_then(|builder| builder.build()) {
            Ok(_) => None,
            Err(ApplicationSchemaDeclarationDenial::InvalidRelationOwnership { cause, .. }) => {
                Some(cause)
            }
            Err(other) => panic!("another denial: {other}"),
        }
    };
}

#[test]
fn ownership_needs_the_childs_own_indexed_key_and_an_acyclic_cascade() {
    assert_eq!(refusal!(coherent), None);
    assert_eq!(refusal!(foreign_key), Some(Cause::KeyNotOnChild));
    assert_eq!(
        refusal!(unindexed_key),
        Some(Cause::KeyNotRequiredEqualityField)
    );
    assert_eq!(refusal!(self_cycle), Some(Cause::CascadeCycle));
    assert_eq!(refusal!(cycle), Some(Cause::CascadeCycle));
    assert_eq!(refusal!(keeping_cycle), None);
}

#[test]
fn a_child_kind_has_one_owning_relation() {
    assert_eq!(refusal!(second_owner), Some(Cause::SecondOwner));
}

#[test]
fn ownership_and_its_deletion_law_decide_each_other() {
    assert_eq!(refusal!(unowned_cascade), Some(Cause::DeletionPolicy));
    assert_eq!(refusal!(cascade_that_rejects), Some(Cause::DeletionPolicy));
    assert_eq!(refusal!(keeping_that_cascades), Some(Cause::DeletionPolicy));
    assert_eq!(refusal!(keeping_that_dangles), Some(Cause::DeletionPolicy));
    assert_eq!(refusal!(keeping_that_unlinks), Some(Cause::DeletionPolicy));
}
