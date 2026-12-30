//! A merge works out only the links whose inputs it changes. The rows main
//! wrote since the fork take the merge's stamp, but hold what they held.
use super::super::fixture::unbounded_work;
use super::*;
use std::sync::Mutex;
use worth_home::ForkNote;
use worth_relational::{DurabilityPolicy, Resolutions, Stop};

type Ran = Arc<Mutex<Vec<EntityId>>>;

fn counted(disk: &RamDisk, ran: &Ran) -> Home {
    let ran = ran.clone();
    chain_home_on(disk, move |link| ran.lock().unwrap().push(link))
}

fn take(ran: &Ran) -> Vec<EntityId> {
    std::mem::take(&mut *ran.lock().unwrap())
}

#[test]
fn a_merge_runs_each_link_below_a_change_once_and_no_other() {
    let (disk, ran) = (RamDisk::new(), Ran::default());
    let home = counted(&disk, &ran);
    let edited = chain(&home, 4);
    let made = ran.lock().unwrap().len();
    let work = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(work, |tx| tx.put(edited[1], VALUE, int(5)))
        .unwrap();
    assert_eq!(take(&ran)[made..], edited[1..]);
    // Main edits the end of the chain, and writes a chain of its own.
    home.act(MAIN, |tx| tx.put(edited[3], VALUE, int(7)))
        .unwrap();
    let untouched = chain(&home, 3);
    take(&ran);

    let none = Resolutions::new();
    let preview = home
        .preview_merge(MAIN, work, &none, &unbounded_work())
        .unwrap();
    assert!(preview.conflicts.is_empty());
    assert_eq!(take(&ran), edited[1..]);
    assert!(home
        .preview_merge(MAIN, work, &none, &unbounded_work())
        .unwrap()
        .conflicts
        .is_empty());
    home.merge_branch(MAIN, work, &Default::default(), None)
        .unwrap();
    assert_eq!(take(&ran), [], "worked out for the preview");
    let expected = [1, 6, 7, 14, 1, 2, 3];
    let totals = |home: &Home| {
        let links = edited.iter().chain(&untouched);
        links.map(|&link| total(home, link)).collect::<Vec<_>>()
    };
    assert_eq!(totals(&home), expected);

    drop(home);
    let home = counted(&disk, &ran);
    assert_eq!((totals(&home), take(&ran)), (expected.to_vec(), vec![]));
    home.act(MAIN, |tx| tx.put(untouched[2], VALUE, int(4)))
        .unwrap();
    assert_eq!(take(&ran), untouched[2..]);
}

#[test]
fn adoption_reuses_the_final_drag_and_reopens_without_running_producers() {
    let (disk, ran) = (RamDisk::new(), Ran::default());
    let home = counted(&disk, &ran);
    let links = chain(&home, 3);
    // Three fresh attempts discover the two dependencies. Each blocked
    // reader resumes only when its own supplier is ready.
    assert_eq!(take(&ran).len(), 5);
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    for value in [3, 6, 9] {
        home.act(gesture, |tx| tx.put(links[0], VALUE, int(value)))
            .unwrap();
        assert_eq!(take(&ran), links);
    }
    home.adopt_gesture(gesture, worth_home::ReplayActor::System, None)
        .unwrap();
    assert_eq!(take(&ran), []);
    assert_eq!(total(&home, links[2]), 11);
    drop(home);
    let home = counted(&disk, &ran);
    assert_eq!(total(&home, links[2]), 11);
    assert_eq!(take(&ran), []);
}

#[test]
fn adoption_on_a_moved_parent_settles_the_merged_chain() {
    let ran = Ran::default();
    let home = counted(&RamDisk::new(), &ran);
    let links = chain(&home, 3);
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    home.act(gesture, |tx| tx.put(links[0], VALUE, int(6)))
        .unwrap();
    home.act(MAIN, |tx| tx.put(links[2], VALUE, int(4)))
        .unwrap();
    take(&ran);
    home.adopt_gesture(gesture, worth_home::ReplayActor::System, None)
        .unwrap();
    assert_eq!(take(&ran), links);
    assert_eq!(total(&home, links[2]), 11);
}

#[test]
fn a_stopped_drag_cannot_replace_the_last_settled_gesture_head() {
    use std::num::NonZeroU64;
    use worth_exec::{ExecutionBudget, ExecutionStop};
    let ran = Ran::default();
    let home = counted(&RamDisk::new(), &ran);
    let links = chain(&home, 8);
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    home.act(gesture, |tx| tx.put(links[0], VALUE, int(5)))
        .unwrap();
    let head = home.branch(gesture).unwrap().head();
    let mut tx = home.begin(gesture, None).unwrap();
    tx.put(links[0], VALUE, int(77)).unwrap();
    tx.set_budget(ExecutionBudget::bounded(NonZeroU64::MIN, NonZeroU64::MAX));
    let error = home.commit(tx).into_result().unwrap_err();
    assert_eq!(
        error.interruption(),
        Some(Stop::Execution(ExecutionStop::BudgetExceeded))
    );
    assert_eq!(home.branch(gesture).unwrap().head(), head);
    take(&ran);
    home.adopt_gesture(gesture, worth_home::ReplayActor::System, None)
        .unwrap();
    assert_eq!(total(&home, links[7]), 12);
    assert_eq!(take(&ran), []);
}

