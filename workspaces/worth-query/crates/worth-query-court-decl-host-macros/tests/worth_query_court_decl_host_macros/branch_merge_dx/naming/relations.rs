use worth_query_decl::facade::application_naming::ApplicationNameScheme;
use worth_query_host::facade::branches::{
    BranchName, NamingChange, NamingKey, RefSpec, SemanticChange,
};

use super::actions::Change;
use super::reconciliation::{birth, cut, edit, merge};
use super::*;

pub(super) fn scheme() -> ApplicationNameScheme<PartSchema, PartLink> {
    ApplicationNameSchemeBuilder::for_relation("parts.links.v1", PartLink::reference())
        .role_order(&["authored"])
        .require_authored_occurrence()
        .build()
        .unwrap()
}

#[test]
fn a_named_relation_keeps_its_birth_across_a_two_parent_commit_and_reopen() {
    let clock = WorthQueryAdmissionClock::system();
    let path = super::super::home_path("named-relation-replay");
    for directory in [None, Some(path.as_path())] {
        let home = open(directory, &clock);
        let agent = home.session(authenticated(&home, &clock));
        let main = agent.branch();
        birth(&agent, main, "from", "from");
        birth(&agent, main, "to", "to");
        cut(&agent, main, "original");
        let source = cut(&agent, main, "link");
        edit(&agent, source, "from", Change::Link("to".into()));
        let original = RefSpec::Branch(BranchName::new("original").unwrap());
        let bound = |home: &WorthQueryApplicationHome<PartSchema, PartProgram>, branch: &str| {
            let agent = home.session(authenticated(home, &clock));
            let head = if branch == "main" {
                RefSpec::History(agent.branches().disclose_head(agent.branch()).unwrap())
            } else {
                RefSpec::Branch(BranchName::new(branch).unwrap())
            };
            let diff = agent.branches().diff(&original, &head).unwrap();
            let names: Vec<_> = diff
                .changes()
                .iter()
                .filter_map(|change| match change {
                    SemanticChange::Naming {
                        name: key @ NamingKey::Relation(_),
                        change: NamingChange::Bound,
                    } => Some(*key),
                    _ => None,
                })
                .collect();
            assert_eq!(names.len(), 1);
            names[0]
        };
        let expected = bound(&home, "link");
        merge(&agent, main, source);
        assert_eq!(bound(&home, "main"), expected);
        if let Some(path) = directory {
            super::replay::discard_directory_derivatives(&home);
            drop(home);
            assert_eq!(bound(&open(Some(path), &clock), "main"), expected);
        }
    }
}
