//! 703 directory/input pairs emit 7,227 children. Each child contributes
//! a bundle, directory, ownership and source entry. Six outputs per child,
//! a seventh on 353 of them and 703 parent writers settle 44,418 targets.
//! All births go through the production mint in the same disclosure scope.
use super::fixture::{admit, clock, open, principal, SCOPE};
use std::collections::BTreeSet;
use std::io::Write;
use worth_authz::{Ability, FieldPolicy};
use worth_id::{HomeId, SchemaAspectId, TableId};
use worth_relational::{read_body, AspectDecl, DerivedDecl, DerivedOutput, Pages, Schema, MAIN};
use worth_store::{Media, PageRef, PagedNodeStore, RamDisk, RamMedia, Store, StoreConfig};
use worth_value::Value;

fn schema() -> Schema {
    let parent = TableId::new(100);
    let input = SchemaAspectId::new(100);
    let output = SchemaAspectId::new(101);
    let emit = DerivedDecl::tracked(output, move |r, id| {
        let fields = r.get(id, input)?.unwrap();
        let [Value::Int(n)] = fields.as_ref() else {
            panic!()
        };
        let n = *n;
        for k in 0u8..10 + u8::from(n % 1000 < 197) {
            let base = if k == 0 && n % 1000 < 353 { 300 } else { 200 };
            r.emit(
                TableId::new(base),
                worth_value::InlineBytes::try_new(vec![k]).unwrap(),
                vec![(
                    SchemaAspectId::new(base),
                    vec![Value::Int(n * 16 + i64::from(k))],
                )],
            )?;
        }
        Ok(DerivedOutput::Inline(vec![Value::Int(n + 1)]))
    })
    .emits(TableId::new(200))
    .emits(TableId::new(300));
    let mut builder = Schema::builder()
        .table(parent)
        .aspect(AspectDecl::field(input, parent, FieldPolicy::Open))
        .aspect(AspectDecl::field(output, parent, FieldPolicy::Open))
        .derived(emit);
    for (base, count) in [(200, 6), (300, 7)] {
        let table = TableId::new(base);
        let input = SchemaAspectId::new(base);
        builder =
            builder
                .table(table)
                .aspect(AspectDecl::fields(input, table, &[FieldPolicy::Open]));
        for i in 1..=count {
            let output = SchemaAspectId::new(base + i);
            builder = builder
                .aspect(AspectDecl::fields(output, table, &[FieldPolicy::Open]))
                .derived(DerivedDecl::new(output, &[input], move |_, values| {
                    let Some([Value::Int(n)]) = values[0] else {
                        return Ok(DerivedOutput::Absent);
                    };
                    if i <= 2 {
                        Ok(DerivedOutput::Inline(vec![Value::Int(n + i64::from(i))]))
                    } else {
                        Ok(DerivedOutput::Absent)
                    }
                }));
        }
    }
    builder.build().unwrap()
}

fn sizes(
    store: &PagedNodeStore,
    roots: &[PageRef],
    seen: &mut BTreeSet<PageRef>,
) -> (usize, usize) {
    let start = seen.len();
    let mut pending = roots.to_vec();
    let mut payload = 0;
    while let Some(page) = pending.pop() {
        if seen.insert(page) {
            payload += store.read(page).unwrap().len();
            pending.extend(store.children(page).unwrap());
        }
    }
    (seen.len() - start, payload)
}

