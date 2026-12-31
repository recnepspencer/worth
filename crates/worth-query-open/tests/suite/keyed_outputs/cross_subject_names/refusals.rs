//! A refused plan names its fault and lands nothing. A parcel under another
//! owner or writer never becomes a parent, nor changes the refusal.
use super::*;
use worth_query_decl::Rights;
use worth_query_host::{Grant, GrantTarget, SnapshotRead};

pub(super) const MISSING: &str = "missing prior key";
const SIDES: &str = "split requires distinct sides";
pub(super) const TWICE: &str = "a prior holder was consumed twice";

#[test]
fn a_third_shelf_cannot_choose_between_equal_keys() {
    let w = setup(&RamDisk::new(), &["out=a", "out=b", ""]);
    let names = [w.name(0, "out"), w.name(1, "out")];
    let halves = "x<out#1 y<out#2";
    w.refuse(&[(0, ""), (1, ""), (2, halves)], "ambiguous prior key");
    assert_eq!(names.map(|n| w.now(n)), [["0/out"], ["1/out"]]);
    // Only one departs, so the key is no longer in doubt.
    w.plan(&[(0, ""), (2, halves)]).unwrap();
    assert_eq!(w.now(names[0]), ["2/x", "2/y"]);
    assert_eq!(w.now(names[1]), ["1/out"]);
}

#[test]
fn incomplete_and_repeated_uses_of_a_parcel_across_shelves_are_refused() {
    let w = setup(&RamDisk::new(), &["w=first v=second", "u=third", "", ""]);
    let names = [w.name(0, "w"), w.name(0, "v"), w.name(1, "u")];
    let without_w = (0, "v=second");
    w.refuse(&[without_w, (2, "a<w#1")], SIDES);
    w.refuse(&[without_w, (2, "a<w#1"), (3, "b<w#1")], SIDES);
    // `w` and `u` still stand on their shelves.
    w.refuse(&[(2, "a<w#1"), (3, "b<w#2")], MISSING);
    w.refuse(&[without_w, (2, "m<w+u")], MISSING);
    let (none, empty) = ((0, ""), (1, ""));
    w.refuse(&[none, empty, (2, "m<w+v"), (3, "n<v+u")], TWICE);
    w.refuse(&[none, (2, "m<w+v"), (3, "a<v#1 b<v#2")], TWICE);
    assert_eq!(names.map(|n| w.now(n)), [["0/w"], ["0/v"], ["1/u"]]);
}

#[test]
fn a_crate_cannot_continue_a_parcel_under_the_same_key() {
    let w = setup(&RamDisk::new(), &["w=first", ""]);
    let before = w.s.pin().unwrap().commit();
    let crossed =
        w.s.act(Run::fresh(Arrange {
            ops: worth_query_decl::BoundedVec::new(vec![
                ArrangeOp::SetShelfParcels {
                    shelf: w.shelves[0],
                    parcels: text(""),
                },
                ArrangeOp::SetShelfCrates {
                    shelf: w.shelves[1],
                    crates: text("a<w#1 b<w#2"),
                },
            ])
            .unwrap(),
        }))
        .and_then(Acted::executed);
    assert_eq!(refusal(crossed), MISSING);
    assert_eq!(w.s.pin().unwrap().commit(), before);
}

#[test]
fn a_parcel_leaving_another_warehouse_is_no_parent() {
    let mut w = setup(&RamDisk::new(), &["", ""]);
    let other = w.shelf(warehouse(&w.s), "w=first");
    w.shelves.push(other);
    let name = w.name(2, "w");
    let halves = [(0, "a<w#1"), (1, "b<w#2")];
    w.refuse(&[(2, ""), halves[0], halves[1]], MISSING);
    assert_eq!(refusal(w.change(&[2], &halves)), MISSING);
    assert_eq!(w.now(name), ["2/w"]);
}

