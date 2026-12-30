use super::*;
use crate::suite::one_job::PersistOnce;

#[test]
fn causal_inspection_skips_spilled_output_bytes() {
    let disk = RamDisk::new();
    let home: Home<Press> = open(&disk, config());
    let s = session(&home);
    let ids = plates(&s, 5);
    let who = s.principal();
    let pin = s.pin().unwrap();
    for (i, id) in ids.iter().skip(1).enumerate() {
        home.save::<Render>(
            &pin,
            Reading::for_rows(b"large", &[ids[0].id()]).publishes(*id, Plate::SIZE),
            |r, _| {
                let size = r.row(ids[0])?.size;
                Ok(InlineBytes::try_new(vec![
                    (size as u8) + i as u8;
                    256 << 10
                ])?)
            },
        )
        .unwrap();
    }
    drop((s, pin));
    let home: Home<Press> = cold(&disk, home);
    let pin = home.session(who).unwrap().pin().unwrap();
    let before = home.media_counters();
    let budget = worth_query_host::CausalBudget {
        max_depth: 1,
        max_nodes: 1,
    };
    let report = pin.impact(ids[0], Plate::SIZE, budget).unwrap();
    assert!(report.truncated && report.derived.len() == 1);
    assert!(pin
        .why_derived(ids[1], Plate::SIZE, budget)
        .unwrap()
        .is_some());
    let bytes = home.media_counters().since(&before).read_bytes;
    assert!(bytes < 256 << 10, "read {bytes} bytes");
}

#[derive(worth_query_decl::WorthProjection)]
#[worth(of = Plate)]
struct Size {
    size: i64,
}

#[test]
fn causal_whole_table_reading_saves_beyond_the_column_item_limit() {
    let home: Home<Press> = open(&RamDisk::new(), config());
    let s = session(&home);
    let id = plates(&s, 1)[0];
    let pin = s.pin().unwrap();
    let value = home
        .save::<Weigh>(&pin, Reading::whole_tables(b"many"), |r, _| {
            let mut total = 0;
            for batch in 0..129 {
                let ids: Vec<Id> = (0..4096)
                    .map(|i| {
                        EntityRef::new(worth_id::EntityId::new(
                            id.id().table(),
                            batch * 4096 + i,
                            0,
                        ))
                        .unwrap()
                    })
                    .collect();
                for (_, row) in r.project_many::<Size>(&ids)? {
                    total += row.size;
                }
            }
            Ok(total)
        })
        .unwrap();
    assert_eq!(value, 0);
}
