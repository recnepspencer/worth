//! A merge carries a lineage whose inputs and outputs sit on several
//! shelves, and its preview settles the same one.
use super::*;
use worth_query_decl::lowering::WorthRow;
use worth_query_host::{BranchId, Side as Keep};
use worth_query_ops::ClassOwner;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

impl World {
    pub(super) fn fork(&self) -> BranchId {
        let branch = self.s.branches().create("draft").unwrap();
        self.s.branches().switch(branch).unwrap();
        branch
    }

    /// An unrelated commit, so that a merge here is no fast-forward.
    pub(super) fn diverge(&self) {
        self.s
            .act(Run::fresh(Arrange::one(ArrangeOp::SetWarehouseRevision {
                warehouse: self.warehouse,
                revision: 1,
            })))
            .and_then(Acted::executed)
            .unwrap();
    }

    /// Merges `source` and asserts it lands what its preview showed. A
    /// preview lists authored rows only.
    pub(super) fn land(&self, source: BranchId) {
        let before = self.s.pin().unwrap();
        let preview = self
            .s
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        assert!(!preview.fast_forward());
        assert!(preview.conflicts().is_empty());
        let emitted = [
            <Parcel as WorthRow>::ROW_NAME,
            <Crate as WorthRow>::ROW_NAME,
        ];
        // The preview describes authored edits, each owner resolved on the
        // target before and as merged, exactly as the committed pins do.
        let mut edits = preview.with_candidate(|p| p.diff_from(&before)).unwrap();
        edits.retain(|change| !emitted.contains(&change.row));
        self.s.branches().merge_branch(source, None, None).unwrap();
        let mut landed = self.s.pin().unwrap().diff_from(&before).unwrap();
        landed.retain(|change| !emitted.contains(&change.row));
        assert_eq!(edits.len(), landed.len());
        for (edit, change) in edits.iter().zip(landed) {
            assert_eq!(edit, &change);
            let warehouse = self.warehouse.id();
            let owner = Some(match change.entity == warehouse {
                true => ClassOwner::Root(warehouse),
                false => ClassOwner::OwnedBy(warehouse),
            });
            let expected = match change.kind {
                worth_query_host::ChangeKind::Inserted => (None, owner),
                worth_query_host::ChangeKind::Updated { .. } => (owner, owner),
                worth_query_host::ChangeKind::Removed => (owner, None),
            };
            assert_eq!((change.before_owner, change.after_owner), expected);
        }
    }
}

#[test]
fn splits_and_a_merge_across_shelves_land_with_their_lineage() {
    let w = setup(&RamDisk::new(), &["w=first v=second", "", "", "u=third"]);
    let names = [w.name(0, "w"), w.name(0, "v"), w.name(3, "u")];
    let source = w.fork();
    w.plan(&[(0, "v=second"), (1, "l<w#1"), (2, "r<w#2")])
        .unwrap();
    w.plan(&[(0, ""), (2, "r<w#2 both<v+u"), (3, "")]).unwrap();
    w.plan(&[(1, ""), (3, "ll<l#1"), (0, "lr<l#2")]).unwrap();
    let ends = [(0, "lr"), (2, "r"), (2, "both"), (3, "ll")];
    let drafted = ends.map(|(shelf, key)| w.name(shelf, key));
    w.s.branches().switch(MAIN).unwrap();
    w.diverge();
    assert_eq!(names.map(|n| w.now(n)), [["0/w"], ["0/v"], ["3/u"]]);
    w.land(source);
    assert_eq!(w.now(names[0]), ["0/lr", "2/r", "3/ll"]);
    assert_eq!(w.now(names[1]), ["2/both"]);
    assert_eq!(w.now(names[2]), ["2/both"]);
    assert_eq!(ends.map(|(shelf, key)| w.name(shelf, key)), drafted);
}

#[test]
fn a_gesture_adopts_every_step_of_a_lineage_across_shelves() {
    let w = setup(&RamDisk::new(), &["w=first", "", ""]);
    let whole = w.name(0, "w");
    let gesture = w.s.begin_gesture().unwrap();
    for plans in [["", "l<w#1", "r<w#2"], ["m<l+r", "", ""]] {
        let plans: Vec<_> = plans.into_iter().enumerate().collect();
        w.redraft(&gesture, &[], &plans).unwrap();
    }
    gesture.adopt(None).unwrap();
    assert_eq!(w.now(whole), ["0/m"]);
}

/// Main already dropped the parcel the source split. The only parcel still
/// leaving under that key is another shelf's, with another lineage.
#[test]
fn a_merge_never_mistakes_a_siblings_equal_key_for_the_split_parcel() {
    let w = setup(&RamDisk::new(), &["out=a", "out=b", ""]);
    let (a, b) = (w.name(0, "out"), w.name(1, "out"));
    let source = w.fork();
    w.plan(&[(0, ""), (2, "x<out#1 y<out#2")]).unwrap();
    w.plan(&[(1, "")]).unwrap();
    w.s.branches().switch(MAIN).unwrap();
    w.plan(&[(0, "")]).unwrap();
    w.land(source);
    assert_eq!(w.now(a), ["2/x", "2/y"]);
    assert!(w.now(b).is_empty());
}

#[test]
fn a_parcel_split_differently_on_each_branch_refuses_preview_and_merge() {
    let w = setup(&RamDisk::new(), &["w=first", "", ""]);
    let whole = w.name(0, "w");
    let source = w.fork();
    w.plan(&[(0, ""), (1, "a<w#1 b<w#2")]).unwrap();
    w.s.branches().switch(MAIN).unwrap();
    w.plan(&[(0, ""), (2, "c<w#3 d<w#4")]).unwrap();
    let before = w.s.pin().unwrap().commit();
    let preview =
        w.s.branches()
            .review(worth_query_host::ReviewTarget::Merge(source))
            .map(drop);
    let merged = w.s.branches().merge_branch(source, None, None);
    for refused in [preview, merged.map(drop)] {
        assert_eq!(refusal(refused), "divergent emitted lineage");
    }
    assert_eq!(w.s.pin().unwrap().commit(), before);
    assert_eq!(w.now(whole), ["2/c", "2/d"]);
}

/// The target keeps its shelf as it is, so the parcel never left it.
#[test]
fn a_parcel_its_shelf_still_holds_is_never_landed_on_another() {
    for (from, to) in [(0, 1), (1, 0)] {
        let mut plans = ["", ""];
        plans[from] = "here=thing";
        let w = setup(&RamDisk::new(), &plans);
        let source = w.fork();
        w.plan(&[(from, "")]).unwrap();
        w.plan(&[(to, "there=thing")]).unwrap();
        w.s.branches().switch(MAIN).unwrap();
        w.plan(&[(from, "here=thing more=other")]).unwrap();
        let held = w.names();
        let review =
            w.s.branches()
                .review(worth_query_host::ReviewTarget::Merge(source))
                .unwrap();
        let mut choices = review.clone_merge().unwrap();
        let conflict = review
            .conflicts()
            .iter()
            .find(|c| c.matches_field(Shelf::PARCELS) == Some(w.shelves[from]))
            .unwrap();
        choices.resolve(conflict, Keep::Target).unwrap();
        let preview = choices.clone_merge().unwrap().refresh().map(drop);
        let merged =
            w.s.branches()
                .ref_transaction()
                .unwrap()
                .land(choices.clone_merge().unwrap(), None);
        for refused in [preview, merged.map(drop)] {
            let refused = format!("{:?}", refused.unwrap_err());
            assert!(
                refused.contains("emitted identity already exists"),
                "{refused}"
            );
        }
        assert_eq!(w.names(), held);
    }
}
