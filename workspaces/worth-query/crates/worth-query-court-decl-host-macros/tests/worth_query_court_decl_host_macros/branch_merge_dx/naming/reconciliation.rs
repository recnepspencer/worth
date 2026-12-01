use std::sync::atomic::{AtomicU64, Ordering};

use worth_query_host::facade::branches::{
    BranchName, BranchRequestKey, CherryPickOptions, CherryPickParent, ConflictKind,
    ConflictSubject, MergeOutcome, NamingResolutionPosture, PatchOutcome, PreviewOutcome,
    ProductRevision, ProposeOutcome, RefSpec,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;
use worth_query_host::facade::WorthQueryHostSession;

use super::actions::{Change, EditPart};
use super::*;

type Home = WorthQueryApplicationHome<PartSchema, PartProgram>;
pub(super) type Session<'a> = WorthQueryHostSession<'a, PartSchema, PartProgram>;

pub(super) fn at(agent: &Session<'_>, branch: Branch) -> ProductRevision {
    agent.branches().observe(branch).unwrap().revision()
}

pub(super) fn cut(agent: &Session<'_>, branch: Branch, name: &str) -> Branch {
    agent
        .branches()
        .create_branch(branch, &BranchName::new(name).unwrap(), at(agent, branch))
        .unwrap()
        .branch()
}

pub(super) fn edit(agent: &Session<'_>, branch: Branch, number: &str, change: Change) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let request = EditPart {
        number: number.to_owned(),
        change,
    };
    agent
        .clone()
        .on_branch(branch)
        .run_with_key(request, &NEXT.fetch_add(1, Ordering::Relaxed))
        .unwrap_or_else(|denial| panic!("editing {number}: {denial:#?}"));
}

pub(super) fn birth(agent: &Session<'_>, branch: Branch, number: &str, occurrence: &str) {
    edit(
        agent,
        branch,
        number,
        Change::Birth {
            occurrence: occurrence.to_owned(),
        },
    );
}

pub(super) fn part(
    agent: &Session<'_>,
    branch: Branch,
    number: &str,
) -> Result<Vec<PartView>, worth_query_host::facade::SessionNamingReadDenial> {
    agent.clone().on_branch(branch).naming().read(ReadPart {
        part_number: number.to_owned(),
    })
}

pub(super) fn merge(agent: &Session<'_>, target: Branch, source: Branch) {
    let preview = agent.branches().preview_merge(target, source).unwrap();
    let PreviewOutcome::Preview(preview) = preview else {
        panic!("a merge preview of divergent heads")
    };
    assert!(preview.conflicts().is_empty(), "{:?}", preview.conflicts());
    assert!(matches!(
        agent
            .branches()
            .merge(target, source, preview.review().unwrap())
            .unwrap(),
        MergeOutcome::Merged { .. }
    ));
}

pub(super) fn on_both(label: &str, court: impl Fn(&Home, &WorthQueryAdmissionClock)) {
    let clock = WorthQueryAdmissionClock::system();
    court(&open(None, &clock), &clock);
    let path = super::super::home_path(label);
    court(&open(Some(&path), &clock), &clock);
}

#[test]
fn disjoint_named_births_keep_their_names_after_merge_and_directory_reopen() {
    let clock = WorthQueryAdmissionClock::system();
    let path = super::super::home_path("named-reopen");
    let home = open(Some(&path), &clock);
    let agent = home.session(authenticated(&home, &clock));
    let main = agent.branch();
    let side = cut(&agent, main, "side");
    birth(&agent, main, "a", "birth-a");
    birth(&agent, side, "b", "birth-b");
    let a = part(&agent, main, "a").unwrap()[0].name;
    let b = part(&agent, side, "b").unwrap()[0].name;
    merge(&agent, main, side);
    assert_eq!(part(&agent, main, "a").unwrap()[0].name, a);
    assert_eq!(part(&agent, main, "b").unwrap()[0].name, b);

    // The reopened installation starts without the live runtime's derived index.
    drop(home);
    let reopened = open(Some(&path), &clock);
    let agent = reopened.session(authenticated(&reopened, &clock));
    assert_eq!(part(&agent, agent.branch(), "a").unwrap()[0].name, a);
    assert_eq!(part(&agent, agent.branch(), "b").unwrap()[0].name, b);
}

