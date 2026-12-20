//! Independent batches land among older targets in key order. Each producer
//! revisits the same sparse inputs across several passes.
use cad_graph_court::{clock, config, peak_bytes_during, SCOPE};
use worth_authz::FieldPolicy;
use worth_home::Home;
use worth_id::{SchemaAspectId, TableId};
use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Schema, MAIN};
use worth_store::{Media, RamDisk, RamMedia};
use worth_value::Value;

const PART: TableId = TableId::new(20);
const TOTAL: SchemaAspectId = SchemaAspectId::new(21);
const PRICE: SchemaAspectId = SchemaAspectId::new(100);

fn schema(passes: u64) -> Schema {
    let total = DerivedDecl::tracked(TOTAL, move |reads, part| {
        let mut sum = 0;
        for _ in 0..passes {
            for id in 100..132 {
                if let Some(values) = reads.get(part, SchemaAspectId::new(id))?
                    && let [Value::UInt(n)] = values.as_ref()
                {
                    sum += n;
                }
            }
        }
        Ok(DerivedOutput::Inline(vec![Value::UInt(sum)]))
    });
    let mut builder = Schema::builder()
        .table(PART)
        .aspect(AspectDecl::field(TOTAL, PART, FieldPolicy::Open))
        .derived(total);
    for id in 100..132 {
        builder = builder.aspect(AspectDecl::field(
            SchemaAspectId::new(id),
            PART,
            FieldPolicy::Open,
        ));
    }
    builder.build().unwrap()
}

fn store_bytes(media: &RamMedia, dir: &str) -> u64 {
    media
        .list(dir)
        .unwrap()
        .into_iter()
        .map(|name| {
            let path = if dir.is_empty() {
                name
            } else {
                format!("{dir}/{name}")
            };
            media
                .stat(&path)
                .unwrap()
                .unwrap_or_else(|| store_bytes(media, &path))
        })
        .sum()
}

#[test]
fn neighbouring_inline_reads_stay_encoded() {
    measure(1);
}

#[test]
fn independent_settlements_bound_store_and_peak_after_reopen() {
    measure(8);
}

fn measure(passes: u64) {
    let disk = RamDisk::new();
    let open = || open_home(&disk, passes);
    let mut parts = Vec::new();
    let mut samples = Vec::new();
    for batch in 1..=10 {
        let home = open();
        let (result, peak) = peak_bytes_during(|| {
            home.act(MAIN, |tx| {
                let mut created = Vec::new();
                for _ in 0..12 {
                    let part = tx.create(PART, batch, SCOPE)?;
                    tx.put(part, PRICE, vec![Value::UInt(batch)])?;
                    created.push(part);
                }
                Ok(created)
            })
        });
        let (created, receipt) = result.unwrap();
        assert_eq!(receipt.derived().evaluated, 12);
        parts.extend(created.into_iter().map(|id| (id, batch)));
        // Replay a birth batch with explicit dependencies before checkpointing.
        let home = if batch == 10 {
            disk.crash();
            drop(home);
            let reopened = open();
            assert_eq!(
                reopened.branch(MAIN).unwrap().head(),
                receipt.commit().unwrap()
            );
            reopened
        } else {
            home
        };
        home.checkpoint().unwrap();
        drop(home);
        disk.crash();
        let media = RamMedia::new(&disk);
        let bytes = store_bytes(&media, "");
        let slots = media.stat("pages/slots.dat").unwrap().unwrap();
        eprintln!("passes={passes} batch={batch} store_bytes={bytes} slots_bytes={slots} peak_bytes={peak}");
        samples.push((bytes, peak));
    }
    check_replay(&disk, passes, parts);
    // Four 4 KiB slots per target including postings, rows and history.
    // Allow tree splits and the extra level above the first batch.
    let (first_bytes, first_peak) = samples[0];
    assert!(
        samples.iter().all(|&(_, peak)| peak <= first_peak * 2),
        "{samples:?}"
    );
    let bytes = samples[9].0;
    assert!(
        bytes <= 120 * 4 * 4096 && bytes <= first_bytes * 15,
        "{samples:?}"
    );
}

fn open_home(disk: &RamDisk, passes: u64) -> Home {
    Home::open(RamMedia::new(disk), schema(passes), config(&clock()))
        .unwrap()
        .0
}

fn check_replay(disk: &RamDisk, passes: u64, parts: Vec<(worth_id::EntityId, u64)>) {
    let open = || open_home(disk, passes);
    let home = open();
    let first = parts[0].0;
    home.act(MAIN, |tx| {
        tx.put(first, SchemaAspectId::new(131), vec![Value::UInt(7)])
    })
    .unwrap();
    disk.crash();
    drop(home);
    let home = open();
    let mut tx = home.begin(MAIN, None).unwrap();
    for (part, batch) in parts {
        let price = batch + if part == first { 7 } else { 0 };
        assert_eq!(
            tx.get(part, TOTAL).unwrap(),
            Some(vec![Value::UInt(price * passes)])
        );
    }
}
