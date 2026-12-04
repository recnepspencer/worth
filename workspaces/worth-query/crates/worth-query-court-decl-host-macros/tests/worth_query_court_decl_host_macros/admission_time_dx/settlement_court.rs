//! A merge, a cherry-pick and a revert are judged at the target's trusted
//! time as branch settlements: `admitted_at()` is one reading of the Home's
//! installed clock and `commit_origin()` is `BranchSettlement`, so stamps
//! carried from their own operations are admitted while a lot that has since
//! expired is refused. The installed clock stands in 2020, when every lot
//! here is valid; any other clock would find them long expired. A Home whose
//! clock cannot be read refuses the settlement instead of reading another.
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::time::controlled_at;
use worth_query_host::facade::branches::{
    BranchName, CherryPickOptions, CherryPickParent, ConflictKind, ConflictSubject, MergeOutcome,
    MergePreviewConflict, PatchOutcome, PreviewOutcome, RefSpec, ViolatedRule,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;
use worth_query_host::facade::runtime::time::ControlledTime;
use worth_query_host::facade::{WorthQueryHomeCloseOptions, WorthQueryHostSession};

use worth_query_decl::facade::application_schema::{CanonicalDate, CanonicalTimestamp};

use super::program::{open, open_directory, owner, DatedHome, DatedProgram};
use super::schema::{DatedSchema, LotView, ReadLot, StampLot};
use super::{at, date};

type Session<'home> = WorthQueryHostSession<'home, DatedSchema, DatedProgram>;

const DAY: Duration = Duration::from_secs(86_400);

/// Noon UTC on 1 March 2020: still 1 March in Mountain time.
fn first_of_march() -> CanonicalTimestamp {
    at(2020, 3, 1, 12, 0)
}

struct Ledger {
    home: DatedHome,
    time: Arc<ControlledTime>,
}

/// Run `court` once on a Memory Home and once on a Directory Home.
fn on_each_medium(label: &str, court: impl Fn(&Ledger)) {
    let mut directory =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("settlement-time-{label}"));
    directory.set_extension(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&directory);
    for path in [None, Some(directory)] {
        let time = controlled_at(first_of_march());
        let home = match &path {
            None => open(Some(Arc::clone(&time))),
            Some(path) => open_directory(path, Arc::clone(&time)),
        };
        let ledger = Ledger { home, time };
        court(&ledger);
        if path.is_some() {
            ledger
                .home
                .close_with(WorthQueryHomeCloseOptions::DEFAULT)
                .expect("the Home closes")
                .reclaim();
        }
    }
}

impl Ledger {
    fn session(&self) -> Session<'_> {
        self.home.session(owner(&self.home))
    }

    fn main(&self) -> Branch {
        self.session().branch()
    }

    /// Cut `name` from the head of `from`.
    fn cut(&self, from: Branch, name: &str) -> Branch {
        let session = self.session();
        let branches = session.branches();
        let head = branches.observe(from).expect("the head is observed");
        let name = BranchName::new(name).expect("a branch name");
        branches
            .create_branch(from, &name, head.revision())
            .expect("a branch at the head")
            .branch()
    }

    /// Stamp `lot` on `branch` now, and return that commit with both ends of
    /// its edge kept by branch cuts.
    fn stamp(&self, branch: Branch, lot: u64, expires_on: CanonicalDate) -> RefSpec {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let keeper = format!("keeper-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        self.cut(branch, &keeper);
        let session = self.session().on_branch(branch);
        session
            .run(StampLot {
                lot,
                effective_on: date(2020, 3, 1),
                expires_on,
            })
            .expect("the lot is stamped");
        let head = session.branches().disclose_head(branch);
        self.cut(branch, &format!("after-{keeper}"));
        RefSpec::History(head.expect("a head is disclosed"))
    }

    fn lot(&self, branch: Branch, lot: u64) -> LotView {
        let session = self.session().on_branch(branch);
        let mut rows = session.query(ReadLot { lot }).expect("the lot reads");
        rows.remove(0)
    }

    fn merge(&self, into: Branch, from: Branch) -> MergeOutcome {
        let session = self.session();
        let branches = session.branches();
        match branches
            .preview_merge(into, from)
            .expect("the merge previews")
        {
            PreviewOutcome::Preview(preview) => {
                let review = preview.review().expect("a whole preview");
                branches
                    .merge(into, from, review)
                    .expect("the merge decides")
            }
            PreviewOutcome::AlreadyCurrent => panic!("the branches differ"),
        }
    }

    fn pick(&self, into: Branch, from: Branch, commit: &RefSpec) -> PatchOutcome {
        let at = self.session().branches().observe(into).unwrap().revision();
        let session = self.session().on_branch(from);
        let picked = session.branches().cherry_pick(
            into,
            at,
            commit,
            CherryPickParent::Single,
            CherryPickOptions::default(),
        );
        picked.expect("the pick decides")
    }

    fn revert(&self, on: Branch, commit: &RefSpec) -> PatchOutcome {
        let session = self.session().on_branch(on);
        let at = session.branches().observe(on).unwrap().revision();
        let reverted = session
            .branches()
            .revert_commit(on, at, commit, CherryPickParent::Single);
        reverted.expect("the revert decides")
    }
}

