use super::*;
use worth_query_host::SnapshotRead;

fn take(calls: &Calls) -> Vec<u64> {
    let mut made = std::mem::take(&mut *calls.lock().unwrap());
    made.sort_unstable();
    made
}

fn spatial_edits(workers: usize) -> Vec<(Vec<u64>, u64, u64)> {
    let calls = Calls::default();
    let disk = RamDisk::new();
    let home = open(&disk, workers, calls.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let ((track, other, near, far), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let other = d.insert(Track {
                calendar: 1,
                support: 2,
            })?;
            let near = d.insert(marker(track, 10, 0.1))?;
            let far = d.insert(marker(track, 20, 0.7))?;
            Ok((track, other, near, far))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(take(&calls), [10, 20]);
    home.checkpoint().unwrap();
    drop(s);
    drop(home);
    let home = open(&disk, workers, calls.clone());
    let s = home.session(who).unwrap();
    let mut steps = Vec::new();
    let mut check = |expected: &[u64], a, b| {
        let actual = take(&calls);
        let pin = s.pin().unwrap();
        let counts = (
            pin.produced::<Check>(near).unwrap().unwrap(),
            pin.produced::<Check>(far).unwrap().unwrap(),
        );
        assert_eq!(actual, expected);
        assert_eq!(counts, (a, b));
        steps.push((actual, a, b));
    };
    let add = |track, rank, x| {
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(booking(track, rank, 0, 5, x))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
    };
    let move_box = |id, x| {
        s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(id, Booking::AREA, area(x)))
            .and_then(Acted::executed)
            .unwrap()
    };
    let remove = |id| {
        s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(id))
            .and_then(Acted::executed)
            .unwrap()
    };
    add(other, 2, 0.1);
    check(&[], 0, 0);
    let distant = add(track, 1, 200.0);
    check(&[], 0, 0);
    move_box(distant, 400.0);
    check(&[], 0, 0);
    remove(distant);
    check(&[], 0, 0);
    let subject = add(track, 3, 0.4);
    check(&[], 0, 0);
    move_box(subject, 0.11);
    check(&[10], 1, 0);
    move_box(subject, 0.12);
    check(&[], 1, 0);
    move_box(subject, 0.71);
    check(&[10, 20], 0, 1);
    remove(subject);
    check(&[20], 0, 0);
    let late = add(track, 30, 0.1);
    check(&[], 0, 0);
    for (rank, expected, n) in [(4, vec![10], 1), (35, vec![10], 0)] {
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.set(late, Booking::POSITION, rank)
        })
        .and_then(Acted::executed)
        .unwrap();
        check(&expected, n, 0);
    }
    // Move an accepted span beyond a reader while independently editing
    // that reader. The earlier version must never enter its private root.
    let moving = add(track, 7, 0.1);
    check(&[10], 1, 0);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(moving, Booking::POSITION, 38)?;
        d.set(near, Booking::AREA, area(0.11))
    })
    .and_then(Acted::executed)
    .unwrap();
    check(&[10], 0, 0);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(booking(track, 5, 0, 1, 0.12))?;
        d.insert(booking(track, 6, 1, 2, 0.13))
    })
    .and_then(Acted::executed)
    .unwrap();
    check(&[10], 2, 0);
    steps
}

#[test]
fn empty_and_populated_boxes_wake_only_on_exact_membership_changes() {
    assert_eq!(spatial_edits(1), spatial_edits(8));
}

#[test]
fn adjacent_gaps_and_covering_intervals_share_one_wake_per_event() {
    let events = Calls::default();
    let home = open_with_events(&RamDisk::new(), 8, Calls::default(), events.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let ((track, left), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(marker(track, 20, 0.1))?;
            d.insert(booking(track, 12, 12, 15, 0.5))?;
            let left = d.insert(booking(track, 8, 8, 11, 0.5))?;
            Ok((track, left))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(take(&events), [10]);
    let (outside, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(booking(track, 15, 14, 18, 0.5))?;
            d.insert(booking(track, 1, 1, 3, 0.5))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(take(&events).is_empty());
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(outside))
        .and_then(Acted::executed)
        .unwrap();
    assert!(take(&events).is_empty());
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(booking(track, 5, 5, 11, 0.5))?;
        d.insert(booking(track, 9, 9, 13, 0.5))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(take(&events), [10]);
    assert_eq!(answer(&s), [9, 12, 5, 8, 9]);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(left, Booking::END, 9))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(take(&events), [10]);
    assert_eq!(answer(&s), [9, 12, 5, 9]);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(left))
        .and_then(Acted::executed)
        .unwrap();
    assert!(take(&events).is_empty());
}
