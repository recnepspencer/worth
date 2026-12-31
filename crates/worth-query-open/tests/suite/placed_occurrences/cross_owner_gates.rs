//! One gate over occurrences decides on the summaries of the definitions
//! they place, whichever owner's row a movement changes and however it
//! moves the ref. A refused movement leaves the branch where it was.

use super::*;
use worth_query_host::BranchId;
use worth_query_ops::GateReadiness;
use worth_query_ops::OpsConflictReviewExt;
use worth_query_ops::OpsReadinessExt;

struct World {
    home: Home<Fleet>,
    s: Session<Fleet>,
    part: EntityRef<Definition>,
    occurrence: EntityRef<Occurrence>,
}

/// Main with one unreleased occurrence of a ready definition.
fn world() -> World {
    let home = open(&RamDisk::new());
    let s = engineer(&home);
    let assembly = assembly(&s);
    let (part, occurrence) = act(
        &s,
        DefineAndInstantiate {
            assembly,
            size: Some(2),
            number: 1,
            release: false,
        },
    )
    .unwrap();
    World {
        home,
        s,
        part,
        occurrence,
    }
}

impl World {
    fn release(&self, released: bool) -> Result<(), Error> {
        act(
            &self.s,
            SetReleased {
                occurrence: self.occurrence,
                released,
            },
        )
    }

    /// The gate refuses `movement`, naming the occurrence, and main and
    /// everything placed on it stay as they were.
    fn refuses<T: std::fmt::Debug>(
        &self,
        movement: impl FnOnce(&Session<Fleet>) -> Result<T, Error>,
    ) {
        let seen = || {
            let ready = [placed(&self.s, true), placed(&self.s, false)];
            (self.s.pin().unwrap().commit(), ready)
        };
        let before = seen();
        let refusal = movement(&self.s).unwrap_err();
        assert_eq!(
            refusal.gate().map(|g| g.gate()),
            Some(READY.id()),
            "{refusal:?}"
        );
        let spec = refusal.spec();
        assert_eq!(spec.gate_reason, Some("unready"));
        assert_eq!(spec.gate_subject, Some(self.occurrence.id()));
        assert_eq!(seen(), before);
    }

    /// A branch off main where the definition's size is `size`.
    fn fork(&self, name: &str, size: Option<u64>) -> BranchId {
        let fork = self.s.branches().create(name).unwrap();
        self.s.branches().switch(fork).unwrap();
        resize(&self.s, self.part, size).unwrap();
        self.s.branches().switch(MAIN).unwrap();
        fork
    }
}

#[test]
fn a_commit_is_judged_from_either_owners_side() {
    let w = world();
    // The design's own edit, against a summary that is not ready or absent.
    for size in [Some(1), None] {
        resize(&w.s, w.part, size).unwrap();
        w.refuses(|_| w.release(true));
    }
    resize(&w.s, w.part, Some(2)).unwrap();
    w.release(true).unwrap();
    // The library's edit, which writes no occurrence at all.
    for size in [Some(1), None] {
        w.refuses(|s| resize(s, w.part, size));
    }
    resize(&w.s, w.part, Some(3)).unwrap();
    // An edge alone, onto a definition not ready.
    let other = act(
        &w.s,
        DefinePart {
            size: Some(1),
            recipe: 7,
        },
    )
    .unwrap();
    w.refuses(|s| {
        act(
            s,
            RetargetOcc {
                occurrence: w.occurrence,
                old: w.part,
                new: other,
            },
        )
    });
    w.refuses(|s| {
        act(
            s,
            UnrelateOcc {
                occurrence: w.occurrence,
                definition: w.part,
            },
        )
    });
    // One commit that both releases it and readies its definition lands.
    w.release(false).unwrap();
    resize(&w.s, w.part, Some(1)).unwrap();
    act(
        &w.s,
        ReleaseAndResize {
            occurrence: w.occurrence,
            released: true,
            definition: w.part,
            size: Some(4),
        },
    )
    .unwrap();
}

