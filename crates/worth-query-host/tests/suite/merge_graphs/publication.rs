use super::*;
use std::io::Read;
use worth_query_host::{DirectoryMode, ReclaimLimits};
use worth_store::{FaultEffect, FaultPlan, MediaOp};

fn invoice(pin: &PinnedSnapshot<Sales>, order: Subject) -> Vec<u8> {
    let rows = pin.query(Totals { order }).unwrap();
    let id = rows
        .rows()
        .iter()
        .map(|row| row.id().unwrap())
        .find(|&id| !pin.row(id).unwrap().surcharge)
        .unwrap();
    let mut bytes = Vec::new();
    pin.open_blob(id, Total::INVOICE)
        .unwrap()
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

#[test]
fn cancelled_review_keeps_upload_and_directory_reopen_keeps_the_committed_graph() {
    crate::suite::directory_open::in_directory("order-graphs", |path| {
        let state = State::default();
        let open = |mode| build(Home::directory(path, mode, config()), &state);
        let (who, order, names) = {
            let home = open(DirectoryMode::CreateOnly);
            let who = principal(&home, "owner", OWNER);
            let s = home.session(who).unwrap();
            let (order, source, _) = diverge(&s, false);
            let mut writer = s.blobs().writer().unwrap();
            writer.push(b"merged invoice").unwrap();
            state.lock().unwrap().invoice = Some(writer.commit().unwrap());
            let choices = Resolutions::new();
            let before = s.pin().unwrap().commit();
            {
                let review = s.branches().preview_merge(source, &choices).unwrap();
                assert_eq!(
                    invoice(&review.candidate(&s).unwrap().unwrap(), order),
                    b"merged invoice"
                );
            }
            assert_eq!(before, s.pin().unwrap().commit());
            home.checkpoint().unwrap();
            home.storage()
                .reclaim_within_budget(ReclaimLimits::UNBOUNDED)
                .unwrap();
            let review = s.branches().preview_merge(source, &choices).unwrap();
            let names = check(&review.candidate(&s).unwrap().unwrap(), order, 11);
            s.branches()
                .merge_branch(source, &choices, Some(review.digest()), None)
                .unwrap();
            assert_eq!(invoice(&s.pin().unwrap(), order), b"merged invoice");
            (who, order, names)
        };
        let home = open(DirectoryMode::ExistingOnly);
        let s = home.session(who).unwrap();
        assert_eq!(names, check(&s.pin().unwrap(), order, 11));
        assert_eq!(invoice(&s.pin().unwrap(), order), b"merged invoice");
    });
}

#[test]
fn power_loss_on_either_side_of_sync_recovers_one_complete_graph() {
    for (fault, sum) in [(FaultEffect::CrashBefore, 7), (FaultEffect::CrashAfter, 11)] {
        let disk = RamDisk::new();
        let state = State::default();
        let open = |media| build(Home::builder(media, config()), &state);
        let (actor, order, source, old) = {
            let home = open(RamMedia::new(&disk));
            let actor = principal(&home, "clerk", OWNER);
            let s = home.session(actor).unwrap();
            let (order, source, _) = diverge(&s, false);
            (actor, order, source, s.pin().unwrap().commit())
        };
        let opening = open(RamMedia::new(&disk)).media_counters().file_syncs();
        {
            let plan = FaultPlan::crash_at(MediaOp::Sync, opening + 1, fault);
            let home = open(RamMedia::with_faults(&disk, plan));
            let s = home.session(actor).unwrap();
            let choices = Resolutions::new();
            let review = s.branches().preview_merge(source, &choices).unwrap();
            assert!(s
                .branches()
                .merge_branch(source, &choices, Some(review.digest()), None)
                .is_err());
        }
        assert_eq!(disk.crashes(), 1);
        let home = open(RamMedia::new(&disk));
        let s = home.session(actor).unwrap();
        assert_eq!(s.pin().unwrap().commit() == old, sum == 7);
        check(&s.pin().unwrap(), order, sum);
    }
}
