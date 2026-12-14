//! A refused plan names its fault and lands nothing. A parcel under another
//! owner or writer never becomes a parent, nor changes the refusal.
use super::*;
use worth_query_host::{Grant, GrantTarget, Rights};

const MISSING: &str = "missing prior key";
const SIDES: &str = "split requires distinct sides";
const TWICE: &str = "a prior holder was consumed twice";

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
        w.s.act::<Arrange, _>(Run::Fresh, w.s.principal(), None, |d| {
            d.set(w.shelves[0], Shelf::PARCELS, text(""))?;
            d.set(w.shelves[1], Shelf::CRATES, text("a<w#1 b<w#2"))
        })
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

/// Two worlds differ only in what a hidden warehouse holds.
#[test]
fn a_hidden_warehouses_parcels_leave_a_refusal_unchanged() {
    let [empty, full] = ["", "w=first"].map(|hidden| {
        let w = setup(&RamDisk::new(), &["keep=k", ""]);
        let other = warehouse(&w.s);
        let secret = w.shelf(other, hidden);
        let clerk = principal(&w.home, "clerk", OWNER);
        let gov = w.home.governance();
        gov.grant(&Grant::deny(
            gov.grant_id(b"other"),
            clerk,
            Rights::of(VIEWER),
            GrantTarget::Entity(other.id()),
        ))
        .unwrap();
        let s = w.home.session(clerk).unwrap();
        assert!(!s.pin().unwrap().exists(secret).unwrap());
        let shown: Vec<_> = parcels(&s).into_values().collect();
        let refused = ["a<w#1 b<w#2", "a<w+keep"].map(|plan| {
            refusal(
                s.act::<Arrange, _>(Run::Fresh, clerk, None, |d| {
                    d.set(w.shelves[1], Shelf::PARCELS, text(plan))
                })
                .and_then(Acted::executed),
            )
        });
        (shown, refused)
    });
    assert_eq!(empty, full);
    assert_eq!(empty, (vec!["0/keep".to_owned()], [MISSING; 2]));
}
