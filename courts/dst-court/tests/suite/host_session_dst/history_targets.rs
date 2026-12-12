//! A feature can inherit extra commits from Bob on main. History commands
//! still act on the same shared operation in both twins.

use super::hidden::Hidden;
use super::program::Docs;
use super::{run, simulate, Answer, Op, Plan, Tally, Trace, World};

#[test]
fn merge_after_revert_preserves_twin_observations() {
    simulate(
        17_919_193_836_245_972_323,
        80,
        &mut Trace::default(),
        &mut Tally::default(),
    );
}

fn edit_hidden(twins: &mut [World], plan: &Plan, hidden: Hidden) {
    let costs = |twins: &[World]| {
        [0, 1].map(|twin| {
            twins[twin]
                .editor
                .pin()
                .expect("main")
                .row(plan.doc(0, twin))
                .expect("doc")
                .cost
                .present()
                .expect("editor sees cost")
        })
    };
    let mut unilateral = None;
    hidden
        .apply(twins, plan, |twins| unilateral = Some(costs(twins)))
        .expect("Bob writes");
    if matches!(hidden, Hidden::Cost { .. }) {
        let [control, edited] = costs(twins);
        assert_eq!(unilateral, Some([193, edited]));
        assert_ne!(edited, 193);
        assert_ne!(control, 193);
        assert_ne!(control, edited);
    }
}

fn fork_after(hidden: Hidden) -> (Vec<World>, Plan) {
    let mut twins = vec![World::create(), World::create()];
    let mut plan = Plan::default();
    let insert = Op::Insert {
        folder: 0,
        size: 725,
        cost: 193,
    };
    let answers = run(&mut twins, &plan, &insert);
    assert!(matches!(
        answers.as_slice(),
        [Answer::Doc(_), Answer::Doc(_)]
    ));
    plan.absorb(&insert, &answers, 1_000_000);
    let before = twins[1].editor.pin().expect("main").commit();
    edit_hidden(&mut twins, &plan, hidden);
    assert_ne!(twins[1].editor.pin().expect("main").commit(), before);
    let answers = run(&mut twins, &plan, &Op::Fork);
    assert!(matches!(answers[0], Answer::Forked { .. }));
    assert!(answers[0].alike(&answers[1]));
    plan.absorb(&Op::Fork, &answers, 1_000_000);
    assert_docs(&twins, 1, 1);
    (twins, plan)
}

fn assert_docs(twins: &[World], main: usize, feature: usize) {
    for world in twins {
        let alice = world.alice.pin().expect("main");
        let branch = world
            .feature
            .as_ref()
            .expect("forked")
            .pin()
            .expect("feature");
        assert_eq!(alice.query(Docs).expect("Alice's docs").rows().len(), main);
        assert_eq!(
            branch.query(Docs).expect("feature docs").rows().len(),
            feature
        );
    }
}

#[test]
fn revert_inherited_insert_then_merge_removes_the_doc_in_both_twins() {
    let (mut twins, plan) = fork_after(Hidden::Book { amount: 28 });
    assert_eq!(
        run(&mut twins, &plan, &Op::Revert),
        [Answer::Done, Answer::Done]
    );
    assert_docs(&twins, 1, 0);
    assert_eq!(
        run(&mut twins, &plan, &Op::Merge),
        [Answer::Done, Answer::Done]
    );
    assert_docs(&twins, 0, 0);
}

#[test]
fn undo_after_reopen_crosses_both_private_commits_to_undo_the_insert() {
    let (mut twins, plan) = fork_after(Hidden::Unbook { amount: 28 });
    assert_eq!(
        run(&mut twins, &plan, &Op::Crash),
        [Answer::Done, Answer::Done]
    );
    assert_eq!(
        run(&mut twins, &plan, &Op::Undo),
        [Answer::Done, Answer::Done]
    );
    assert_docs(&twins, 1, 0);
}

#[test]
fn inherited_cost_edit_conflicts_with_reverting_the_insert_in_both_twins() {
    let (mut twins, mut plan) = fork_after(Hidden::Cost { doc: 0, cost: 46 });
    assert_eq!(
        run(&mut twins, &plan, &Op::Revert),
        [
            Answer::Refused("REL_MERGE_CONFLICTS"),
            Answer::Refused("REL_MERGE_CONFLICTS")
        ]
    );
    assert_docs(&twins, 1, 1);
    let write = Op::ForkWrite {
        folder: 0,
        size: 123,
    };
    let answers = run(&mut twins, &plan, &write);
    assert!(matches!(
        answers.as_slice(),
        [Answer::Doc(_), Answer::Doc(_)]
    ));
    plan.absorb(&write, &answers, 1_000_000);
    assert_eq!(
        run(&mut twins, &plan, &Op::Merge),
        [Answer::Done, Answer::Done]
    );
    assert_docs(&twins, 2, 2);
}

#[test]
fn cost_edit_after_fork_conflicts_with_merging_the_reverted_insert() {
    let (mut twins, plan) = fork_after(Hidden::Book { amount: 28 });
    assert_eq!(
        run(&mut twins, &plan, &Op::Revert),
        [Answer::Done, Answer::Done]
    );
    edit_hidden(&mut twins, &plan, Hidden::Cost { doc: 0, cost: 46 });
    assert_eq!(
        run(&mut twins, &plan, &Op::Merge),
        [
            Answer::Refused("REL_MERGE_CONFLICTS"),
            Answer::Refused("REL_MERGE_CONFLICTS")
        ]
    );
    assert_docs(&twins, 1, 0);
}

#[test]
fn undo_crosses_the_private_cost_edit_and_leaves_main_ahead() {
    let (mut twins, plan) = fork_after(Hidden::Cost { doc: 0, cost: 193 });
    assert_eq!(
        run(&mut twins, &plan, &Op::Undo),
        [Answer::Done, Answer::Done]
    );
    assert_docs(&twins, 1, 0);
    let idle = Answer::Note("up to date".into());
    assert_eq!(run(&mut twins, &plan, &Op::Merge), [idle.clone(), idle]);
    assert_docs(&twins, 1, 0);
}

#[test]
fn reverts_after_sensitive_edits_preserve_twin_observations() {
    for (seed, steps) in [(1_059_587, 80), (625_274, 3)] {
        simulate(seed, steps, &mut Trace::default(), &mut Tally::default());
    }
}