fn inspect(disk: &RamDisk, bytes: u64, batch: usize, report: &mut impl Write) {
    let (store, recovery) = Store::open(
        RamMedia::new(disk),
        StoreConfig::new(HomeId::from_bytes([9; 16])),
    )
    .unwrap();
    let pages = store.pages();
    let reader = Pages::inspection(pages.clone(), u64::MAX, None);
    let (_, links) = read_body(&reader, recovery.roots()[0]).unwrap();
    let mut seen = BTreeSet::new();
    // This schema has one head, no watches or secondary indexes, and
    // one ordinal leaf for genesis and the 25 commits. Count live roots
    // first so shared pages never appear in historical-only capacity.
    let (heads, rest) = links.split_last_chunk::<3>().unwrap();
    let reverse = sizes(pages, &rest[..1], &mut seen);
    let owners = sizes(pages, &rest[1..2], &mut seen);
    let targets = sizes(pages, &rest[2..], &mut seen);
    let (_, commits) = read_body(&reader, *heads.last().unwrap()).unwrap();
    let commits = &commits[1..];
    let width = commits.len() / batch;
    assert!(width == 2 || width == 3);
    assert_eq!(commits.len(), width * batch);
    let live = sizes(pages, commits.last_chunk::<1>().unwrap(), &mut seen);
    let by_column = |i| {
        commits
            .iter()
            .skip(i)
            .step_by(width)
            .copied()
            .collect::<Vec<_>>()
    };
    let historical = sizes(pages, &by_column(width - 1), &mut seen);
    let log = sizes(pages, &by_column(0), &mut seen);
    let delta = if width == 3 {
        sizes(pages, &by_column(1), &mut seen)
    } else {
        (0, 0)
    };
    let reused = seen.iter().filter(|r| r.generation() > 1).count();
    let other = sizes(pages, recovery.roots(), &mut seen);
    let outside = bytes.div_ceil(4096) * 4096 - seen.len() as u64 * 4096;
    writeln!(report, "reverse={reverse:?} owners={owners:?} targets={targets:?} live={live:?} historical={historical:?} log={log:?} delta={delta:?} other={other:?} reused={reused} outside={outside}").unwrap();
    if batch == 25 {
        assert!(
            historical.0 < live.0 / 10,
            "old leaves copied for fresh entities"
        );
        assert!(
            reverse.0 + owners.0 + targets.0 < live.0 * 3,
            "settlement amplification"
        );
        assert!(
            outside < 4 * 1024 * 1024 && reused > 0,
            "unreachable slots must be reused"
        );
    }
}

#[test]
#[ignore = "release storage court, 1.1 million settled targets"]
fn distinct_appends_keep_checkpoint_growth_bounded() {
    let disk = RamDisk::new();
    let mut home = open(&disk, schema(), &clock());
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let mut history = Vec::new();
    let mut report = std::io::stdout().lock();
    let mut previous = 0;
    let mut growth = Vec::new();
    for batch in 1..=25 {
        let (entities, receipt) = home
            .act(MAIN, |tx| {
                let mut entities = Vec::new();
                for j in 0..703 {
                    let base = 100;
                    let id = tx.create(TableId::new(base), 0, SCOPE)?;
                    tx.put(
                        id,
                        SchemaAspectId::new(base),
                        vec![Value::Int(batch * 1000 + j)],
                    )?;
                    entities.push(id);
                }
                Ok(entities)
            })
            .unwrap();
        assert_eq!(receipt.derived().evaluated, 44418);
        history.push((receipt.commit().unwrap(), entities));
        home.checkpoint().unwrap();
        let bytes = RamMedia::new(&disk)
            .stat("pages/slots.dat")
            .unwrap()
            .unwrap();
        writeln!(
            report,
            "commit={batch} bytes={bytes} growth={}",
            bytes - previous
        )
        .unwrap();
        growth.push(bytes - previous);
        previous = bytes;
        if batch == 1 || batch % 5 == 0 {
            drop(home);
            disk.crash();
            inspect(&disk, bytes, batch as usize, &mut report);
            home = open(&disk, schema(), &clock());
        }
    }
    for n in [1, 12, 25] {
        let view = home.view(MAIN, reader, Some(history[n - 1].0)).unwrap();
        check_children(&view, n);
        for (b, (_, entities)) in history.iter().enumerate() {
            for (j, &id) in entities.iter().enumerate() {
                let value = ((b + 1) * 1000 + j) as i64;
                assert_eq!(field(&view, id, 100), (b < n).then_some(value));
                assert_eq!(field(&view, id, 101), (b < n).then_some(value + 1));
            }
        }
    }
    // Allow tree-height changes, boundary splits and a checkpoint in flight.
    assert!(previous < 650_000_000);
    assert!(growth.iter().all(|&g| g < growth[0] * 3 / 2), "{growth:?}");
}

