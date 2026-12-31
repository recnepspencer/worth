use super::*;

#[test]
fn choice_scope_drops_prior_placement_tokens() {
    use super::super::fixture::{grant, EDITED_ELSEWHERE};
    let (home, s, row) = start(&RamDisk::new());
    let [a, b] = EDITED_ELSEWHERE;
    let place = |scope, n| {
        s.act::<Edit, _>(Run::Fresh, row.id(), None, |d| {
            d.move_scope(row, scope)?;
            d.set(row, Part::X, n)
        })
        .and_then(Acted::executed)
        .unwrap()
        .1
        .commit()
        .unwrap()
    };
    for (name, scope) in [("a", a), ("b", b)] {
        grant(
            &home,
            (name, s.principal()),
            OWNER,
            GrantTarget::Scope(scope),
        );
    }
    let selected = place(a, 3);
    place(b, 4);
    let branches = s.branches();
    let r = branches.review_revert(selected).unwrap();
    let old = r.edge_conflicts().next().unwrap();
    let resolved = r.choose_edge(old, RestoreBefore).unwrap();
    assert!(resolved.choose_edge(old, KeepCurrent).is_err());
    let resolved = if let [field] = resolved.field_conflicts() {
        resolved.choose(field, KeepCurrent).unwrap()
    } else {
        resolved
    };
    let (shown, x) = resolved.inspect(|v| Ok(v.view(row)?.x)).unwrap();
    assert!(branches.land_revert(shown).unwrap().changed());
    assert_eq!(s.pin().unwrap().view(row).unwrap().x, x);
}

#[test]
fn reverting_creation_keeps_or_removes_the_later_aspect_with_its_row() {
    use super::super::fixture::{text, Drafted};
    let (_home, s, row) = start(&RamDisk::new());
    let birth = s.pin().unwrap().commit();
    s.act::<Edit, _>(Run::Fresh, row.id(), None, |d| {
        d.attach(row, Drafted { by: text("ada") })
    })
    .and_then(Acted::executed)
    .unwrap();
    let b = s.branches();
    let review = b.review_revert(birth).unwrap();
    let [conflict] = review.lifecycle_conflicts() else {
        panic!("one lifecycle dispute")
    };
    let land = |side| {
        let resolved = review.choose_lifecycle(conflict, side).unwrap();
        let (shown, exists) = resolved.inspect(|v| v.exists(row)).unwrap();
        assert_eq!(exists, side == KeepCurrent);
        b.land_revert(shown).unwrap()
    };
    assert!(!land(KeepCurrent).changed());
    let pin = s.pin().unwrap();
    assert_eq!(pin.view(row).unwrap().name, text::<64>("plate"));
    let drafted = pin.aspect::<Drafted>(row).unwrap().unwrap();
    assert_eq!(drafted.decode().unwrap().by, text::<16>("ada"));
    assert!(land(RestoreBefore).changed());
    assert!(!s.pin().unwrap().exists(row).unwrap());
}