#[test]
fn a_revoked_writer_cannot_adopt_or_distinguish_hidden_totals() {
    use super::super::fixture::{admit, principal};
    use worth_authz::{Ability, GrantTarget};
    let refused = [5, 99].map(|value| {
        let home = chain_home();
        let links = chain(&home, 2);
        let who = principal(1);
        let grant = admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
        let gesture = home.begin_gesture(MAIN, Some(who)).unwrap();
        let mut tx = home.begin(gesture, Some(who.into())).unwrap();
        tx.put(links[0], VALUE, int(value)).unwrap();
        home.commit(tx).into_result().unwrap();
        let parent = home.branch(MAIN).unwrap().head();
        home.act(MAIN, |tx| tx.revoke(GrantTarget::Scope(SCOPE), grant))
            .unwrap();
        assert_eq!(home.branch(MAIN).unwrap().head(), parent);
        let denied = home
            .adopt_gesture(
                gesture,
                worth_home::ReplayActor::Principal(who.into()),
                None,
            )
            .unwrap_err();
        assert!(matches!(denied, Error::Authz(_)), "{denied:?}");
        assert_eq!(home.branch(MAIN).unwrap().head(), parent);
        assert_eq!(total(&home, links[1]), 2);
        home.cancel_gesture(gesture).unwrap();
        format!("{denied:?} {denied} {:?}", denied.spec())
    });
    assert_eq!(refused[0], refused[1]);
}

#[test]
fn a_different_reader_recomputes_but_lands_the_same_commit() {
    use super::super::fixture::{admit, principal};
    use worth_authz::Ability;
    let landed = [false, true].map(|same_reader| {
        let ran = Ran::default();
        let home = counted(&RamDisk::new(), &ran);
        let links = chain(&home, 2);
        let who = principal(1);
        admit(&home, who, SCOPE, &[Ability::Read, Ability::Write]);
        let gesture = home.begin_gesture(MAIN, Some(who)).unwrap();
        let mut tx = home
            .begin(gesture, same_reader.then_some(who.into()))
            .unwrap();
        tx.put(links[0], VALUE, int(7)).unwrap();
        home.commit(tx).into_result().unwrap();
        take(&ran);
        let executions = || {
            home.schema()
                .settlement_stats(TOTAL, None)
                .unwrap()
                .counts
                .executions
        };
        let before = executions();
        let receipt = home
            .adopt_gesture(
                gesture,
                worth_home::ReplayActor::Principal(who.into()),
                None,
            )
            .unwrap();
        let callbacks = take(&ran).len();
        assert_eq!(callbacks, if same_reader { 0 } else { 2 });
        assert_eq!(executions() - before, callbacks as u64);
        assert_eq!(total(&home, links[1]), 8);
        (receipt.head().unwrap(), receipt.stages().to_vec())
    });
    assert_eq!(landed[0], landed[1]);
}

#[test]
fn only_the_open_gesture_can_supply_the_first_commit() {
    let ran = Ran::default();
    let home = counted(&RamDisk::new(), &ran);
    for value in [7, 11] {
        let gesture = home.begin_gesture(MAIN, None).unwrap();
        let (link, _) = home
            .act(gesture, |tx| {
                let link = LINKED.create(tx, 0, SCOPE)?;
                tx.put(link, VALUE, int(value))?;
                Ok(link)
            })
            .unwrap();
        assert_eq!(take(&ran), [link]);
        if value == 7 {
            home.cancel_gesture(gesture).unwrap();
            assert!(!home.begin(MAIN, None).unwrap().exists(link).unwrap());
        } else {
            home.adopt_gesture(gesture, worth_home::ReplayActor::System, None)
                .unwrap();
            assert_eq!(total(&home, link), value);
            assert_eq!(take(&ran), []);
        }
    }
}

#[test]
fn a_merge_cannot_shed_the_landing_budget_or_stop_before_seal() {
    use std::num::NonZeroU64;
    use worth_exec::{CancellationSource, ExecutionBudget, ExecutionStop};
    use worth_home::MergeOptions;

    let home = counted(&RamDisk::new(), &Ran::default());
    let (edited, source) = super::previewed_landings::changed_chain(&home, 3);
    let before = home.branch_head(MAIN).unwrap();
    let stop = CancellationSource::new();
    let options = |units| MergeOptions {
        settlement: Some((
            ExecutionBudget::bounded(units, NonZeroU64::MAX),
            stop.token(),
        )),
        ..Default::default()
    };
    let result = home.merge_branch(MAIN, source, &options(NonZeroU64::MIN), None);
    assert_eq!(
        result.unwrap_err().interruption(),
        Some(Stop::Execution(ExecutionStop::BudgetExceeded))
    );
    assert_eq!(home.branch_head(MAIN).unwrap(), before);
    let result = home.merge_branch(
        MAIN,
        source,
        &options(NonZeroU64::MAX),
        Some(&mut |_| {
            stop.cancel();
            Ok(())
        }),
    );
    assert_eq!(
        result.unwrap_err().interruption(),
        Some(Stop::Execution(ExecutionStop::Cancelled))
    );
    assert_eq!(home.branch_head(MAIN).unwrap(), before);
    home.merge_branch(MAIN, source, &Default::default(), None)
        .unwrap();
    assert_eq!(total(&home, edited[2]), 7);
}