fn field(view: &worth_relational::ReadView, id: worth_id::EntityId, aspect: u32) -> Option<i64> {
    view.get(id, SchemaAspectId::new(aspect))
        .unwrap()
        .map(|row| {
            let Some(Value::Int(n)) = row.field(0).unwrap().value() else {
                panic!("expected an integer")
            };
            *n
        })
}

fn check_children(view: &worth_relational::ReadView, n: usize) {
    for (base, count) in [(200, 6), (300, 7)] {
        let mut expected = BTreeSet::new();
        for batch in 1..=n {
            for j in 0..703 {
                for k in 0..10 + usize::from(j < 197) {
                    if (k == 0 && j < 353) == (base == 300) {
                        expected.insert(((batch * 1000 + j) * 16 + k) as i64);
                    }
                }
            }
        }
        for id in view.entities(TableId::new(base), None).unwrap() {
            let value = field(view, id, base).unwrap();
            assert!(expected.remove(&value));
            for i in 1..=count {
                assert_eq!(
                    field(view, id, base + i),
                    (i <= 2).then_some(value + i64::from(i))
                );
            }
        }
        assert!(expected.is_empty());
    }
}

#[test]
fn moving_one_cold_reader_preserves_its_siblings_across_replay_and_undo() {
    let table = TableId::new(10);
    let [a, b, switch] = [1, 2, 3].map(SchemaAspectId::new);
    let build = || {
        let mut schema = Schema::builder().table(table);
        for i in 1..=69 {
            schema = schema.aspect(AspectDecl::field(
                SchemaAspectId::new(i),
                table,
                FieldPolicy::Open,
            ));
        }
        for i in 4..=69 {
            schema = schema.derived(DerivedDecl::tracked(
                SchemaAspectId::new(i),
                move |r, id| {
                    let key = if i == 5 && r.get(id, switch)?.is_some() {
                        b
                    } else {
                        a
                    };
                    Ok(DerivedOutput::Inline(r.get(id, key)?.unwrap().to_vec()))
                },
            ));
        }
        schema.build().unwrap()
    };
    let disk = RamDisk::new();
    let home = open(&disk, build(), &clock());
    let (id, _) = home
        .act(MAIN, |tx| {
            let id = tx.create(table, 0, SCOPE)?;
            tx.put(id, a, vec![Value::Int(1)])?;
            tx.put(id, b, vec![Value::Int(2)])?;
            Ok(id)
        })
        .unwrap();
    home.checkpoint().unwrap();
    home.act(MAIN, |tx| tx.put(id, switch, vec![Value::Int(1)]))
        .unwrap();
    drop(home);
    disk.crash();
    let home = open(&disk, build(), &clock());
    home.checkpoint().unwrap();
    let (_, receipt) = home
        .act(MAIN, |tx| tx.put(id, a, vec![Value::Int(3)]))
        .unwrap();
    assert_eq!(receipt.derived().evaluated, 65);
    let mut tx = home.begin(MAIN, None).unwrap();
    for i in 4..=69 {
        assert_eq!(
            tx.get(id, SchemaAspectId::new(i)).unwrap(),
            Some(vec![Value::Int(if i == 5 { 2 } else { 3 })])
        );
    }
    drop(tx);
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    home.checkpoint().unwrap();
    let (_, receipt) = home
        .act(MAIN, |tx| tx.put(id, a, vec![Value::Int(4)]))
        .unwrap();
    assert_eq!(receipt.derived().evaluated, 66);
}