/// The one conflict is the trusted-dates rule, and nothing moved.
fn refused_by_the_rule(conflicts: &[MergePreviewConflict]) {
    let [conflict] = conflicts else {
        panic!("one rule is violated: {conflicts:?}");
    };
    assert_eq!(conflict.kind(), ConflictKind::PostMergeInvariant);
    assert!(matches!(
        conflict.subject(),
        ConflictSubject::Invariant {
            rule: ViolatedRule::Declared(_)
        }
    ));
}

#[test]
fn a_merge_is_admitted_at_the_targets_trusted_time_carrying_its_stamps() {
    on_each_medium("merge", |ledger| {
        let (main, side) = (ledger.main(), ledger.cut(ledger.main(), "side"));
        ledger.stamp(side, 1, date(2020, 12, 31));
        ledger.time.advance(DAY);
        // An authored rule would refuse the carried stamp of a day ago.
        let merged = ledger.merge(main, side);
        assert!(matches!(merged, MergeOutcome::Merged { .. }), "{merged:?}");
        let lot = ledger.lot(main, 1);
        assert_eq!(lot.stamped_at, first_of_march());
        assert_eq!(lot.expires_on, date(2020, 12, 31));
    });
}

#[test]
fn a_merge_carrying_a_lot_expired_by_the_targets_trusted_time_conflicts() {
    on_each_medium("merge-expired", |ledger| {
        let (main, side) = (ledger.main(), ledger.cut(ledger.main(), "side"));
        let before = ledger.lot(main, 1);
        ledger.stamp(side, 1, date(2020, 3, 1));
        ledger.time.advance(DAY);
        let MergeOutcome::Conflicted(preview) = ledger.merge(main, side) else {
            panic!("the expired lot conflicts");
        };
        refused_by_the_rule(preview.conflicts());
        assert_eq!(ledger.lot(main, 1), before);
    });
}

#[test]
fn a_cherry_pick_is_judged_at_the_targets_trusted_time() {
    on_each_medium("pick", |ledger| {
        let (main, side) = (ledger.main(), ledger.cut(ledger.main(), "side"));
        let valid = ledger.stamp(side, 1, date(2020, 12, 31));
        let expiring = ledger.stamp(side, 2, date(2020, 3, 1));
        ledger.time.advance(DAY);
        let picked = ledger.pick(main, side, &valid);
        assert!(matches!(picked, PatchOutcome::Applied { .. }), "{picked:?}");
        assert_eq!(ledger.lot(main, 1).stamped_at, first_of_march());
        let PatchOutcome::Conflicted(preview) = ledger.pick(main, side, &expiring) else {
            panic!("the expired lot conflicts");
        };
        refused_by_the_rule(preview.conflicts());
    });
}

#[test]
fn a_revert_is_judged_at_the_targets_trusted_time() {
    on_each_medium("revert", |ledger| {
        let main = ledger.main();
        ledger.stamp(main, 1, date(2020, 12, 31));
        ledger.stamp(main, 2, date(2020, 3, 1));
        ledger.time.advance(Duration::from_secs(3_600));
        let extended = ledger.stamp(main, 1, date(2021, 6, 30));
        let renewed = ledger.stamp(main, 2, date(2020, 12, 31));
        ledger.time.advance(DAY);
        // Undoing the extension restores the stamp of an hour before it.
        let reverted = ledger.revert(main, &extended);
        assert!(
            matches!(reverted, PatchOutcome::Applied { .. }),
            "{reverted:?}"
        );
        let lot = ledger.lot(main, 1);
        assert_eq!(
            (lot.stamped_at, lot.expires_on),
            (first_of_march(), date(2020, 12, 31))
        );
        // Undoing the renewal would restore an expiry already past.
        let PatchOutcome::Conflicted(preview) = ledger.revert(main, &renewed) else {
            panic!("restoring the expired lot conflicts");
        };
        refused_by_the_rule(preview.conflicts());
        assert_eq!(ledger.lot(main, 2).expires_on, date(2020, 12, 31));
    });
}

#[test]
fn a_home_whose_clock_cannot_be_read_refuses_a_merge_rather_than_read_another() {
    on_each_medium("merge-unavailable", |ledger| {
        let (main, side) = (ledger.main(), ledger.cut(ledger.main(), "side"));
        ledger.stamp(side, 1, date(2999, 12, 31));
        use worth_query_host::facade::branches::{BranchDenial, MergeDenial};
        let session = ledger.session();
        let branches = session.branches();
        let before = branches.observe(main).unwrap().revision();
        let PreviewOutcome::Preview(preview) = branches.preview_merge(main, side).unwrap() else {
            panic!("the branches differ");
        };
        let review = preview.review().expect("a whole preview");
        ledger.time.set_wall_available(false);
        let denied = branches.merge(main, side, review).unwrap_err();
        assert!(
            matches!(denied, BranchDenial::Merge(MergeDenial::TrustedTime(_))),
            "{denied:?}"
        );
        assert_eq!(branches.observe(main).unwrap().revision(), before);
        ledger.time.set_wall_available(true);
        let merged = ledger.merge(main, side);
        assert!(matches!(merged, MergeOutcome::Merged { .. }), "{merged:?}");
    });
}
