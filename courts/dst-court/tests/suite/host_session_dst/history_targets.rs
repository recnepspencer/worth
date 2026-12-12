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
    hidden.apply(&twins[1], &plan).expect("Bob writes");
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