#[test]
fn picked_birth_is_carried_once_and_compensation_retires_it() {
    on_both("named-pick-revert", |home, clock| {
        let agent = home.session(authenticated(home, clock));
        let main = agent.branch();
        let side = cut(&agent, main, "side");
        cut(&agent, side, "keep-pick-parent");
        birth(&agent, side, "picked", "pick-origin");
        let expected = part(&agent, side, "picked").unwrap()[0].name;
        let source = agent.clone().on_branch(side);
        let edge = RefSpec::History(source.branches().disclose_head(side).unwrap());
        cut(&agent, side, "keep-picked-edge");
        let picked = source
            .branches()
            .cherry_pick(
                main,
                at(&agent, main),
                &edge,
                CherryPickParent::Single,
                CherryPickOptions::default(),
            )
            .unwrap();
        assert!(matches!(picked, PatchOutcome::Applied { .. }));
        assert_eq!(part(&agent, main, "picked").unwrap()[0].name, expected);
        edit(&agent, side, "picked", Change::Amend(2));
        merge(&agent, main, side);
        let row = &part(&agent, main, "picked").unwrap()[0];
        assert_eq!(row.name, expected);
        assert_eq!(row.value, 2);
        // Compensating the original birth would delete a later amendment.
        // Compensate the amendment before retiring the picked birth.
        let amended = RefSpec::History(source.branches().disclose_head(side).unwrap());
        assert!(matches!(
            source
                .branches()
                .revert_commit(main, at(&agent, main), &amended, CherryPickParent::Single)
                .unwrap(),
            PatchOutcome::Applied { .. }
        ));
        let reverted = source
            .branches()
            .revert_commit(main, at(&agent, main), &edge, CherryPickParent::Single)
            .unwrap();
        assert!(matches!(reverted, PatchOutcome::Applied { .. }));
        assert!(part(&agent, main, "picked").is_err());
    });
}

#[test]
fn split_takes_precedence_over_amend_and_a_review_can_keep_the_split() {
    on_both("named-split-amend", |home, clock| {
        let agent = home.session(authenticated(home, clock));
        let main = agent.branch();
        birth(&agent, main, "parent", "shared-parent");
        let held = part(&agent, main, "parent").unwrap()[0].name;
        let side = cut(&agent, main, "side");
        edit(&agent, main, "parent", Change::Amend(3));
        edit(&agent, side, "parent", Change::Split(0));
        let proposal = agent
            .branches()
            .propose_merge(
                main,
                at(&agent, main),
                side,
                BranchRequestKey::new("split").unwrap(),
            )
            .unwrap();
        let ProposeOutcome::Conflicted(mut draft) = proposal else {
            panic!("a naming conflict should open a session")
        };
        let conflict = draft.next_unresolved(&agent).unwrap().unwrap();
        assert_eq!(conflict.conflict().kind(), ConflictKind::NamingConflict);
        assert!(
            matches!(conflict.conflict().subject(), ConflictSubject::Naming { name } if name.digest() == held.as_bytes())
        );
        assert!(conflict.clone().take_source().is_err());
        let choice = conflict
            .naming(NamingResolutionPosture::KeepSourceLineage)
            .unwrap();
        draft.resolve_naming(&agent, choice).unwrap();
        assert!(draft.next_unresolved(&agent).unwrap().is_none());
        let sealed = draft.seal(&agent).map_err(|(_, refusal)| refusal).unwrap();
        let draft = sealed
            .submit_proposal(&agent)
            .map_err(|(_, refusal)| refusal)
            .unwrap();
        let packet = agent.branches().review_packet(draft.id()).unwrap();
        agent
            .branches()
            .approve_merge(
                main,
                &draft,
                packet.digest(),
                at(&agent, main),
                BranchRequestKey::new("settle-split").unwrap(),
            )
            .unwrap();
        for number in ["parent-0", "parent-1"] {
            let picked = part(&agent, main, number).unwrap()[0].name;
            assert_eq!(picked, part(&agent, side, number).unwrap()[0].name);
        }
        assert!(part(&agent, main, "parent").is_err());
    });
}

