use crate::branch_merge_dx::{in_memory, schema::Edit};

#[test]
fn long_ordinary_mainline_reconciles_before_merge() {
    in_memory(|room| {
        let main = room.main();
        let side = room.cut(main, "delivery");
        for _ in 0..5_000 {
            room.edit(main, "bolt", Edit::Receive(1));
        }
        room.edit(side, "nut", Edit::Receive(7));
        room.merged(main, side);
        assert_eq!(room.on_hand(main, "bolt"), 5_100);
        assert_eq!(room.on_hand(main, "nut"), 107);
    });
}
