use super::*;

fn readers(s: &Session<Documents>) -> (Step, Step, Vec<Step>, Step) {
    s.act(Run::fresh(s.principal(), Change {}), |d, _| {
        let document = d.insert(Document { edition: 1 })?;
        let other = d.insert(Document { edition: 2 })?;
        let author = |position, start| Edit {
            document,
            position,
            input: 0,
            occurrence: position,
            weight: 1,
            start,
            selected: None,
        };
        let a = d.insert(author(1, 12))?;
        let b = d.insert(author(2, 4))?;
        let mut readers = Vec::new();
        for input in 1..=6 {
            let child = d.insert(Edit {
                input,
                selected: Some(a),
                ..author(2 + input, -1)
            })?;
            d.relate::<DependsOn>(child, a)?;
            readers.push(child);
        }
        let foreign = d.insert(Edit {
            document: other,
            input: 1,
            selected: Some(a),
            ..author(9, -1)
        })?;
        d.relate::<DependsOn>(foreign, a)?;
        Ok((a, b, readers, foreign))
    })
    .and_then(Acted::executed)
    .unwrap()
    .0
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
        s.act(Run::fresh(who, Change {}), |d, _| {
            for &reader in &readers {
                if attach {
                    d.relate::<DependsOn>(reader, a)?;
                } else {
                    d.unrelate::<DependsOn>(reader, a)?;
                }
            }
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
        check(u64::from(attach));
    }
    move_span(&s, a, -1);
    check(0);
    move_span(&s, a, 4);
    check(1);
    // An acyclic edge can still violate the declared settlement order.
    let refused = s
        .act(Run::fresh(who, Change {}), |d, _| {
            d.set(a, Edit::SELECTED, Some(b))?;
            d.relate::<DependsOn>(a, b)
        })
        .and_then(Acted::executed);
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
        s.act(Run::fresh(who, Change {}), |d, _| {
            d.set(a, Edit::WEIGHT, weight)
        })
        .and_then(Acted::executed)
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
