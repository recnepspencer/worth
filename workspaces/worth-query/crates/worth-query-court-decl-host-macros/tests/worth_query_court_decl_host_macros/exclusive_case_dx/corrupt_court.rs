//! Native exclusion keeps stored rows from holding no case or two. A result
//! that still carries either refuses instead of projecting some case.
use std::num::NonZeroUsize;

use worth_execution::{CancellationToken, ExecutionRequest, SerialRequest};
use worth_foundational::{
    facade::AspectValue, DeterminismContract, ExecutionPosture, ExecutionRequestPolicy,
};
use worth_query_decl::facade::application_query::{
    ApplicationQueryMarkerIdentity, ApplicationQueryOneOfRef,
};
use worth_query_decl::facade::application_schema::fragment::{
    Aspect, CaseRows, DeclaredOneOf, Entity, Fragment, OneOfCaseVisitor, Record, Shape,
    WorthQueryOneOfValue,
};
use worth_query_decl::facade::portable_identity::WorthQueryPortableType;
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
use worth_query_host::facade::primary_graph::{
    FragmentDenial, WorthQueryApplicationProjectionDenialKind, WorthQueryApplicationProjectionRow,
};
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

/// The result fields the query projects for one active case.
fn projected<Query, Slot, G, Presence>(
    selector: ApplicationQueryOneOfRef<Query, Slot, SketchSchema, G, Presence>,
    value: &G::Row,
) -> Vec<Field>
where
    G: DeclaredOneOf<Fragment = Records>,
    G::Cases: CaseRows<<Records as Fragment>::Bindings, G::Row>,
    G::Row: WorthQueryOneOfValue<Records, G::Entity>,
    Query: ApplicationQueryMarkerIdentity<SketchSchema>,
    Slot: WorthQueryPortableType,
{
    let (case, mut values) = value.visit_case(StoredCase);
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

fn project<Query, T>(
    fields: Vec<Field>,
    read: impl FnOnce(WorthQueryApplicationProjectionRow<'_, SketchSchema, Query>) -> T,
) -> T {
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
            read(WorthQueryApplicationProjectionRow::new(
                tree.only().expect("one row"),
                &governance,
                decode,
            ))
        })
        .expect("the decode session runs")
}

#[test]
fn a_required_one_of_refuses_a_row_without_exactly_one_case() {
    let selector = DimensionView::kind::<ReadDimensionQuery>();
    let read = |fields| project(fields, |row| row.one_of(selector));
    let length = Kind::Length {
        value: 40,
        label: "mm".to_owned(),
    };
    for kind in [Kind::Free, length.clone()] {
        assert_eq!(read(projected(selector, &kind)).unwrap(), kind);
    }

    let mut interleaved = projected(selector, &Kind::Free);
    interleaved.extend(projected(selector, &length));
    let angle = projected(selector, &Kind::Angle { degrees: 30 });
    // Separate Length's two columns with another active sibling.
    interleaved.splice(2..2, angle);
    assert_corrupt(read(Vec::new()), Dimension::NAME, "KindCases", &[]);
    assert_corrupt(
        read(interleaved),
        Dimension::NAME,
        "KindCases",
        &["Angle", "Free", "Length"],
    );
}

#[test]
fn an_optional_one_of_refuses_multiple_active_cases() {
    let selector = NoteView::style::<ReadNoteQuery>();
    let read = |fields| project(fields, |row| row.optional_one_of(selector));
    assert_eq!(read(Vec::new()).unwrap(), None);

    let mut both = projected(selector, &Style::Plain);
    both.extend(projected(selector, &Style::Bold { weight: 2 }));
    assert_corrupt(read(both), Note::NAME, "StyleCases", &["Bold", "Plain"]);
}

#[test]
fn a_case_subset_one_of_still_refuses_multiple_active_selected_cases() {
    let selector = NumericDimensionView::kind::<ReadNumericDimensionQuery>();
    let read = |fields| project(fields, |row| row.optional_one_of(selector));
    assert_eq!(read(Vec::new()).unwrap(), None);

    let length = Kind::Length {
        value: 40,
        label: "mm".to_owned(),
    };
    let mut both = projected(selector, &length);
    both.extend(projected(selector, &Kind::Angle { degrees: 30 }));
    assert_corrupt(
        read(both),
        Dimension::NAME,
        "KindCases",
        &["Angle", "Length"],
    );
}

fn assert_corrupt<T: std::fmt::Debug>(
    result: Result<T, FragmentDenial>,
    expected_entity: &str,
    expected_group: &str,
    expected_cases: &[&str],
) {
    let denial = result.expect_err("a corrupt one-of");
    let FragmentDenial::CorruptOneOf {
        entity,
        group,
        present,
    } = &denial
    else {
        panic!("a corrupt one-of: {denial:?}");
    };
    assert_eq!((*entity, *group), (expected_entity, expected_group));
    let mut cases: Vec<_> = present.iter().map(String::as_str).collect();
    cases.sort_unstable();
    assert_eq!(cases, expected_cases);
    let denial = denial.into_projection();
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationProjectionDenialKind::CorruptOneOf
    );
    assert_eq!(denial.subject(), expected_group);
}
