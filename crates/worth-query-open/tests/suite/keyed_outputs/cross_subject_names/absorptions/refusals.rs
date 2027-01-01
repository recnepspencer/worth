//! A merge that keeps a name is refused whole unless the parcel it keeps and
//! each one it absorbs are there to take, once, under one owner and writer.
use super::super::refusals::{clerks, MISSING, TWICE};
use super::*;

#[test]
fn a_parcel_that_never_was_or_still_stands_cannot_join() {
    let w = setup(&RamDisk::new(), &["right=r k=k", "l=l", ""]);
    let held = w.names();
    let refuse = |plans: Plans<'_>| w.refuse(plans, MISSING);
    let without_l = (1, "");
    // The kept parcel is missing, or stays under its own key.
    refuse(&[without_l, (2, "m<<gone+l")]);
    refuse(&[without_l, (2, "gone<<gone+l")]);
    refuse(&[without_l, (2, "m<<right+l")]);
    // So is or does the absorbed one.
    refuse(&[(0, "right<<right+gone k=k")]);
    refuse(&[(0, "right<<right+l k=k")]);
    refuse(&[(0, "right<<right+k k=k")]);
    refuse(&[(0, "right<<right+k+l")]);
    refuse(&[(0, "k=k"), (2, "m<<right+l")]);
    assert_eq!(w.names(), held);
}

/// Only its op tells that the merge settled, so a changed plan is checked
/// against the shelf's own set.
#[test]
fn a_settled_merge_cannot_claim_a_parcel_still_on_its_shelf() {
    for plan in ["right<<right+l", "m<<right+l"] {
        let w = setup(&RamDisk::new(), &["right=r l=l k=k"]);
        w.plan(&[(0, &format!("{plan} k=k"))]).unwrap();
        let held = w.names();
        let reason = "a merged row is still in the set";
        w.refuse(&[(0, &format!("{plan}+k k=k"))], reason);
        w.refuse(&[(0, &format!("{plan} k=k l=new"))], reason);
        assert_eq!(w.names(), held);
    }
}

/// The slot may even hold a name that absorbed others before.
#[test]
fn a_slot_that_holds_another_name_is_never_taken_over() {
    let w = setup(&RamDisk::new(), &["x=x y=y", "right=r l=l"]);
    let names = ["right", "l"].map(|key| w.name(1, key));
    let reason = "merge needs a fresh holder";
    for next in ["x=x y=y", "x<<x+y"] {
        w.plan(&[(0, next)]).unwrap();
        let x = w.name(0, "x");
        w.refuse(&[(0, "x<<right+l"), (1, "")], reason);
        w.refuse(&[(0, "x<<right+l"), (1, "l=l")], reason);
        assert_eq!(refusal(w.change(&[1], &[(0, "x<<right+l")])), reason);
        assert_eq!(w.name(0, "x"), x);
        assert_eq!(names.map(|n| w.now(n)), [["1/right"], ["1/l"]]);
    }
}

#[test]
fn a_parcel_joins_only_one_merge_or_split() {
    let w = setup(&RamDisk::new(), &["right=r p=p", "l=l k=k", ""]);
    let held = w.names();
    let refuse = |right: &str, other: &str| {
        w.refuse(&[(0, right), (1, ""), (2, other)], TWICE);
    };
    // The absorbed parcel, where both merges keep their own.
    refuse("right<<right+l p<<p+l", "");
    refuse("right<<right+l", "m<<p+l");
    refuse("right<<right+l p=p", "m<l+k");
    refuse("right<<right+l p=p", "a<l#1 b<l#2");
    // The kept one.
    refuse("", "m<<right+l n<<right+k");
    refuse("", "m<<right+l n<<k+right");
    refuse("m<<right+l", "a<right#1 b<right#2");
    assert_eq!(w.names(), held);
}

