//! A schema refuses ownership that names no one owner, no child key or a
//! cascade that returns to its start.
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    worth_query_native_scalar_bindings, WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use ApplicationRelationOwnershipDenial as Cause;

worth_query_native_scalar_bindings!(pub Codecs);

/// Two kinds, each with one equality key and one plain field.
macro_rules! owned_pair {
    ($module:ident, $left_key:expr, $left_to:ident, right($($right_relation:ident)?), $($right:item)*) => {
        mod $module {
            use super::*;

            #[derive(WorthQuerySchema)]
            #[worth_query(schema, owner = "worth.owned-pair", bindings = Codecs, members(Left, Right))]
            pub struct Pair;

            #[derive(WorthQuerySchema)]
            #[worth_query(entity, aspects(LeftFacts), relations(LeftOf))]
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

            $($right)*
        }
    };
}

owned_pair!(coherent, LeftRow::COL.left_key, Right, right(),);
owned_pair!(foreign_key, RightRow::COL.right_key, Right, right(),);
owned_pair!(unindexed_key, LeftRow::COL.left_note, Right, right(),);
owned_pair!(self_cycle, LeftRow::COL.left_key, Left, right(),);
owned_pair!(
    cycle,
    LeftRow::COL.left_key,
    Right,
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
}
