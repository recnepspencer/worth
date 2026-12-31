use super::*;
use worth_query_host::SnapshotRead;

fn answers(s: &Session<Schedule>) -> Vec<Vec<u64>> {
    let pin = s.pin().unwrap();
    let rows = pin.query(Segments).unwrap();
    assert_eq!(pin.query(Markers).unwrap().rows().len(), rows.rows().len());
    rows.rows()
        .iter()
        .map(|row| pin.output::<Event>(row.id().unwrap()).unwrap().unwrap())
        .collect()
}

fn recover(workers: usize) -> Vec<u8> {
    let disk = RamDisk::new();
    let checks = Calls::default();
    let events = Calls::default();
    let open = || schedule(&disk, workers, checks.clone(), events.clone(), true);
    let home = open();
    let (s, track) = start(&home);
    let who = s.principal();
    let initial = answers(&s);
    assert_eq!(initial, [vec![1, 0, 30, 0], vec![1, 10, 0, 0]]);
    assert_eq!(take(&checks), [10, 30]);
    assert_eq!(take(&events), [10, 30]);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let pages = disk.contents("pages/slots.dat").unwrap();
    drop(s);
    drop(home);
    let home = open();
    let s = home.session(who).unwrap();
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.insert(booking(track, 2, 9, 31, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert!(take(&checks).is_empty());
    assert!(take(&events).is_empty());
    assert_eq!(answers(&s), initial);
    s.act(Run::fresh(who, Edit {}), |d, _| {
        d.insert(booking(track, 0, 9, 11, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(take(&checks), [10]);
    assert_eq!(take(&events), [10]);
    let edited = answers(&s);
    assert_eq!(edited, [vec![1, 0, 30, 1], vec![1, 10, 0, 0]]);
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answers(&s), initial);
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answers(&s), edited);
    pages
}

#[test]
fn keyed_events_resolve_inherited_segments_across_reopen_and_rewind() {
    assert!(recover(1) == recover(8));
}

#[test]
fn moving_a_root_across_neighbor_gaps_repositions_all_descendants() {
    let events = Calls::default();
    let disk = RamDisk::new();
    let open = || schedule(&disk, 8, Calls::default(), events.clone(), true);
    let home = open();
    let (s, track) = start(&home);
    let who = s.principal();
    assert_eq!(take(&events), [10, 30]);
    let (later, _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            d.insert(Booking {
                start: 11,
                ..marker(track, 2, 0.1)
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(take(&events), [11, 31]);
    let before = answers(&s);
    assert_eq!(
        before,
        [
            vec![1, 0, 30, 0],
            vec![2, 10, 30, 0],
            vec![1, 10, 0, 0],
            vec![2, 30, 0, 0]
        ]
    );
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(s);
    drop(home);
    let home = open();
    let s = home.session(who).unwrap();
    let move_to = |rank| {
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.set(later, Booking::POSITION, rank)
        })
        .and_then(Acted::executed)
        .unwrap()
    };
    move_to(0);
    assert_eq!(take(&events), [10, 11, 30, 31]);
    assert_eq!(
        answers(&s),
        [
            vec![1, 0, 11, 1],
            vec![0, 0, 31, 0],
            vec![1, 11, 31, 1],
            vec![0, 11, 0, 0]
        ]
    );
    move_to(2);
    assert_eq!(take(&events), [10, 11, 30, 31]);
    assert_eq!(answers(&s), before);
}
