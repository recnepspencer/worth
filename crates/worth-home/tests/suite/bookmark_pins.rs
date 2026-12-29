//! A bookmark holds the history it marked: no movement, direct or through a
//! gesture, changes what its pin names, and the pin goes only with the
//! bookmark. Reading it, forking from it, merging it elsewhere and governing
//! it stay allowed.

use std::sync::Arc;

use worth_authz::BranchProtection;
use worth_home::{
    Bookmark, DeleteNote, ForkNote, ForkPlan, ForkProtection, Home, MergeOptions, ReplayActor,
};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{DurabilityPolicy, Error, Sharing, MAIN};
use worth_store::RamDisk;
use worth_value::{ManualClock, Value};

use super::fixture::{clock, label, labelled, open, schema, text, LABEL};

/// A home whose `main` went `1, 2`, was bookmarked, then went on to `3`.
struct Marked {
    disk: RamDisk,
    clock: Arc<ManualClock>,
    home: Home,
    node: EntityId,
    mark: Bookmark,
}

fn history(durability: DurabilityPolicy) -> ForkPlan {
    ForkPlan {
        protection: ForkProtection::HistoryLine,
        ..durability.into()
    }
}

fn rank(home: &Home, branch: BranchId, node: EntityId) -> Option<Value> {
    let fields = home.begin(branch, None).unwrap().get(node, LABEL).unwrap();
    fields.map(|fields| fields[1].clone())
}

fn set_rank(home: &Home, branch: BranchId, node: EntityId, rank: i64) -> Result<(), Error> {
    home.act(branch, |tx| {
        tx.put(node, LABEL, vec![text("n"), Value::Int(rank)])
    })
    .map(drop)
}

fn head(home: &Home, branch: BranchId) -> CommitId {
    home.branch(branch).unwrap().head()
}

impl Marked {
    fn new() -> Self {
        let (disk, clock) = (RamDisk::new(), clock());
        let home = open(&disk, schema(), &clock);
        let node = labelled(&home, "n", 1);
        set_rank(&home, MAIN, node, 2).unwrap();
        let pin = home
            .fork(
                MAIN,
                history(DurabilityPolicy::PowerLossDurable),
                ForkNote::Bookmark("mark".into()),
            )
            .unwrap();
        let mark = home.home_records().unwrap().bookmark("mark").unwrap();
        let mark = mark.unwrap();
        assert_eq!(mark.pin(), pin);
        set_rank(&home, MAIN, node, 3).unwrap();
        Self {
            disk,
            clock,
            home,
            node,
            mark,
        }
    }

    fn pin(&self) -> BranchId {
        self.mark.pin()
    }

