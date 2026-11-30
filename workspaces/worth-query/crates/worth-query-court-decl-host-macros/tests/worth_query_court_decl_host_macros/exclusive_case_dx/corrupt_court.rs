//! Native exclusion keeps stored rows from holding no case or two. A result
//! that still carries either refuses instead of projecting some case.
use std::num::NonZeroUsize;

use worth_execution::{CancellationToken, ExecutionRequest, SerialRequest};
use worth_foundational::{
    facade::AspectValue, DeterminismContract, ExecutionPosture, ExecutionRequestPolicy,
};
use worth_query_decl::facade::application_schema::fragment::{
    Aspect, Entity, Fragment, OneOfCaseVisitor, Record, Shape, WorthQueryOneOfValue,
};
use worth_query_execution::court_doors_for_test::domain_computation::{
    authorization::application_disclosure::decision::WorthQueryApplicationQueryGovernance,
    primary_graph::{
        application_query::projection::projected_tree::{
            disclosure_boundary::WorthQueryApplicationWorkingProjectionTree,
            WorthQueryApplicationProjectedField as Field, WorthQueryApplicationProjectionNode,
        },
        value_decode::state::ValueDecodeState,
    },
};
use worth_query_host::facade::primary_graph::{FragmentDenial, WorthQueryApplicationProjectionRow};
use worth_relational::facade::identity::{EntityId, PartitionId};

use super::schema::*;

struct StoredCase;

impl<F: Fragment> OneOfCaseVisitor<F> for StoredCase {
    type Output = (
        &'static str,
        std::collections::BTreeMap<String, AspectValue>,
    );
    fn case<A: Aspect>(self, row: &A::Row) -> Self::Output
    where
        F::Bindings: Record<A::Row>,
    {
        let values = <F::Bindings as Record<A::Row>>::record().encode(row, "");
        (A::NAME, values.expect("the case encodes"))
    }
}

/// The result fields the query projects for a row holding `kind`.
fn projected(kind: &Kind) -> Vec<Field> {
    let selector = DimensionView::kind::<ReadDimensionQuery>();
    let (case, mut values) =
        WorthQueryOneOfValue::<Records, Dimension>::visit_case(kind, StoredCase);
    let columns = selector.columns(None).expect("the group's columns");
    columns
        .iter()
        .filter(|column| column.case() == case)
        .map(|column| {
            let slot = format!("{}{case}.{}", selector.slot_prefix(), column.field());
            Field::new_for_test(
                selector.output_name().into(),
                slot.into(),
                selector.column_key(column).into(),
                None,
                // Only a case with no column of its own stores its presence.
                values
                    .remove(column.field())
                    .unwrap_or(AspectValue::Bool(true)),
            )
        })
        .collect()
}

fn project(fields: Vec<Field>) -> Result<Kind, FragmentDenial> {
    let entity = EntityId::new(PartitionId::main(), 1, 1);
    let node =
        WorthQueryApplicationProjectionNode::new_for_test(entity, None, true, fields, vec![]);
    let governance = WorthQueryApplicationQueryGovernance::Public;
    let tree = WorthQueryApplicationWorkingProjectionTree::new(vec![node])
        .into_disclosed_for_test(&governance);
    let policy = ExecutionRequestPolicy::for_workers(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        NonZeroUsize::MIN,
    );
    let backing = SerialRequest::from_policy(&policy, CancellationToken::new(), None);
    ValueDecodeState::new(Default::default())
        .run_for_test(&ExecutionRequest::serial(&backing), |decode| {
            WorthQueryApplicationProjectionRow::<SketchSchema, ReadDimensionQuery>::new(
                tree.only().expect("one row"),
                &governance,
                decode,
            )
            .one_of(DimensionView::kind())
        })
        .expect("the decode session runs")
}

#[test]
fn a_required_one_of_refuses_a_row_without_exactly_one_case() {
    let length = Kind::Length {
        value: 40,
        label: "mm".to_owned(),
    };
    for kind in [Kind::Free, length.clone()] {
        assert_eq!(project(projected(&kind)).unwrap(), kind);
    }

    let mut both = projected(&length);
    both.extend(projected(&Kind::Free));
    for (fields, count) in [(Vec::new(), 0), (both, 2)] {
        let denial = project(fields).expect_err("not exactly one case");
        let FragmentDenial::CorruptOneOf {
            entity, present, ..
        } = &denial
        else {
            panic!("a corrupt one-of: {denial:?}");
        };
        assert_eq!(
            (*entity, present.len()),
            (Dimension::NAME, count),
            "{denial:?}"
        );
    }
}
