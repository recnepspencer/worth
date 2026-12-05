use worth_query_decl::facade::application_naming::{
    ApplicationGroupContinuityRule, ApplicationGroupKind, ApplicationGroupNameScheme,
    ApplicationGroupNameSchemeBuilder, WorthQueryNameRole,
};
use worth_query_host::facade::application_naming::{GroupMemberName, WorthQueryGroupPartition};

use super::actions::{Change, EditPartBinding};
use super::reconciliation::{birth, cut, edit, merge, part};
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct Assembly;

impl ApplicationGroupKind for Assembly {
    const NAME: &'static str = "Assembly";
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthQueryNameRole)]
enum Role {
    #[worth_query(name = "anchor")]
    Anchor,
    #[worth_query(name = "member")]
    Member,
}

pub(super) fn scheme() -> ApplicationGroupNameScheme<PartSchema, Assembly> {
    ApplicationGroupNameSchemeBuilder::from_roles::<Role>(
        "parts.assembly.v1",
        ApplicationGroupContinuityRule::Anchor,
    )
    .anchor(Role::Anchor)
    .build()
    .unwrap()
}

pub(super) fn group(
    writer: &mut CandidateWriter<'_, PartSchema, EditPartBinding>,
    anchor: WorthQueryName<Part>,
    member: Option<WorthQueryName<Part>>,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    let roster = [(Role::Anchor, GroupMemberName::from(anchor))]
        .into_iter()
        .chain(member.map(|name| (Role::Member, GroupMemberName::from(name))));
    let declared = WorthQueryGroupPartition::<Assembly>::new().group(roster);
    writer.declare_group_partition(declared)
}

#[test]
fn a_group_only_source_commit_preserves_its_held_group_name_on_the_target() {
    let clock = WorthQueryAdmissionClock::system();
    let path = super::super::home_path("named-group-replay");
    for directory in [None, Some(path.as_path())] {
        let home = open(directory, &clock);
        let agent = home.session(authenticated(&home, &clock));
        let main = agent.branch();
        birth(&agent, main, "carrier", "carrier");
        let source = cut(&agent, main, "grouping");
        edit(&agent, source, "carrier", Change::Group);
        let expected = part(&agent, source, "carrier").unwrap()[0]
            .assembly
            .expect("source grouped");
        assert!(part(&agent, main, "carrier").unwrap()[0].assembly.is_none());

        merge(&agent, main, source);
        assert_eq!(
            part(&agent, main, "carrier").unwrap()[0].assembly,
            Some(expected)
        );
        if let Some(path) = directory {
            super::replay::discard_directory_derivatives(&home);
            drop(home);
            let reopened = open(Some(path), &clock);
            let agent = reopened.session(authenticated(&reopened, &clock));
            assert_eq!(
                part(&agent, agent.branch(), "carrier").unwrap()[0].assembly,
                Some(expected)
            );
        }
    }
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = PartSchema, root = Part, namespace = PARTS, member)]
pub struct PartValue {
    #[worth_query(field = PartRow::COL.part_number)]
    pub part_number: String,
    #[worth_query(field = PartRow::COL.value)]
    pub value: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = PartValue, public = true, root = Part, scope = PartRow::COL.part_number, limits = 1,
)]
pub struct ReadPlainPart {
    #[worth_query(scope)]
    pub part_number: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = PartValue, public = true, root = Part, scope = PartRow::COL.part_number, limits = 1,
)]
pub struct ReadFilteredPart {
    #[worth_query(scope)]
    pub part_number: String,
}

pub(super) fn part_value_filter(
) -> worth_query_decl::facade::application_query::ApplicationQueryWhereFilter<ReadFilteredPartQuery>
{
    let floor = ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(1).unwrap();
    worth_query_decl::facade::application_query::ApplicationQueryWhereFilterOperands::new()
        .field("value", PartRow::COL.value)
        .and_then(|operands| operands.literal("floor", floor))
        .and_then(|operands| operands.parse("value > floor"))
        .unwrap()
}

#[test]
fn a_group_name_only_merge_impacts_the_query_that_projects_the_group() {
    use worth_query_host::facade::branches::{
        MergeImpactQuery, PreviewOutcome, RefSpec, SemanticChange,
    };

    let clock = WorthQueryAdmissionClock::system();
    let home = open(None, &clock);
    let agent = home.session(authenticated(&home, &clock));
    let main = agent.branch();
    birth(&agent, main, "carrier", "carrier");
    let side = cut(&agent, main, "names");
    edit(&agent, side, "carrier", Change::Group);
    let branches = agent.branches();
    let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap() else {
        panic!("the source added a group name");
    };
    assert!(matches!(preview.changes(), [SemanticChange::Naming { .. }]));
    let queries = [MergeImpactQuery::of::<ReadPart>()];
    let into = RefSpec::Head(main);
    let from = RefSpec::Head(side);
    let impact = branches
        .preview_merge_impact(None, &into, &from, &queries)
        .unwrap();
    assert!(!impact.scope_filtered());
    let [read] = impact.impacted() else {
        panic!("expected the group projection to be affected: {impact:?}");
    };
    assert_eq!(read.name(), "read_part");
    assert_eq!(read.changes(), [0]);

    let impact = branches
        .preview_merge_impact(
            None,
            &into,
            &from,
            &[
                MergeImpactQuery::of::<ReadPlainPart>(),
                MergeImpactQuery::of::<ReadFilteredPart>(),
            ],
        )
        .unwrap();
    let [read] = impact.impacted() else {
        panic!("only the extended read can see this group change: {impact:?}");
    };
    assert_eq!(read.name(), "read_filtered_part");
    assert_eq!(read.changes(), [0]);

    let scope = numbered();
    seeded_impact_trace("naming", "Naming", |changed, whole| {
        let from = if changed { &from } else { &into };
        let asked = (!whole).then_some(&scope);
        let impact = branches
            .preview_merge_impact(asked, &into, from, &queries)
            .unwrap();
        assert_eq!(impact.scope_filtered(), !whole);
        !impact.impacted().is_empty()
    });
}

#[path = "../../../../../../../../specs/quint/merge_impact/trace_rows.rs"]
mod trace_rows;
use trace_rows::seeded_impact_trace;
