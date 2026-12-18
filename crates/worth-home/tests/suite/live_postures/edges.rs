//! Only an edge the policy follows can change disclosure. Even then,
//! the reader must be able to distinguish the two authority decisions.

use super::*;

#[test]
fn a_hidden_link_to_a_shared_part_neither_moves_the_epoch_nor_wakes_the_supplier() {
    let world = |linked| {
        let home = home();
        let (supplier, [part, internal, other]) = beside_hidden(&home);
        let watch = home.subscribe(MAIN, supplier).unwrap();
        watch.narrow(WatchFootprint::new().table(NODE)).unwrap();
        let wakes = woken(&watch);
        let view = || home.view(MAIN, supplier, None).unwrap();
        let before = view();
        home.act(MAIN, |tx| {
            if linked {
                tx.relate(LINK, internal, part)?;
            }
            tx.put(other, NOTE, vec![Value::text("internal")])
        })
        .unwrap();
        let after = view();
        assert_eq!(wakes.load(Ordering::SeqCst), 0);
        assert_eq!(watch.poll().unwrap(), Default::default());
        assert!(after.diff_from(&before).unwrap().is_empty());
        assert_eq!(after.entities(NODE, None).unwrap(), [part]);
        assert_eq!(after.relation_epoch(), before.relation_epoch());
        after.relation_epoch()
    };
    assert_eq!(world(true), world(false));
}

#[test]
fn a_readable_endpoint_alone_cannot_reveal_a_hidden_authority_move() {
    for (kind, budget) in [(LINK, 2), (OWNS, 3)] {
        let policy = RebacPolicy::new()
            .inherit_through(RelationKind::new(OWNS))
            .with_traversal_budget(budget);
        let home = open(&RamDisk::new(), schema_under(policy), &clock());
        let (reader, [seen, a, b]) = beside_hidden(&home);
        let watch = home.subscribe(MAIN, reader).unwrap();
        let wakes = woken(&watch);
        // The hidden inheritance moves the epoch. A data link must not
        // add a third seed and exhaust the two-entity budget. With three
        // seeds, inheriting from an ungranted parent leaves rights intact.
        home.act(MAIN, |tx| {
            tx.relate(OWNS, a, b)?;
            tx.relate(kind, seen, a)
        })
        .unwrap();
        assert_eq!(wakes.load(Ordering::SeqCst), 0, "relation {kind}");
        let poll = watch.poll().unwrap();
        assert_eq!((poll.changes.len(), poll.lagged), (0, 0));
        assert_eq!(poll.readopted, Some(home.posture(MAIN, reader).unwrap()));
    }
}

#[test]
fn adding_and_removing_inheritance_resyncs_the_reader_immediately() {
    let home = home();
    let (reader, [parent, child, _]) = beside_hidden(&home);
    let view = || home.view(MAIN, reader, None).unwrap();
    assert!(!view().exists(child).unwrap());
    let watch = home.subscribe(MAIN, reader).unwrap();
    let wakes = woken(&watch);
    for add in [true, false] {
        let epoch = view().relation_epoch();
        home.act(MAIN, |tx| match add {
            true => tx.relate(OWNS, child, parent),
            false => tx.unrelate(OWNS, child, parent),
        })
        .unwrap();
        assert_eq!(wakes.swap(0, Ordering::SeqCst), 1);
        let now = view();
        assert_ne!(now.relation_epoch(), epoch);
        assert_eq!(now.relation_epoch(), now.commit());
        assert_eq!(now.exists(child).unwrap(), add);
        assert_eq!(told(&watch), (Vec::new(), 1));
    }
}

#[test]
fn edge_diff_includes_a_link_newly_disclosed_through_another_relation() {
    use worth_relational::{EdgeChangeKind, EdgeDiff};
    let home = home();
    let (reader, [parent, child, _]) = beside_hidden(&home);
    home.act(MAIN, |tx| tx.relate(LINK, parent, child)).unwrap();
    let before = home.view(MAIN, reader, None).unwrap();
    home.act(MAIN, |tx| tx.relate(OWNS, child, parent)).unwrap();
    let after = home.view(MAIN, reader, None).unwrap();
    let added = |kind, from, to| EdgeDiff {
        kind,
        from,
        to,
        change: EdgeChangeKind::Added,
    };
    let mut links = [added(LINK, parent, child), added(LINK, child, parent)];
    links.sort_by_key(|edge| edge.from);
    assert_eq!(
        after.edge_diff_from(&before).unwrap(),
        [added(OWNS, child, parent), links[0], links[1]]
    );
}