/// One birth names one parcel, even where its retired parcel could come back.
#[test]
fn two_keys_of_one_shelf_never_share_a_restored_parcel() {
    let twice = "a=thing b=thing";
    let refuse = |w: &World, plans: &[(usize, &str)]| {
        let (held, commit) = (parcels(&w.s), w.s.pin().unwrap().commit());
        let refused = format!("{:?}", w.plan(plans).unwrap_err());
        assert!(
            refused.contains("Schema(\"emitted identity already exists\")"),
            "{refused}"
        );
        assert_eq!(parcels(&w.s), held);
        assert_eq!(w.s.pin().unwrap().commit(), commit);
    };
    // The parcel has left.
    let w = setup(&RamDisk::new(), &["here=thing"]);
    w.plan(&[(0, "")]).unwrap();
    refuse(&w, &[(0, twice)]);
    // Only its name retired, and the parcel leaves in the same commit.
    for (from, to) in [(0, 1), (1, 0), (0, 0)] {
        let mut plans = ["", ""];
        plans[from] = "here=thing";
        let w = setup(&RamDisk::new(), &plans);
        w.plan(&[(from, "here!")]).unwrap();
        refuse(&w, &[(from, ""), (to, twice)]);
    }
}

/// What a clerk who is shown only the parcels `shown`, and not the warehouse `other`,
/// gets for each plan of shelf 1, or `None` if it lands.
pub(super) fn clerks<const N: usize>(
    w: &World,
    other: EntityRef<Warehouse>,
    shown: &[&str],
    plans: [&str; N],
) -> [Option<String>; N] {
    let clerk = principal(&w.home, "clerk", OWNER);
    w.home
        .govern(|tx| {
            tx.grant(&Grant::deny(
                worth_query_host::grant_named(b"other"),
                clerk,
                Rights::of(VIEWER),
                GrantTarget::Entity(other.id()),
            ))
        })
        .unwrap();
    let s = w.home.session(clerk).unwrap();
    assert!(!s.pin().unwrap().exists(other).unwrap());
    let mut held: Vec<_> = parcels(&s).into_values().collect();
    held.sort();
    assert_eq!(held, shown);
    plans.map(|plan| {
        s.act(Run::fresh(Arrange::one(ArrangeOp::SetShelfParcels {
            shelf: w.shelves[1],
            parcels: text(plan),
        })))
        .and_then(Acted::executed)
        .err()
        .map(|e| format!("{e:?}"))
    })
}

/// Two worlds differ only in what a hidden warehouse holds.
#[test]
fn a_hidden_warehouses_parcels_leave_a_refusal_unchanged() {
    let [empty, full] = ["", "w=first"].map(|hidden| {
        let w = setup(&RamDisk::new(), &["keep=k", ""]);
        let other = warehouse(&w.s);
        w.shelf(other, hidden);
        clerks(&w, other, &["0/keep"], ["a<w#1 b<w#2", "a<w+keep"])
    });
    assert_eq!(empty, full);
    assert!(empty.iter().flatten().all(|e| e.contains(MISSING)));
    assert!(empty.iter().all(Option::is_some));
}

/// A birth taken in a hidden warehouse is refused alike whether its parcel
/// still stands there or has left, whatever else is wrong with the plan, and
/// the refusal never shows that parcel.
#[test]
fn a_hidden_birth_is_refused_alike_live_or_retired() {
    let [live, retired] = [false, true].map(|leaves| {
        let mut w = setup(&RamDisk::new(), &["keep=k", ""]);
        let other = warehouse(&w.s);
        let hidden = w.shelf(other, "w=first");
        w.shelves.push(hidden);
        let held = parcels(&w.s);
        let (first, _) = held.iter().find(|(_, at)| *at == "2/w").unwrap();
        if leaves {
            w.plan(&[(2, "")]).unwrap();
        }
        clerks(&w, other, &["0/keep"], ["n=first", "n=first m=k"]).map(|e| {
            let e = e.unwrap();
            assert!(e.contains("DuplicateBirth"), "{e}");
            assert!(!e.contains(&format!("{first:?}")), "{e}");
            // The slot of a parcel the refused plan minted is random.
            let slots = e
                .split("slot: ")
                .map(|s| s.trim_start_matches(char::is_numeric));
            slots.collect::<String>()
        })
    });
    assert_eq!(live, retired);
}
