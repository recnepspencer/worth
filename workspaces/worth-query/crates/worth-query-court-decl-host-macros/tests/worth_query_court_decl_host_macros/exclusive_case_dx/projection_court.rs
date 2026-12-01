//! One projection reads a dimension's kind through a fragment view and its
//! faces through the derived relations, at one committed snapshot.
use std::collections::BTreeSet;

use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::primary_graph::{
    FragmentDenial, WorthQueryApplicationInvariantProjectionReader,
    WorthQueryInvariantDecisionPlanDenial, WorthQueryInvariantDecisionPlanDenialKind,
    WorthQueryInvariantEntityIdentity,
};
use worth_query_host::facade::runtime::ExecutionAllocationPolicy;
use worth_query_host::facade::WorthQueryApplicationHome;

use super::faces::{FacePairs, FacesOf, Opposite};
use super::kind::SetKind;
use super::program::{local_owner, open_projecting, SketchProgram, ANGLE, FREE, LENGTH};
use super::schema::*;

type SketchHome = WorthQueryApplicationHome<SketchSchema, SketchProgram>;
type Reader<'run> = WorthQueryApplicationInvariantProjectionReader<'run, SketchSchema>;
type DimensionIdentity = WorthQueryInvariantEntityIdentity<SketchSchema, Dimension>;

/// What `read` makes of the home's committed state.
fn projected<T>(home: &SketchHome, read: impl FnOnce(&mut Reader<'_>) -> T) -> T {
    let projection = home.retain_invariant_projection_authority();
    home.runtime()
        .with_host_advancement(|phase| {
            projection
                .project(&phase, read, ExecutionAllocationPolicy::SystemAllocation)
                .expect("the committed state projects")
                .into_parts()
                .0
        })
        .expect("the host advances")
}

fn dimension(reader: &mut Reader<'_>, id: u64) -> DimensionIdentity {
    reader
        .resolve_entity(DimensionRow::COL.id, id)
        .expect("the dimension is committed")
}

/// The kind a dimension holds, and the style of each of its notes.
fn fragment_read(
    reader: &mut Reader<'_>,
    dimension: &DimensionIdentity,
) -> Result<(Kind, Vec<Option<Style>>), FragmentDenial> {
    let mut view = reader.fragment(Records)?;
    let dimension = dimension.for_fragment();
    let kind = view.read(&dimension, KindCases, &mut |_, _| Ok(()))?;
    let styles = view
        .relations_from(&dimension, DimensionNotes)?
        .iter()
        .map(|note| view.read(note, StyleCases, &mut |_, _| Ok(())))
        .collect::<Result<_, _>>()?;
    Ok((kind, styles))
}

/// Asserts that a dimension's faces are its own two, in one component whose
/// lineage names it as current.
fn assert_faces(reader: &mut Reader<'_>, dimension: &DimensionIdentity) {
    let carrier = reader.entity_member(dimension).expect("a graph member");
    let faces = reader
        .derived_member_relations_from(FacesOf::reference(), &carrier)
        .expect("a dimension has faces");
    let own = carrier.carrier_id();
    let expected = BTreeSet::from([(own, Some("Near")), (own, Some("Far"))]);
    let related: BTreeSet<_> = faces
        .iter()
        .map(|face| (face.to().carrier_id(), face.to().case()))
        .collect();
    assert_eq!(related, expected);
    let pair = reader
        .graph_component_of(FacePairs::reference(), Opposite::reference(), faces[0].to())
        .expect("opposite faces form a component");
    let members: BTreeSet<_> = pair
        .members()
        .iter()
        .map(|face| (face.carrier_id(), face.case()))
        .collect();
    assert_eq!(members, expected);
    let lineage = reader
        .component_lineage(FacePairs::reference(), pair.identity())
        .expect("the component has a lineage");
    assert_eq!(lineage.latest_identity().as_ref(), Some(pair.identity()));
}

#[test]
fn one_projection_reads_fragment_cases_and_derived_components() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_projecting(&clock);
    let length = Kind::Length {
        value: 12,
        label: "in".to_owned(),
    };
    let commits = [
        (LENGTH, Kind::Free, None),
        (ANGLE, length, Some(Style::Bold { weight: 7 })),
        (FREE, Kind::Angle { degrees: 30 }, Some(Style::Plain)),
        (FREE, Kind::Free, Some(Style::Plain)),
    ];
    for (id, kind, style) in commits {
        home.local_session(local_owner(), &clock)
            .expect("the owner opens a local session")
            .run(SetKind {
                dimension: id,
                kind: kind.clone(),
            })
            .expect("the kind commits");
        projected(&home, |reader| {
            let dimension = dimension(reader, id);
            let held = (kind, vec![style]);
            assert_eq!(fragment_read(reader, &dimension).unwrap(), held);
            assert_faces(reader, &dimension);
            // Neither kind of read ends the other.
            assert_eq!(fragment_read(reader, &dimension).unwrap(), held);
        });
    }
}

#[test]
fn a_projection_fragment_resolves_the_entity_its_column_names() {
    let home = open_projecting(&WorthQueryAdmissionClock::system());
    projected(&home, |reader| {
        let column = DimensionRow::COL.id.checked().expect("a resolvable column");
        let mut view = reader.fragment(Records).expect("an installed fragment");
        let resolved = view.resolve(column, ANGLE).expect("the angle resolves");
        let kind = view.read(&resolved, KindCases, &mut |_, _| Ok(()));
        assert_eq!(kind.unwrap(), Kind::Angle { degrees: 90 });
    });
}

#[test]
fn a_projection_fragment_refuses_an_entity_another_home_resolved() {
    let elsewhere = open_projecting(&WorthQueryAdmissionClock::system());
    let foreign = projected(&elsewhere, |reader| dimension(reader, LENGTH));
    let home = open_projecting(&WorthQueryAdmissionClock::system());
    projected(&home, |reader| {
        let refusal = fragment_read(reader, &foreign).expect_err("a foreign identity");
        let FragmentDenial::Read(cause) = &refusal else {
            panic!("a refused read: {refusal}");
        };
        let cause = std::error::Error::source(cause)
            .and_then(|cause| cause.downcast_ref::<WorthQueryInvariantDecisionPlanDenial>())
            .expect("a decision plan refusal");
        assert_eq!(
            cause.kind(),
            WorthQueryInvariantDecisionPlanDenialKind::ForeignIdentity
        );
        // The refusal leaves the reader's own identities readable.
        let own = dimension(reader, LENGTH);
        assert!(fragment_read(reader, &own).is_ok());
        assert_faces(reader, &own);
    });
}
