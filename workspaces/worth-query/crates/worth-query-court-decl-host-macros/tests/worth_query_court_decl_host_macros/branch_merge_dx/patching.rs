//! Making one commit, and picking or reverting it.
use worth_query_host::facade::branches::{
    BranchDenial, CherryPickOptions, CherryPickParent, MergeDenial, MergePreviewConflict,
    PatchOutcome, ProductRevision, RefSpec,
};

use super::*;

/// One commit, and the branch it was made on.
#[derive(Clone)]
pub struct Made {
    pub commit: RefSpec,
    pub on: &'static str,
}

impl Stockroom {
    /// The branch a court calls `name`. The serving branch has no other name.
    pub fn called(&self, name: &str) -> Branch {
        match name {
            "main" => self.main(),
            name => self.branch(name),
        }
    }

    /// Make one commit of `on`. Branches cut on either side of it keep both ends
    /// of its edge, as a release branch would.
    pub fn commit(&self, on: &'static str, sku: &str, edit: Edit) -> Made {
        self.keep(on);
        self.edit(self.called(on), sku, edit);
        self.kept_head(on)
    }

    /// The head of `on`, kept.
    pub fn kept_head(&self, on: &'static str) -> Made {
        let branch = self.called(on);
        let session = self.session().on_branch(branch);
        let commit = session.branches().disclose_head(branch);
        let commit = RefSpec::History(commit.expect("a head is disclosed"));
        self.keep(on);
        Made { commit, on }
    }

    fn keep(&self, on: &str) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let keeper = format!("keeper-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        self.cut(self.called(on), &keeper);
    }

    pub fn revision(&self, branch: Branch) -> ProductRevision {
        let head = self.session().branches().observe(branch);
        head.expect("the head is observed").revision()
    }

    pub fn pick(
        &self,
        into: &str,
        made: &Made,
        parent: CherryPickParent,
        options: CherryPickOptions,
    ) -> Result<PatchOutcome, BranchDenial> {
        let into = self.called(into);
        let session = self.session().on_branch(self.called(made.on));
        let at = self.revision(into);
        session
            .branches()
            .cherry_pick(into, at, &made.commit, parent, options)
    }

    pub fn revert(
        &self,
        on: &str,
        made: &Made,
        parent: CherryPickParent,
    ) -> Result<PatchOutcome, BranchDenial> {
        let target = self.called(on);
        let session = self.session().on_branch(self.called(made.on));
        let at = self.revision(target);
        session
            .branches()
            .revert_commit(target, at, &made.commit, parent)
    }

    /// Pick what must apply, and return the commit it made.
    pub fn picked(&self, into: &'static str, made: &Made) -> Made {
        let picked = self.pick(
            into,
            made,
            CherryPickParent::Single,
            CherryPickOptions::default(),
        );
        self.applied(into, picked)
    }

    /// Revert what must be reverted, and return the commit it made.
    pub fn reverted(&self, on: &'static str, made: &Made) -> Made {
        let reverted = self.revert(on, made, CherryPickParent::Single);
        self.applied(on, reverted)
    }

    pub fn applied(&self, on: &'static str, done: Result<PatchOutcome, BranchDenial>) -> Made {
        match done {
            Ok(outcome @ PatchOutcome::Applied { .. }) => {
                let reached = self.revision(self.called(on));
                assert_eq!(outcome.settled_revision(), Some(reached));
            }
            other => panic!("the change is made on {on}: {other:?}"),
        }
        self.kept_head(on)
    }

    /// Prove `done` refused, moving nothing.
    pub fn refused(
        &self,
        on: &str,
        done: impl FnOnce(&Self) -> Result<PatchOutcome, BranchDenial>,
    ) -> MergeDenial {
        let before = self.revision(self.called(on));
        let denial = match done(self) {
            Err(BranchDenial::Merge(denial)) => denial,
            other => panic!("the change is refused: {other:?}"),
        };
        assert_eq!(self.revision(self.called(on)), before, "nothing moved");
        denial
    }

    /// The conflicts of a change that must have some, and moves nothing.
    pub fn patch_conflicts(
        &self,
        on: &str,
        done: impl FnOnce(&Self) -> Result<PatchOutcome, BranchDenial>,
    ) -> Vec<MergePreviewConflict> {
        let before = self.revision(self.called(on));
        let conflicts = match done(self) {
            Ok(PatchOutcome::Conflicted(preview)) => preview.conflicts().to_vec(),
            other => panic!("the change conflicts: {other:?}"),
        };
        assert_eq!(self.revision(self.called(on)), before, "nothing moved");
        conflicts
    }

    pub fn balance(&self, branch: &str, sku: &str) -> i64 {
        let held = self.item(self.called(branch), sku);
        held.expect("the item is there").balance
    }
}
