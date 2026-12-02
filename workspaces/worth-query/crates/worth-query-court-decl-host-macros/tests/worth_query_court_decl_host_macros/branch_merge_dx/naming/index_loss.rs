//! S11 and M12b: a Directory Home whose derived naming index is discarded answers
//! every held name, once reopened, as the fold of the lineage its history records.
use std::collections::BTreeSet;

use worth_query_host::facade::branches::{BranchName, NamingChange, RefSpec, SemanticChange};

use super::actions::Change;
use super::reconciliation::{birth, cut, edit, merge, part, Session};
use super::replay::discard_directory_derivatives;
use super::*;

/// Parts born on two branches, merged, one of them split and one amended.
const HELD: [&str; 4] = ["a", "b", "p-0", "p-1"];

/// The names the parts are held by now.
fn held(agent: &Session<'_>) -> BTreeSet<[u8; 32]> {
    let name = |number: &&str| {
        *part(agent, agent.branch(), number).unwrap()[0]
            .name
            .as_bytes()
    };
    HELD.iter().map(name).collect()
}

/// The names live on main by the lineage its history records since `origin`:
/// every name bound or succeeded to by a split, less every name that ended.
fn lineage_fold(agent: &Session<'_>) -> BTreeSet<[u8; 32]> {
    let origin = RefSpec::Branch(BranchName::new("origin").unwrap());
    let head = agent.branches().disclose_head(agent.branch()).unwrap();
    let diff = agent
        .branches()
        .diff(&origin, &RefSpec::History(head))
        .unwrap();
    let (mut live, mut ended) = (BTreeSet::new(), BTreeSet::new());
    for change in diff.changes() {
        let SemanticChange::Naming { name, change } = change else {
            continue;
        };
        match change {
            NamingChange::Bound | NamingChange::Rebound => {
                live.insert(*name.digest());
            }
            NamingChange::SplitInto { successors } => {
                ended.insert(*name.digest());
                live.extend(successors.iter().map(|successor| *successor.digest()));
            }
            NamingChange::Ended | NamingChange::MergedInto { .. } => {
                ended.insert(*name.digest());
            }
            NamingChange::GroupRepartitioned => {}
        }
    }
    live.difference(&ended).copied().collect()
}

#[test]
fn held_names_after_index_loss_are_the_fold_of_the_recorded_lineage() {
    let clock = WorthQueryAdmissionClock::system();
    let path = super::super::home_path("named-index-loss");
    let home = open(Some(&path), &clock);
    let agent = home.session(authenticated(&home, &clock));
    let main = agent.branch();
    cut(&agent, main, "origin");
    let side = cut(&agent, main, "side");
    birth(&agent, main, "a", "birth-a");
    birth(&agent, side, "b", "birth-b");
    birth(&agent, main, "p", "birth-p");
    merge(&agent, main, side);
    edit(&agent, main, "p", Change::Split(0));
    edit(&agent, main, "a", Change::Amend(7));
    let before = held(&agent);
    assert_eq!(before.len(), HELD.len(), "four live names");
    assert_eq!(before, lineage_fold(&agent), "the live index is the fold");

    drop(agent);
    discard_directory_derivatives(&home);
    drop(home);
    let reopened = open(Some(&path), &clock);
    let agent = reopened.session(authenticated(&reopened, &clock));
    let after = held(&agent);
    assert_eq!(
        after, before,
        "the rebuilt index answers every held name as before"
    );
    assert_eq!(
        after,
        lineage_fold(&agent),
        "and as the recorded lineage folds"
    );
    assert_eq!(part(&agent, agent.branch(), "a").unwrap()[0].value, 7);
}