    /// Every way a caller can ask for the pin's history to change.
    fn movements(&self) -> Vec<(&'static str, Result<(), Error>)> {
        let (home, pin, node) = (&self.home, self.pin(), self.node);
        let (by, options) = (ReplayActor::System, MergeOptions::default());
        let latest = head(home, MAIN);
        // A branch beside the pin, so merging it into the pin needs a
        // commit; `main` is ahead of the pin, so it would fast-forward.
        let beside = home
            .fork(pin, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        set_rank(home, beside, node, 9).unwrap();
        vec![
            ("commit", set_rank(home, pin, node, 7)),
            (
                "fast-forward",
                home.merge_branch(pin, MAIN, &options, None).map(drop),
            ),
            (
                "merge",
                home.merge_branch(pin, beside, &options, None).map(drop),
            ),
            (
                "cherry-pick",
                home.cherry_pick(pin, latest, by, None).map(drop),
            ),
            (
                "revert",
                home.revert_commit(pin, self.mark.commit(), by, None)
                    .map(drop),
            ),
            (
                "undo",
                home.undo(&home.expected_head(pin).unwrap(), None).map(drop),
            ),
            (
                "undo keeping",
                home.undo_keeping(&home.expected_head(pin).unwrap(), None)
                    .map(drop),
            ),
            ("gesture", home.begin_gesture(pin, None).map(drop)),
            (
                "delete",
                home.delete_branch(pin, None, DeleteNote::None).map(drop),
            ),
        ]
    }

    /// The bookmark, its pin and what the pin shows are as they were made.
    fn assert_kept(&self, home: &Home) {
        let held = home.home_records().unwrap().bookmark("mark").unwrap();
        let held = held.expect("the bookmark stands");
        assert_eq!(held.pin(), self.pin());
        assert_eq!(held.commit(), self.mark.commit());
        assert_eq!(head(home, self.pin()), self.mark.commit());
        assert_eq!(rank(home, self.pin(), self.node), Some(Value::Int(2)));
    }

    fn reopened(self) -> Self {
        drop(self.home);
        let home = open(&self.disk, schema(), &self.clock);
        Self { home, ..self }
    }
}

#[test]
fn no_movement_changes_the_history_a_bookmark_holds() {
    let marked = Marked::new();
    let refused = Error::BranchPinned(marked.pin());
    for (asked, answer) in marked.movements() {
        assert_eq!(answer, Err(refused.clone()), "{asked}");
        marked.assert_kept(&marked.home);
    }
}

#[test]
fn a_pin_stays_fixed_after_replay_and_after_a_checkpoint() {
    let mut marked = Marked::new();
    for checkpoint in [false, true] {
        if checkpoint {
            marked.home.checkpoint().unwrap();
        }
        marked = marked.reopened();
        marked.assert_kept(&marked.home);
        let refused = set_rank(&marked.home, marked.pin(), marked.node, 7);
        assert_eq!(refused, Err(Error::BranchPinned(marked.pin())));
        marked.assert_kept(&marked.home);
    }
}

/// Transactions on a pin and beside it are offered to the writer together;
/// the pin's refusal is its own.
#[test]
fn a_commit_beside_a_refused_one_on_a_pin_still_lands() {
    let marked = Marked::new();
    let (home, pin) = (&marked.home, marked.pin());
    let write = |branch, name| {
        let mut tx = home.begin(branch, None).unwrap();
        label(&mut tx, name, 4);
        tx
    };
    let batch = vec![
        write(MAIN, "before"),
        write(pin, "pinned"),
        write(MAIN, "x"),
    ];
    let mut outcomes = Vec::new();
    std::thread::scope(|scope| {
        let offered: Vec<_> = batch
            .into_iter()
            .map(|tx| scope.spawn(move || home.commit(tx).into_result().map(drop)))
            .collect();
        outcomes.extend(offered.into_iter().map(|offer| offer.join().unwrap()));
    });
    assert_eq!(
        outcomes,
        [Ok(()), Err(Error::BranchPinned(pin)), Ok(())],
        "only the write to the pin is refused"
    );
    marked.assert_kept(home);
}

#[test]
fn a_pin_can_be_read_forked_merged_elsewhere_and_governed() {
    let marked = Marked::new();
    let (home, pin, node) = (&marked.home, marked.pin(), marked.node);
    let line = home
        .fork(
            pin,
            history(DurabilityPolicy::PowerLossDurable),
            ForkNote::HistoryLine {
                parent: MAIN,
                forked_at: None,
            },
        )
        .unwrap();
    assert_eq!(head(home, line), marked.mark.commit());
    set_rank(home, line, node, 8).unwrap();
    home.undo(&home.expected_head(line).unwrap(), None).unwrap();
    home.expected_head(line)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    assert_eq!(rank(home, line, node), Some(Value::Int(8)));
    // A branch opened before the mark takes the marked history by a merge.
    let behind = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.undo(&home.expected_head(behind).unwrap(), None)
        .unwrap();
    home.undo(&home.expected_head(behind).unwrap(), None)
        .unwrap();
    home.merge_branch(behind, pin, &MergeOptions::default(), None)
        .unwrap();
    assert_eq!(head(home, behind), marked.mark.commit());
    let guarded = BranchProtection::open().forbid_branch_from();
    home.set_sharing(pin, Sharing::Shared(guarded), None)
        .unwrap();
    assert_eq!(home.protection(pin).unwrap(), guarded);
    marked.assert_kept(home);
}

#[test]
fn a_pin_is_deleted_only_with_the_bookmark_it_holds() {
    let marked = Marked::new();
    let (home, pin) = (&marked.home, marked.pin());
    for (note, refused) in [
        (DeleteNote::None, Error::BranchPinned(pin)),
        (DeleteNote::Name("mark".into()), Error::BranchPinned(pin)),
    ] {
        assert_eq!(home.delete_branch(pin, None, note), Err(refused));
        marked.assert_kept(home);
    }
    home.delete_branch(pin, None, DeleteNote::Bookmark("mark".into()))
        .unwrap();
    assert!(matches!(home.branch(pin), Err(Error::UnknownBranch(_))));
    let records = home.home_records().unwrap();
    assert!(records.bookmark("mark").unwrap().is_none());
}

/// A bookmark taken while the line moves names the very commit its pin
/// holds, whichever commit won.
#[test]
fn bookmarks_taken_under_a_racing_writer_hold_the_commit_they_name() {
    const MARKS: i64 = 24;
    let marked = Marked::new();
    let (home, node) = (&marked.home, marked.node);
    let names = || (0..MARKS).map(|mark| format!("raced-{mark}"));
    let seen: Vec<_> = std::thread::scope(|scope| {
        scope.spawn(|| (0..MARKS * 4).for_each(|y| set_rank(home, MAIN, node, y).unwrap()));
        let taken = names().map(|name| {
            let plan = history(DurabilityPolicy::PowerLossDurable);
            let pin = home.fork(MAIN, plan, ForkNote::Bookmark(name)).unwrap();
            (pin, head(home, pin), rank(home, pin, node))
        });
        taken.collect()
    });
    let marked = marked.reopened();
    let (home, records) = (&marked.home, marked.home.home_records().unwrap());
    for (name, (pin, commit, shown)) in names().zip(seen) {
        let mark = records.bookmark(&name).unwrap().unwrap();
        assert_eq!((mark.pin(), mark.commit()), (pin, commit), "{name}");
        assert_eq!(head(home, pin), commit, "{name}");
        assert_eq!(rank(home, pin, node), shown, "{name}");
    }
}