#[test]
fn independent_births_of_the_same_name_require_a_lineage_choice() {
    on_both("named-competing-births", |home, clock| {
        let agent = home.session(authenticated(home, clock));
        let main = agent.branch();
        let side = cut(&agent, main, "side");
        birth(&agent, main, "first", "same-occurrence");
        birth(&agent, side, "second", "same-occurrence");
        let expected = part(&agent, side, "second").unwrap()[0].name;
        assert_eq!(part(&agent, main, "first").unwrap()[0].name, expected);
        let outcome = agent
            .branches()
            .propose_merge(
                main,
                at(&agent, main),
                side,
                BranchRequestKey::new("competing").unwrap(),
            )
            .unwrap();
        let ProposeOutcome::Conflicted(mut session) = outcome else {
            panic!("competing births must conflict")
        };
        let conflict = session.next_unresolved(&agent).unwrap().unwrap();
        assert_eq!(conflict.conflict().kind(), ConflictKind::NamingConflict);
        let choice = conflict
            .naming(NamingResolutionPosture::KeepSourceLineage)
            .unwrap();
        session.resolve_naming(&agent, choice).unwrap();
        let sealed = session
            .seal(&agent)
            .map_err(|(_, refusal)| refusal)
            .unwrap();
        let proposal = sealed
            .submit_proposal(&agent)
            .map_err(|(_, refusal)| refusal)
            .unwrap();
        let packet = agent.branches().review_packet(proposal.id()).unwrap();
        agent
            .branches()
            .approve_merge(
                main,
                &proposal,
                packet.digest(),
                at(&agent, main),
                BranchRequestKey::new("settle-birth").unwrap(),
            )
            .unwrap();
        assert_eq!(part(&agent, main, "second").unwrap()[0].name, expected);
        assert!(part(&agent, main, "first").is_err());
    });
}

#[test]
fn scoped_preview_and_diff_disclose_no_hidden_named_amendment() {
    on_both("named-scope", |home, clock| {
        let agent = home.session(authenticated(home, clock));
        let main = agent.branch();
        birth(&agent, main, "number", "number");
        let target = cut(&agent, main, "target");
        let source = cut(&agent, main, "source");
        edit(&agent, source, "number", Change::Amend(5));
        assert_eq!(part(&agent, target, "number").unwrap()[0].value, 1);
        assert_eq!(part(&agent, source, "number").unwrap()[0].value, 5);
        let named = |branch| RefSpec::Branch(BranchName::new(branch).unwrap());
        let target = named("target");
        for source in [&target, &named("source")] {
            let preview = agent
                .branches()
                .preview_merge_within(&numbered(), &target, source)
                .unwrap();
            assert!(matches!(preview, PreviewOutcome::AlreadyCurrent));
            let diff = agent
                .branches()
                .diff_within(&numbered(), &target, source)
                .unwrap();
            assert!(diff.changes().is_empty());
            assert!(diff.page(None, 1).next().is_none());
            assert_eq!(diff.commits_walked(), None);
        }
    });
}

#[test]
fn retirement_and_rebinding_of_the_same_name_conflict_in_both_directions() {
    on_both("named-retire-rebind", |home, clock| {
        let agent = home.session(authenticated(home, clock));
        let main = agent.branch();
        birth(&agent, main, "original", "occurrence");
        let name = part(&agent, main, "original").unwrap()[0].name;
        let side = cut(&agent, main, "rebinding");
        for branch in [main, side] {
            edit(&agent, branch, "original", Change::Delete);
        }
        birth(&agent, side, "replacement", "occurrence");
        assert_eq!(part(&agent, side, "replacement").unwrap()[0].name, name);
        for (target, source) in [(main, side), (side, main)] {
            let PreviewOutcome::Preview(preview) =
                agent.branches().preview_merge(target, source).unwrap()
            else {
                panic!("divergent branches require a preview");
            };
            let [conflict] = preview.conflicts() else {
                panic!(
                    "one conflict for the contested name: {:?}",
                    preview.conflicts()
                );
            };
            assert_eq!(conflict.kind(), ConflictKind::NamingConflict);
            assert!(matches!(
                conflict.subject(),
                ConflictSubject::Naming { name: contested } if contested.digest() == name.as_bytes()
            ));
        }
        assert!(part(&agent, main, "replacement").is_err());
    });
}
