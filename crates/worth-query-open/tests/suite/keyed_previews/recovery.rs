//! A publication interrupted anywhere recovers with its commit and its
//! receipt together, or with neither.

use worth_query_host::{Acted, PreparedPreview, SnapshotRead};
use worth_query_open::RamMedia;
use worth_store::{FaultEffect, FaultPlan};

use super::{keyed, prepare, replayed, stage, world, World};
use crate::suite::preview_publish::{open_media, open_ram};

#[test]
fn a_crash_at_any_media_step_keeps_the_commit_and_its_receipt_together() {
    let mut landed_interrupted = 0;
    for effect in [
        FaultEffect::CrashBefore,
        FaultEffect::CrashAfter,
        FaultEffect::TornWrite { keep: 9 },
    ] {
        let mut lost = 0;
        for step in 1.. {
            let World {
                disk,
                calls,
                home,
                who,
                ..
            } = world();
            home.close().unwrap();
            drop(home);
            let plan = FaultPlan::crash_at_step(step, effect);
            let media = RamMedia::with_faults(&disk, plan);
            let home = match open_media(media, calls.clone()) {
                Ok(home) => home,
                // It crashed before there was a run to publish.
                Err(_) if disk.crashes() > 0 => continue,
                Err(error) => panic!("step {step} {effect:?} never opened: {error:?}"),
            };
            let session = home.session(who).unwrap();
            // A cold home reads its pages as the draft settles.
            let Ok(PreparedPreview::Settled((), staged)) = prepare(&session, keyed(1), 17) else {
                assert!(disk.crashes() > 0, "step {step} {effect:?} never staged");
                continue;
            };
            let part = *staged.written();
            let told = session.publish_preview(staged);
            let finished = disk.crashes() == 0;
            drop((session, home));
            disk.crash();

            let home = open_ram(&disk, calls);
            let session = home.session(who).unwrap();
            let exists = session.pin().unwrap().exists(part).unwrap();
            match &told {
                Ok(Acted::Executed(..)) => assert!(exists, "step {step} {effect:?} lost a commit"),
                Ok(Acted::Indeterminate(_) | Acted::Withheld) => {}
                Err(error) => assert!(!exists, "step {step} {effect:?} landed {error:?}"),
                other => panic!("step {step} {effect:?}: {other:?}"),
            }
            if exists {
                landed_interrupted += usize::from(!finished);
                let stamp = replayed(&session, keyed(1), 17);
                if let Ok(Acted::Executed(_, committed)) = told {
                    assert_eq!(stamp, committed.stamp());
                }
            } else {
                lost += 1;
                let retry = session.publish_preview(stage(&session, keyed(1), 17));
                let (_, committed) = retry.and_then(Acted::executed).unwrap();
                assert_eq!(replayed(&session, keyed(1), 17), committed.stamp());
            }
            if finished {
                break;
            }
        }
        assert!(lost > 0, "{effect:?} never interrupted the publication");
    }
    assert!(landed_interrupted > 0, "no crash fell after the commit");
}
