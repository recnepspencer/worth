use super::*;

fn readers(s: &Session<Documents>) -> (Step, Step, Vec<Step>, Step) {
    s.act::<Change, _>(Run::Fresh, s.principal(), None, |d| {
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
        for input in 1..=4 {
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
            ..author(7, -1)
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
    assert!(!calls.lock().unwrap().iter().any(|&p| p == 2 || p == 7));
    calls.lock().unwrap().clear();
    move_span(&s, b, 12);
    check(1);
    assert_eq!(*calls.lock().unwrap(), [2]);
    for attach in [false, true] {
        s.act::<Change, _>(Run::Fresh, who, None, |d| {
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
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            d.set(a, Edit::SELECTED, Some(b))?;
            d.relate::<DependsOn>(a, b)
        })
        .and_then(Acted::executed);
    assert!(refused.is_err());
    check(1);
}
