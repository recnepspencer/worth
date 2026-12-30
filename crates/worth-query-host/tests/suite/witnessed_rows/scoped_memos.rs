//! A witnessed table in a schema must not turn a single edit into a table scan.
use super::*;
use crate::suite::one_job::PersistOnce;
use std::io::Write;
use worth_query_host::Reading;

fn work(n: u64) -> [u64; 2] {
    let disk = RamDisk::new();
    let world = on(&disk, false, &OWNERS);
    let [subject, supplier, _] = world.parts;
    edit(&world.author, |d| {
        for gap in 0..n {
            d.in_scope(OWNERS[0]).insert(Part {
                gap,
                spot: None,
                against: None,
            })?;
        }
        Ok(())
    });
    let reading = Reading::whole_tables(b"part");
    let gap = || {
        world
            .home
            .save::<PartGap>(&world.pin(), reading, |r, _| Ok(r.view(subject)?.gap))
            .unwrap()
    };
    assert_eq!(gap(), 7);
    edit(&world.author, |d| d.set(subject, Part::GAP, 11));
    let changed = allocation_counter::measure(|| assert_eq!(gap(), 11));
    world
        .author
        .act::<Edit, _>(Run::Fresh, subject.id(), None, |d| {
            for gap in 0..n {
                d.insert_witnessed(
                    &gap.to_le_bytes(),
                    Chunk { gap, data: None },
                    &[supplier.id()],
                )?;
            }
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
    let who = world.reader.principal();
    drop(world);
    let home = open(&disk, false);
    let pin = home.session(who).unwrap().pin().unwrap();
    let before = home.diagnostics().reading_stats();
    let recall = allocation_counter::measure(|| {
        let result = home.save::<PartGap>(&pin, reading, |_, _| panic!("recomputed"));
        assert_eq!(result.unwrap(), 11);
    });
    assert!(home.diagnostics().reading_stats().compared > before.compared);
    let costs = [changed.count_total, recall.count_total];
    writeln!(
        std::io::stderr().lock(),
        "rows={n} allocations [edit, cold recall]={costs:?}"
    )
    .unwrap();
    costs
}

#[test]
fn one_edit_and_unrelated_witnessed_inserts_keep_table_validation_bounded() {
    let [small, large] = [50, 1000].map(work);
    for (a, b) in small.into_iter().zip(large) {
        assert!(b <= a * 2, "{small:?} {large:?}");
    }
}