#[test]
fn a_merge_is_judged_on_the_summary_it_settles() {
    let w = world();
    let (unready, ready) = (w.fork("unready", Some(1)), w.fork("ready", Some(6)));
    // Neither side alone breaks the gate: main releases, the fork shrinks.
    w.release(true).unwrap();
    let review =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(unready))
            .unwrap();
    // A preview reads for its reader alone, so it decides no other owner's.
    assert_eq!(
        review.readiness().unwrap().details().gates,
        [(READY.id(), GateReadiness::Unknown)]
    );
    w.refuses(|s| s.branches().merge_branch(unready, None, None));
    w.s.branches().merge_branch(ready, None, None).unwrap();
    assert_eq!(meeting(&w.s, 105.0, 0.5), [1]);
}

#[test]
fn a_fast_forward_is_judged_on_the_summary_it_lands() {
    let w = world();
    w.release(true).unwrap();
    let (unready, ready) = (w.fork("unready", Some(1)), w.fork("ready", Some(6)));
    let review =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(unready))
            .unwrap();
    assert!(review.fast_forward());
    w.refuses(|s| s.branches().merge_branch(unready, None, None));
    w.s.branches().merge_branch(ready, None, None).unwrap();
    assert_eq!(meeting(&w.s, 105.0, 0.5), [1]);
}

#[test]
fn a_revert_is_judged_on_the_summary_it_restores() {
    let w = world();
    resize(&w.s, w.part, Some(1)).unwrap();
    resize(&w.s, w.part, Some(3)).unwrap();
    let readied = w.s.pin().unwrap().commit();
    w.release(true).unwrap();
    w.refuses(|s| s.branches().revert_commit(readied));
    w.release(false).unwrap();
    w.s.branches().revert_commit(readied).unwrap();
    assert_eq!(placed(&w.s, false), [1]);
}

#[test]
fn an_undo_is_judged_on_the_summary_it_returns_to() {
    let w = world();
    resize(&w.s, w.part, Some(1)).unwrap();
    resize(&w.s, w.part, Some(3)).unwrap();
    // Unreleased, main once held it unready; an undo may not return there.
    w.refuses(|s| s.history().undo(&s.branch_head().unwrap()));
    resize(&w.s, w.part, Some(5)).unwrap();
    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    assert!(meeting(&w.s, 104.0, 0.5).is_empty());
    assert_eq!(placed(&w.s, true), [1]);
}

#[test]
fn a_movement_the_projections_do_not_show_is_not_judged() {
    let w = world();
    resize(&w.s, w.part, Some(1)).unwrap();
    let kept = w.s.pin().unwrap().commit();
    let recipe = |recipe| {
        act(
            &w.s,
            SetRecipe {
                definition: w.part,
                recipe,
            },
        )
    };
    recipe(8).unwrap();
    // The gate refuses any undo it judges here, and the undo does change the
    // summary's row: only in a field its owner keeps to itself.
    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    assert_eq!(w.s.pin().unwrap().commit(), kept);
    w.refuses(|s| {
        act(
            s,
            RecipeAndRelease {
                definition: w.part,
                recipe: 9,
                occurrence: w.occurrence,
                released: true,
            },
        )
    });
}

#[test]
fn a_cold_home_still_judges_across_owners() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let s = engineer(&home);
    let who = s.principal();
    let assembly = assembly(&s);
    let (part, occurrence) = act(
        &s,
        DefineAndInstantiate {
            assembly,
            size: Some(2),
            number: 1,
            release: true,
        },
    )
    .unwrap();
    drop((s, home));
    disk.crash();
    let home = open(&disk);
    let s = home.session(who).unwrap();
    let w = World {
        home,
        s,
        part,
        occurrence,
    };
    w.refuses(|s| resize(s, part, None));
    resize(&w.s, part, Some(9)).unwrap();
    assert!(worth_query_ops::OpsHome::new(&w.home)
        .diagnostics()
        .settlement_stats::<Place>(None)
        .is_ok());
}
