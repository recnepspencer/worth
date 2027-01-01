use super::*;

fn readers(s: &Session<Documents>) -> (Step, Step, Vec<Step>, Step) {
    let steps = s
        .act(Change {
            ops: worth_query_decl::BoundedVec::new(vec![DocOp::SeedReaders]).unwrap(),
        })
        .unwrap()
        .steps;
    (steps[0], steps[1], steps[2..8].to_vec(), steps[8])
}

// Each reader observes a single predicate, without an adjacency scan,
// name, or row field dependency that could mask a lost negative read.
#[test]
fn each_empty_predicate_tracks_the_edge_and_its_own_arrivals() {
    let calls = Calls::default();
    let home = open(&RamDisk::new(), calls.clone());
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let (a, b, readers, foreign) = readers(&s);
    let check = |expected| {
        for &reader in &readers {
            assert_eq!(result(&s, reader), expected);
        }
        assert_eq!(result(&s, foreign), 0);
    };
    check(0);
    calls.lock().unwrap().clear();
    move_span(&s, a, 4);
    check(1);
    assert!(!calls.lock().unwrap().iter().any(|&p| p == 2 || p == 9));
    calls.lock().unwrap().clear();
    move_span(&s, b, 12);
    check(1);
    assert_eq!(*calls.lock().unwrap(), [2]);
    for attach in [false, true] {
        s.act(Change {
            ops: worth_query_decl::BoundedVec::new(
                readers
                    .iter()
                    .map(|&reader| {
                        if attach {
                            DocOp::RelateDependsOn {
                                from: reader,
                                to: a,
                            }
                        } else {
                            DocOp::UnrelateDependsOn {
                                from: reader,
                                to: a,
                            }
                        }
                    })
                    .collect(),
            )
            .unwrap(),
        })
        .unwrap();
        check(u64::from(attach));
    }
    move_span(&s, a, -1);
    check(0);
    move_span(&s, a, 4);
    check(1);
    // An acyclic edge can still violate the declared settlement order.
    let refused = s.act(Change {
        ops: worth_query_decl::BoundedVec::new(vec![
            DocOp::SetSelected {
                row: a,
                selected: Some(b),
            },
            DocOp::RelateDependsOn { from: a, to: b },
        ])
        .unwrap(),
    });
    assert!(refused.is_err());
    check(1);
}

#[test]
fn reopened_spatial_and_range_watches_require_the_selected_writer_and_partition() {
    let calls = Calls::default();
    let disk = RamDisk::new();
    let home = open(&disk, calls.clone());
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let (a, b, readers, _) = readers(&s);
    let [_, _, range, _, spatial, ordered] = readers.as_slice() else {
        unreachable!()
    };
    // Both writers cover the same coordinates with the same key.
    move_span(&s, a, 4);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(s);
    drop(home);
    calls.lock().unwrap().clear();

    let home = open(&disk, calls.clone());
    let s = home.session(who).unwrap();
    let answers = || [*range, *spatial, *ordered].map(|reader| result(&s, reader));
    assert_eq!(answers(), [1, 1, 1]);
    assert!(calls.lock().unwrap().is_empty());
    move_span(&s, b, 12);
    assert_eq!(*calls.lock().unwrap(), [2]);
    assert_eq!(answers(), [1, 1, 1]);

    // A key-only departure must wake just the keyed spatial reader.
    let rekey = |weight| {
        calls.lock().unwrap().clear();
        s.act(Change {
            ops: worth_query_decl::BoundedVec::new(vec![DocOp::SetWeight { row: a, weight }])
                .unwrap(),
        })
        .unwrap();
        assert_eq!(*calls.lock().unwrap(), [1, 7]);
    };
    rekey(2);
    assert_eq!(answers(), [1, 0, 1]);
    rekey(1);
    assert_eq!(answers(), [1, 1, 1]);
    // The other subscriptions must independently survive that checkpoint.
    move_span(&s, a, 12);
    assert_eq!(answers(), [0, 0, 0]);
    move_span(&s, b, 4);
    assert_eq!(answers(), [0, 0, 0]);
    move_span(&s, a, 4);
    assert_eq!(answers(), [1, 1, 1]);
}

#[test]
fn foreign_neighbors_and_predecessor_probes_refuse_the_entire_change() {
    let home = open(&RamDisk::new(), Calls::default());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let (a, _, _, foreign) = readers(&s);
    let before = s.pin().unwrap().commit();
    for selected in [None, Some(a)] {
        let err = s
            .act(Change {
                ops: worth_query_decl::BoundedVec::new(vec![
                    DocOp::SetSelected {
                        row: foreign,
                        selected,
                    },
                    DocOp::RelateDependsOn {
                        from: foreign,
                        to: a,
                    },
                ])
                .unwrap(),
            })
            .err()
            .unwrap();
        crate::suite::fixture::assert_outside_class(&err);
        assert_eq!(s.pin().unwrap().commit(), before);
    }
}
