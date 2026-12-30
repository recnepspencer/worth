use super::*;
use crate::suite::fixture::TurnedDown;
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_host::Demanded;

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
    pin.ask_once::<Measure>(warm, |_, _| Ok(2)).unwrap();
    let before = home.media_counters();
    home.persist::<Appraise>(&pin, root, |r, _| {
        let value = r
            .produce::<Appraise>(child, |c, _| {
                let leaf = c.produce::<Measure>(leaf, |_, _| Ok(3));
                let warm = c.produce::<Measure>(warm, |_, _| panic!("warm"));
                Ok(leaf.map_err(Demanded::widen)? + warm.map_err(Demanded::widen)?)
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
    for (reading, expected) in [(leaf, 3), (warm, 2)] {
        let kept = pin.ask_once::<Measure>(reading, |_, _| panic!("lost persisted reading"));
        assert_eq!(kept.unwrap(), expected);
    }
    for (reading, expected) in [(child, 5), (root, 6)] {
        let kept = pin.demand::<Appraise>(reading, |_, _| panic!("lost persisted reading"));
        assert_eq!(kept.unwrap(), expected);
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
    let answer = home.persist::<Appraise>(&pin, key(b"root"), |r, _| {
        let failed = r.produce::<Appraise>(key(b"inner"), |c, _| {
            c.produce::<Measure>(key(b"leaf"), |_, _| Ok(9)).unwrap();
            Err(Demanded::Refused(TurnedDown::Because { code: 1 }))
        });
        assert!(matches!(
            failed,
            Err(Demanded::Refused(TurnedDown::Because { code: 1 }))
        ));
        Ok(0)
    });
    assert_eq!(answer.unwrap(), 0);
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    assert_eq!(home.media_counters().since(&before).writes, 0);
}
