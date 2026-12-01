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
