use super::*;
use worth_query_host::facade::primary_graph::{BackpressurePosture, DeliveryCoalescing};

#[test]
fn a_checkpoint_reads_the_first_parent_delta_through_merge_and_fast_forward() {
    on_each_medium("checkpointed-merge", |room| {
        let main = room.main();
        let side = room.cut(main, "side");
        room.edit(main, "bolt", Edit::Receive(7));
        let checkpoint = room
            .session()
            .branches()
            .open_change_stream(main, None)
            .unwrap()
            .checkpoint();
        room.edit(side, "bolt", Edit::Receive(13));
        let side_checkpoint = room
            .session()
            .branches()
            .open_change_stream(side, None)
            .unwrap()
            .checkpoint();
        room.merged(main, side);
        let merge_checkpoint = {
            let session = room.session();
            let branches = session.branches();
            let page = branches
                .open_change_stream(main, Some(&checkpoint))
                .unwrap();
            assert_eq!(
                page.commits().len(),
                1,
                "the incoming commit is represented by the merge"
            );
            assert!(matches!(
                branches.open_change_stream(main, Some(&side_checkpoint)),
                Err(BranchDenial::ChangeStream(worth_query_host::facade::branches::WorthQueryChangeStreamDenial::CheckpointUnavailable))
            ));
            assert!(matches!(
                room.session_of("counsel")
                    .branches()
                    .open_change_stream(main, Some(&checkpoint)),
                Err(BranchDenial::AbilityDenied(
                    worth_query_host::facade::branches::BranchAbility::ReadBranches
                ))
            ));
            page.checkpoint()
        };
        let next = room.cut(main, "forward");
        room.edit(next, "bolt", Edit::Receive(3));
        {
            let session = room.session();
            let branches = session.branches();
            let at = branches.observe(next).unwrap().revision();
            assert_eq!(branches.fast_forward(next, at).unwrap(), main);
        }
        let room = room.reopened();
        let session = room.session();
        let branches = session.branches();
        let main = session.branch();
        let all = branches
            .open_change_stream(main, Some(&checkpoint))
            .unwrap();
        let suffix = branches
            .open_change_stream(main, Some(&merge_checkpoint))
            .unwrap();
        assert_eq!(all.commits().len(), 2);
        assert_eq!(suffix.commits().len(), 1);
        assert_eq!(all.commits().last(), suffix.commits().next());
        assert_eq!(
            branches
                .open_change_stream(main, Some(&all.checkpoint()))
                .unwrap()
                .commits()
                .len(),
            0
        );
        assert_eq!(room.on_hand(main, "bolt"), 123);
    });
}

#[test]
fn coalesced_live_read_delivers_the_merged_result_once_from_its_prior_checkpoint() {
    on_each_medium("live-merge", |room| {
        let main = room.main();
        let side = room.cut(main, "side");
        let session = room.session().with_live_delivery(
            DeliveryCoalescing::KeepLatest,
            BackpressurePosture::OverflowMarker,
        );
        let mut live = session
            .subscribe(ReadItem {
                sku: "bolt".to_owned(),
            })
            .unwrap();
        assert_eq!(live.current().unwrap()[0].on_hand, 100);
        room.edit(main, "bolt", Edit::Receive(7));
        assert_eq!(live.refresh(&session).unwrap().unwrap()[0].on_hand, 107);
        let checkpoint = live.acknowledged_resume_basis().unwrap();

        room.edit(side, "bolt", Edit::Receive(13));
        assert!(live.refresh(&session).unwrap().is_none());
        assert_eq!(live.acknowledged_resume_basis(), Some(checkpoint));
        room.merged(main, side);
        // Coalesce the merge with a later commit whose footprint is disjoint.
        room.edit(main, "nut", Edit::Receive(2));
        assert_eq!(live.refresh(&session).unwrap().unwrap()[0].on_hand, 120);
        let merged = live.acknowledged_resume_basis().unwrap();
        assert!(merged.position > checkpoint.position);
        assert!(live.refresh(&session).unwrap().is_none());
        assert_eq!(live.acknowledged_resume_basis(), Some(merged));
        live.close().unwrap();
    });
}
