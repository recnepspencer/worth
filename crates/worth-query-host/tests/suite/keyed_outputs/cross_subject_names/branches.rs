//! A merge carries a lineage whose inputs and outputs sit on several
//! shelves, and its preview settles the same one.
use super::*;
use worth_query_decl::WorthRow;
use worth_query_host::{BranchId, Resolutions};

impl World {
    fn fork(&self) -> BranchId {
        let branch = self.s.branches().create("draft").unwrap();
        self.s.branches().switch(branch).unwrap();
        branch
    }

    /// An unrelated commit, so that a merge here is no fast-forward.
    fn diverge(&self) {
        self.s
            .act::<Arrange, _>(Run::Fresh, self.s.principal(), None, |d| {
                d.set(self.warehouse, Warehouse::REVISION, 1)
            })
            .and_then(Acted::executed)
            .unwrap();
    }

    /// Merges `source` and asserts it lands what its preview showed. A
    /// preview lists authored rows only.
    fn land(&self, source: BranchId) {
        let choices = Resolutions::new();
        let before = self.s.pin().unwrap();
        let preview = self.s.branches().preview_merge(source, &choices).unwrap();
        assert!(!preview.fast_forward());
        assert!(preview.conflicts().is_empty());
        self.s
            .branches()
            .merge_branch(source, &choices, None, None)
            .unwrap();
        let mut landed = self.s.pin().unwrap().diff_from(&before).unwrap();
        landed.retain(|change| change.row != <Parcel as WorthRow>::ROW_NAME);
        assert_eq!(preview.landed().unwrap(), landed);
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
        gesture
            .act::<Arrange, _>(Run::Fresh, gesture.principal(), None, |d| {
                for (&shelf, plan) in w.shelves.iter().zip(plans) {
                    d.set(shelf, Shelf::PARCELS, text(plan))?;
                }
                Ok(())
            })
            .and_then(Acted::executed)
            .unwrap();
    }
    gesture.adopt().unwrap();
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
    let choices = Resolutions::new();
    let before = w.s.pin().unwrap().commit();
    let preview = w.s.branches().preview_merge(source, &choices).map(drop);
    let merged = w.s.branches().merge_branch(source, &choices, None, None);
    for refused in [preview, merged.map(drop)] {
        assert_eq!(refusal(refused), "divergent emitted lineage");
    }
    assert_eq!(w.s.pin().unwrap().commit(), before);
    assert_eq!(w.now(whole), ["2/c", "2/d"]);
}
