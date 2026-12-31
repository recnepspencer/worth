use super::*;
use worth_query_ops::PinnedSnapshotOpsExt;

#[test]
fn causal_inspection_skips_spilled_output_bytes() {
    let disk = RamDisk::new();
    let home: Home<Press> = open(&disk, config());
    let s = session(&home);
    let ids = plates(&s, 5);
    let who = s.principal();
    let pin = s.pin().unwrap();
    for (i, id) in ids.iter().skip(1).enumerate() {
        let asked = Engraving {
            shown_on: *id,
            from: ids[0],
            nth: i as u8,
        };
        home.save::<Engrave>(&pin, asked).unwrap();
    }
    drop((s, pin));
    let home: Home<Press> = cold(&disk, home);
    let pin = home.session(who).unwrap().pin().unwrap();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    let budget = worth_query_ops::CausalBudget {
        max_depth: 1,
        max_nodes: 1,
    };
    let report = pin.impact(ids[0], Plate::SIZE, budget).unwrap();
    assert!(report.truncated && report.derived.len() == 1);
    assert!(pin
        .why_derived(ids[1], Plate::SIZE, budget)
        .unwrap()
        .is_some());
    let bytes = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&before)
        .read_bytes;
    assert!(bytes < 256 << 10, "read {bytes} bytes");
}

#[test]
fn causal_whole_table_reading_saves_beyond_the_column_item_limit() {
    let home: Home<Press> = open(&RamDisk::new(), config());
    let s = session(&home);
    let id = plates(&s, 1)[0];
    let pin = s.pin().unwrap();
    let asked = Totalling {
        shown_on: id,
        of: Plates::Slots(id, 129 * 4096),
    };
    let value = home.save::<Total>(&pin, asked).unwrap();
    assert_eq!(value, 0);
}
