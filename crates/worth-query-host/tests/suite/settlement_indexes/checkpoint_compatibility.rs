//! Frozen v14 media with the pre-#1429 index encoding and `CommitMeta` v3.
//! Two bookings emit indexed spans under one track. Adding a marker takes
//! the head past the eight-target inline limit and persists spatial, ordered
//! and interval watches.
use super::*;
use worth_query_host::Media;
use worth_value::{decode_admitted, DecodeBudget};

fn restore(bytes: &[u8]) -> RamDisk {
    let files: Vec<(String, Vec<u8>)> = decode_admitted(bytes, DecodeBudget::STORED).unwrap();
    let disk = RamDisk::new();
    let media = RamMedia::new(&disk);
    for (name, data) in files {
        media.atomic_replace(&name, &data).unwrap();
    }
    disk
}

fn writer(home: &Home<Timetable>) -> Session<Timetable> {
    home.session(home.governance().find_principal(b"writer").unwrap().0)
        .unwrap()
}

fn insert_span(s: &Session<Timetable>) {
    let query = IndexProbe::overlapping(area(0.1)).unwrap();
    let spans = s.pin().unwrap().probe::<Areas>(&query).unwrap();
    assert_eq!(spans.len(), 1);
    let track = spans[0].value(Span::TRACK).unwrap().present().unwrap();
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        d.insert(booking(track, 3, 9, 12, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(s.pin().unwrap().probe::<Areas>(&query).unwrap().len(), 2);
}

#[test]
fn a_cold_owner_directory_accepts_the_first_write() {
    let disk = restore(include_bytes!("owners.v14"));
    let home = open(&disk, 1, Calls::default());
    insert_span(&writer(&home));
}

#[test]
fn cold_probe_subscriptions_wake_and_survive_another_checkpoint() {
    let disk = restore(include_bytes!("watched.v14"));
    let calls = Calls::default();
    {
        let home = open(&disk, 1, calls.clone());
        let s = writer(&home);
        assert_eq!(answer(&s), [1, 2, 1]);
        assert!(calls.lock().unwrap().is_empty());
        insert_span(&s);
        assert_eq!(*calls.lock().unwrap(), [10]);
        assert_eq!(answer(&s), [3, 2, 1, 3]);
        home.checkpoint().unwrap();
    }
    let home = open(&disk, 1, calls.clone());
    assert_eq!(answer(&writer(&home)), [3, 2, 1, 3]);
    assert_eq!(*calls.lock().unwrap(), [10]);
}
