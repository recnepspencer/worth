use super::*;
use worth_query_host::ProduceError;

fn key(name: &'static [u8]) -> Reading<'static> {
    Reading::for_rows(name, &[])
}

#[test]
fn released_typed_descendants_and_resident_hits_survive_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "reader", EDITOR);
    let pin = home.session(who).unwrap().pin().unwrap();
    let (root, child, leaf, warm) = (key(b"root"), key(b"child"), key(b"leaf"), key(b"warm"));
    pin.produce::<Measure>(warm, |_| Ok(2)).unwrap();
    let before = home.media_counters();
    home.try_produce_persisted::<Measure, ()>(&pin, root, |r| {
        let value = r
            .try_produce::<Measure, Error>(child, |c| {
                Ok(c.produce::<Measure, _, _>(leaf, |_| Ok(3))?
                    + c.produce::<Measure, _, _>(warm, |_| panic!("warm"))?)
            })
            .unwrap();
        assert_eq!(home.memo_stats().unwrap().resident, 1);
        assert_eq!(home.media_counters().since(&before).writes, 0);
        Ok(value + 1)
    })
    .unwrap();
    drop(pin);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let pin = home.session(who).unwrap().pin().unwrap();
    for (reading, expected) in [(leaf, 3), (child, 5), (root, 6), (warm, 2)] {
        assert_eq!(
            pin.produce::<Measure>(reading, |_| panic!("lost persisted reading"))
                .unwrap(),
            expected
        );
    }
}

#[test]
fn a_handled_typed_refusal_discards_its_successful_descendants() {
    let home = open(&RamDisk::new());
    let pin = home
        .session(principal(&home, "reader", EDITOR))
        .unwrap()
        .pin()
        .unwrap();
    let before = home.media_counters();
    let answer = home.try_produce_persisted::<Measure, ()>(&pin, key(b"root"), |r| {
        let failed = r.try_produce::<Measure, _>(key(b"inner"), |c| {
            c.try_produce::<Measure, ()>(key(b"leaf"), |_| Ok(9))
                .unwrap();
            Err("invalid")
        });
        assert!(matches!(failed, Err(ProduceError::Callback("invalid"))));
        Ok(0)
    });
    assert_eq!(answer.unwrap(), 0);
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    assert_eq!(home.media_counters().since(&before).writes, 0);
}
