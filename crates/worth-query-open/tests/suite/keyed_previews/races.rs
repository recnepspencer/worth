//! Runs racing for one key, or for one head under different keys: each key
//! commits at most once, and a lost race loses neither run.

use std::sync::Barrier;

use worth_query_host::{Acted, PreparedPreview};

use super::{insert, keyed, prepare, replayed, stage, world, Part, World};
use crate::suite::preview_publish::open_ram;

#[test]
fn a_staged_run_holds_its_key_until_it_is_published_or_dropped() {
    let w = world();
    let (session, peer) = (w.session(), w.session());
    let staged = stage(&session, keyed(1), 17);
    for _ in 0..2 {
        let prepared = prepare(&peer, keyed(1), 17).unwrap();
        assert!(matches!(
            prepared,
            PreparedPreview::Answered(Acted::InFlight)
        ));
        assert!(matches!(
            insert(&peer, keyed(1), 17).unwrap(),
            Acted::InFlight
        ));
    }
    assert_eq!(w.settled(), 1, "a contender ran");
    // Another key is not held.
    drop(stage(&peer, keyed(2), 18));
    let (_, committed) = session
        .publish_preview(staged)
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(replayed(&peer, keyed(1), 17), committed.stamp());
}

#[test]
fn writers_racing_one_key_at_both_doors_commit_it_once_and_agree_on_its_receipt() {
    const WRITERS: usize = 6;
    let w = world();
    let start = Barrier::new(WRITERS);
    let told: Vec<_> = std::thread::scope(|scope| {
        let run = |writer: usize| {
            let (session, start) = (w.session(), &start);
            scope.spawn(move || {
                start.wait();
                loop {
                    let acted = if writer.is_multiple_of(2) {
                        insert(&session, keyed(1), 17)
                    } else {
                        match prepare(&session, keyed(1), 17).unwrap() {
                            PreparedPreview::Settled((), staged) => session.publish_preview(staged),
                            PreparedPreview::Answered(acted) => Ok(acted),
                        }
                    };
                    match acted {
                        Ok(Acted::InFlight) => std::thread::yield_now(),
                        Ok(Acted::Executed(part, committed)) => {
                            return (Some(part), committed.stamp())
                        }
                        Ok(Acted::Replayed { stamp, .. }) => return (None, stamp),
                        other => panic!("one key's race refused: {other:?}"),
                    }
                }
            })
        };
        let writers: Vec<_> = (0..WRITERS).map(run).collect();
        writers.into_iter().map(|w| w.join().unwrap()).collect()
    });
    let executed: Vec<Part> = told.iter().filter_map(|(part, _)| *part).collect();
    assert_eq!(executed.len(), 1, "{told:?}");
    assert!(told.iter().all(|(_, stamp)| *stamp == told[0].1));
    assert_eq!(w.settled(), 1, "one key settled more than once");
}

#[test]
fn different_keys_racing_one_head_land_one_and_refuse_the_other_unused() {
    for round in 0..8 {
        let w = world();
        let sessions = [w.session(), w.session()];
        let staged = [1, 2].map(|key| stage(&sessions[0], keyed(key), i64::from(key)));
        let start = Barrier::new(2);
        let told = std::thread::scope(|scope| {
            let writers = staged.map(|staged| {
                let (session, start) = (w.session(), &start);
                scope.spawn(move || {
                    start.wait();
                    session.publish_preview(staged)
                })
            });
            writers.map(|writer| writer.join().unwrap())
        });
        let mut stamps = [None; 2];
        for (won, stamp) in told.iter().zip(&mut stamps) {
            match won {
                Ok(Acted::Executed(_, committed)) => *stamp = Some(committed.stamp()),
                Err(__e) if __e.code() == "REL_HEAD_MOVED" => {}
                other => panic!("round {round}: {other:?}"),
            }
        }
        assert_eq!(stamps.iter().flatten().count(), 1, "round {round}");
        for (key, stamp) in [1, 2].into_iter().zip(&mut stamps) {
            if stamp.is_none() {
                let retry = stage(&sessions[1], keyed(key), i64::from(key));
                let landed = sessions[1].publish_preview(retry);
                *stamp = Some(landed.and_then(Acted::executed).unwrap().1.stamp());
            }
        }
        let World {
            disk,
            calls,
            home,
            who,
            ..
        } = w;
        drop((sessions, home));
        disk.crash();
        let home = open_ram(&disk, calls);
        let session = home.session(who).unwrap();
        for (key, stamp) in [1, 2].into_iter().zip(stamps) {
            assert_eq!(Some(replayed(&session, keyed(key), i64::from(key))), stamp);
        }
    }
}
