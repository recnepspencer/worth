//! A witnessed table in a schema must not turn a single edit into a table scan.
use super::*;
use crate::suite::one_job::{runs, SaveOnce};
use std::io::Write;
use worth_query_ops::OpsDraftAdvancedExt;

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
    let gap = || world.home.save::<PartGap>(&world.pin(), subject).unwrap();
    assert_eq!(gap(), 7);
    edit(&world.author, |d| d.set(subject, Part::GAP, 11));
    let changed = allocation_counter::measure(|| assert_eq!(gap(), 11));
    world
        .author
        .act(Run::fresh(subject, Edit {}), |d, _| {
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
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    let recall = allocation_counter::measure(|| {
        let saved = || home.save::<PartGap>(&pin, subject).unwrap();
        assert_eq!(runs::<_, PartGap, _>(&home, &pin, saved), (11, 0));
    });
    assert!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .compared
            > before.compared
    );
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
