use super::*;

#[test]
fn denying_the_account_hides_existence_links_counts_names_blobs_and_deltas() {
    let w = setup(&RamDisk::new());
    let who = principal(&w.home, "viewer", VIEWER);
    let viewer = w.home.session(who).unwrap();
    let id = packages(&viewer)[0];
    w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
        d.relate::<Note>(w.manifest, id)
    })
    .and_then(Acted::executed)
    .unwrap();
    let shown = viewer.pin().unwrap();
    assert!(shown.edge::<Note>(w.manifest, id).unwrap());
    let name = shown.name_of(id.id()).unwrap().unwrap();
    assert_eq!(
        shown.produced::<Contents>(id).unwrap().unwrap().len(),
        100_000
    );
    w.home
        .govern(|tx| {
            tx.grant(&Grant::deny(
                worth_query_host::grant_named(b"deny"),
                who,
                Rights::of(VIEWER),
                GrantTarget::Entity(w.owner.id()),
            ))
        })
        .unwrap();
    let hidden = viewer.pin().unwrap();
    assert!(!hidden.exists(w.order).unwrap());
    assert!(!hidden.exists(id).unwrap());
    assert!(hidden.exists(w.manifest).unwrap());
    assert!(!hidden.edge::<Note>(w.manifest, id).unwrap());
    assert_eq!(
        hidden
            .neighbors::<Note>(w.manifest, 5)
            .unwrap()
            .rows()
            .count(),
        0
    );
    assert!(hidden.get(id).unwrap().is_none());
    assert!(packages(&viewer).is_empty());
    assert!(!hidden.edge::<Contains>(w.order, id).unwrap());
    assert!(hidden.name_of(id.id()).unwrap().is_none());
    assert!(hidden.resolve_name(name, NameSelection::Exact).is_err());
    assert!(
        matches!(hidden.produced::<Contents>(id),Err(Error::NotFound(missing)) if missing==id.id())
    );
    w.mode(2).unwrap();
    let now = viewer.pin().unwrap();
    assert!(now.diff_from(&hidden).unwrap().is_empty());
    assert!(now.resolve_name(name, NameSelection::Exact).is_err());
    assert!(packages(&viewer).is_empty());
}

#[test]
fn recursive_origin_survives_suppression_but_a_replaced_order_has_a_new_life() {
    let w = setup(&RamDisk::new());
    let first = packages(&w.s)[0];
    let name = w.s.pin().unwrap().name_of(first.id()).unwrap().unwrap();
    w.mode(0).unwrap();
    assert!(packages(&w.s).is_empty());
    w.mode(1).unwrap();
    assert_eq!(packages(&w.s), [first]);
    assert_eq!(w.s.pin().unwrap().name_of(first.id()).unwrap(), Some(name));
    w.s.act::<Ship, _>(Run::Fresh, w.s.principal(), None, |d| {
        d.delete(w.order)?;
        d.insert(Order {
            account: w.owner,
            mode: 1,
            price: 50,
        })
    })
    .and_then(Acted::executed)
    .unwrap();
    let next = packages(&w.s)[0];
    assert_ne!(next, first);
    assert_ne!(w.s.pin().unwrap().name_of(next.id()).unwrap(), Some(name));
}