#[test]
fn a_kept_name_absorbs_only_names_of_its_own_scheme() {
    for (start, plan) in [
        ("right=r l=$l", "right<<right+l"),
        ("right=r l=$l", "m<<right+l"),
        ("right=$r l=l", "right<<right+l"),
        ("right=$r l=l", "m<<right+l"),
    ] {
        let w = setup(&RamDisk::new(), &[start]);
        let held = w.names();
        w.refuse(&[(0, plan)], "merge needs a single scheme");
        assert_eq!(w.names(), held);
    }
    let w = setup(&RamDisk::new(), &["right=$r l=$l"]);
    let name = w.name(0, "right");
    w.plan(&[(0, "right<<right+l")]).unwrap();
    assert_eq!(w.name(0, "right"), name);
}

#[test]
fn a_no_op_transfer_self_absorption_or_duplicate_input_is_malformed() {
    let w = setup(&RamDisk::new(), &["right=r l=l"]);
    let before = w.s.pin().unwrap().commit();
    for plan in [
        "right<<right",
        "right<<right+right",
        "m<<right+right",
        "right<<right+l+l",
        "m<<right+l+l",
    ] {
        let refused = format!("{:?}", w.plan(&[(0, plan)]).unwrap_err());
        assert!(refused.contains("InvalidEmission"), "{refused}");
    }
    assert_eq!(w.s.pin().unwrap().commit(), before);
}

#[test]
fn a_parcel_of_another_warehouse_neither_keeps_nor_joins() {
    let mut w = setup(&RamDisk::new(), &["right=r l=l", ""]);
    let other = w.shelf(warehouse(&w.s), "right=far k=k");
    w.shelves.push(other);
    let held = w.names();
    for mine in ["right<<right+k l=l", "m<<right+k", "m<<k+right"] {
        w.refuse(&[(0, mine), (2, "")], MISSING);
        assert_eq!(refusal(w.change(&[2], &[(0, mine)])), MISSING);
    }
    w.refuse(&[(1, "m<<right+l"), (0, "right=r"), (2, "")], MISSING);
    assert_eq!(w.names(), held);
}

#[test]
fn a_crate_neither_keeps_nor_joins_a_parcel() {
    let w = setup(&RamDisk::new(), &["right=r", ""]);
    let crates = |plan: &str, parcels: &str| {
        w.s.act(Arrange {
            ops: worth_query_decl::BoundedVec::new(vec![
                ArrangeOp::SetShelfParcels {
                    shelf: w.shelves[0],
                    parcels: text(parcels),
                },
                ArrangeOp::SetShelfCrates {
                    shelf: w.shelves[1],
                    crates: text(plan),
                },
            ])
            .unwrap(),
        })
    };
    crates("box=b", "right=r").unwrap();
    let held = w.names();
    for mine in ["right<<right+box", "m<<right+box", "m<<box+right"] {
        assert_eq!(
            refusal(crates("", mine).map_err(worth_query_host::Error::from)),
            MISSING
        );
    }
    assert_eq!(w.names(), held);
}

/// Three worlds differ only in what a hidden warehouse holds or has held.
#[test]
fn a_hidden_warehouses_parcels_leave_an_absorption_unchanged() {
    let worlds = ["", "l=l right=far", "gone"].map(|hidden| {
        let mut w = setup(&RamDisk::new(), &["keep=k", "right=r k=j"]);
        let other = warehouse(&w.s);
        let shelf = w.shelf(other, hidden.trim_start_matches("gone"));
        w.shelves.push(shelf);
        if hidden == "gone" {
            w.plan(&[(2, "l=l right=far")]).unwrap();
            w.plan(&[(2, "")]).unwrap();
        }
        let plans = ["right<<right+l", "m<<right+l", "m<<l+right"];
        let shown = ["0/keep", "1/k", "1/right"];
        let refused = clerks(&w, other, &shown, plans);
        assert!(refused.iter().flatten().all(|e| e.contains(MISSING)));
        assert!(refused.iter().all(Option::is_some));
        // The visible parcels still merge.
        let landed = clerks(&w, other, &shown, ["right<<right+k"]);
        assert_eq!(landed, [None]);
        refused
    });
    assert_eq!(worlds[0], worlds[1]);
    assert_eq!(worlds[0], worlds[2]);
}
