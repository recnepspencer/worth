//! Keep the index fixed when perturbing output routing, and vice versa.

use worth_authz::{Ability, FieldPolicy};
use worth_id::{Derivation, Domain, EntityId, SchemaAspectId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, Error, Extractor, Home, IndexDecl, Schema, MAIN,
};
use worth_store::{Commit, Durability, RamDisk, RamMedia, Store, StoreConfig};
use worth_value::Value;

use super::super::fixture::{
    admit, clock, config, labelled, principal, LABEL, LENGTH, NODE, ROUND, SCOPE, SQUARE,
};
use super::{int, itf, same_as_committed, string};

fn producer(output: SchemaAspectId) -> DerivedDecl {
    DerivedDecl::new(output, &[LABEL], move |_, inputs| {
        let Some([Value::Text(name), Value::Int(rank)]) = inputs[0] else {
            return Ok(DerivedOutput::Absent);
        };
        let value = if output == LENGTH {
            name.len() as i64
        } else {
            rank * 2
        };
        Ok(DerivedOutput::Inline(vec![Value::Int(value)]))
    })
}

fn schema(change: &str) -> Schema {
    let mut builder = Schema::builder().table(NODE).aspect(AspectDecl::fields(
        LABEL,
        NODE,
        &[FieldPolicy::Open; 2],
    ));
    if change == "program" {
        builder = builder.program_name("named");
    }
    for id in [LENGTH, ROUND, SQUARE] {
        builder = builder.aspect(AspectDecl::field(id, NODE, FieldPolicy::Open));
    }
    let outputs: &[_] = match change {
        "swap" => &[ROUND, LENGTH],
        "insert" => &[SQUARE, LENGTH, ROUND],
        _ => &[LENGTH, ROUND],
    };
    for &id in outputs {
        builder = builder.derived(producer(id));
    }
    let first = IndexDecl::Ordered {
        aspect: LABEL,
        field: usize::from(change != "index"),
    };
    let second = IndexDecl::Ordered {
        aspect: ROUND,
        field: 0,
    };
    match change {
        "remove" => builder.index(second),
        "add" => builder
            .index(first)
            .index(second)
            .index(IndexDecl::Arena { aspect: LENGTH }),
        "kind" => builder
            .index(IndexDecl::Multikey { aspect: LABEL })
            .index(second),
        "reorder" => builder.index(second).index(first),
        _ => builder.index(first).index(second),
    }
    .build()
    .unwrap()
}

fn check(home: &Home, id: EntityId, rank: i64) {
    let mut tx = home.begin(MAIN, None).unwrap();
    assert_eq!(tx.get(id, ROUND).unwrap(), Some(vec![Value::Int(rank * 2)]));
    assert_eq!(tx.get(id, LENGTH).unwrap(), Some(vec![Value::Int(4)]));
}

#[test]
fn each_recovery_prefix_binds_the_program_slots_and_producer_ordinals() {
    let disk = RamDisk::new();
    let clock = clock();
    let open = |change| Home::open(RamMedia::new(&disk), schema(change), config(&clock));
    let mut states = Vec::new();
    let mut record = |op: &str, accepted: bool, rows: i64, checkpoint: bool| {
        states.push(vec![
            ("op", string(op)),
            ("accepted", accepted.to_string()),
            ("rows", int(rows)),
            ("checkpoint", checkpoint.to_string()),
        ]);
    };
    record("start", true, 0, false);
    let (mut home, report) = open("open").unwrap();
    assert!(report.created);
    record("open", true, 0, report.from_checkpoint);
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let mut ids = Vec::new();
    for prefix in ["wal", "checkpoint", "suffix"] {
        // Cut again for "suffix" so it starts directly with a mutation.
        if prefix != "wal" {
            home.checkpoint().unwrap();
            record("checkpoint", true, ids.len() as i64, true);
        }
        if prefix != "checkpoint" {
            ids.push(labelled(&home, "name", 7));
            record("write", true, ids.len() as i64, prefix == "suffix");
        }
        drop(home);
        disk.crash();
        for change in [
            "index", "insert", "swap", "program", "remove", "add", "kind", "reorder",
        ] {
            let error = open(change).err();
            let reason = if change == "program" {
                "incompatible program name"
            } else {
                "incompatible index or derived declarations"
            };
            assert_eq!(error, Some(Error::Schema(reason)), "{prefix} {change}");
            if matches!(change, "index" | "insert" | "swap" | "program") {
                record(change, error.is_none(), -1, false);
            }
        }
        let (recovered, report) = open("open").unwrap();
        assert_eq!(report.from_checkpoint, prefix != "wal");
        assert_eq!(report.checkpoint_loads, 0);
        assert_eq!(report.replayed > 0, prefix != "checkpoint");
        for &id in &ids {
            check(&recovered, id, 7);
        }
        let indexed = recovered
            .view(MAIN, reader, None)
            .unwrap()
            .ordered(ROUND, 0, Value::Int(14)..=Value::Int(14))
            .unwrap();
        assert_eq!(indexed.len(), ids.len());
        assert!(ids.iter().all(|id| indexed.contains(id)));
        record("open", true, indexed.len() as i64, report.from_checkpoint);
        home = recovered;
    }
    home.act(MAIN, |tx| {
        tx.put(ids[0], LABEL, vec![Value::text("name"), Value::Int(11)])
    })
    .unwrap();
    check(&home, ids[0], 11);
    check(&home, ids[1], 7);
    let view = home.view(MAIN, reader, None).unwrap();
    assert_eq!(view.ordered(ROUND, 0, Value::Int(22)..).unwrap(), [ids[0]]);
    assert_eq!(view.ordered(ROUND, 0, ..=Value::Int(14)).unwrap(), [ids[1]]);
    same_as_committed(
        "relational/declaration_binding.itf.json",
        include_str!("../../../../../proofs/quint/relational/declaration_binding.itf.json"),
        &itf(&states),
    );
}

#[test]
fn replay_requires_a_binding_at_genesis_and_checks_later_incarnations() {
    let clock = clock();
    let source = RamDisk::new();
    let (home, _) = Home::open(RamMedia::new(&source), schema("swap"), config(&clock)).unwrap();
    labelled(&home, "name", 7);
    let id = home.store().home();
    drop(home);
    let (_, records) = Store::open(RamMedia::new(&source), StoreConfig::new(id)).unwrap();
    let [foreign, mutation] = records.records() else {
        panic!("one open and one write")
    };

    let bare = RamDisk::new();
    let (store, _) = Store::open(RamMedia::new(&bare), StoreConfig::new(id)).unwrap();
    assert!(matches!(
        store
            .commit(mutation.payload(), Durability::StrictFullSync, ())
            .unwrap(),
        Commit::Durable(_)
    ));
    drop(store);
    assert!(matches!(
        Home::open(RamMedia::new(&bare), schema("swap"), config(&clock)),
        Err(Error::Corrupt("WAL mutation before declaration binding"))
    ));

    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        let (home, _) = Home::open(RamMedia::new(&disk), schema("open"), config(&clock)).unwrap();
        if checkpoint {
            home.checkpoint().unwrap();
        }
        assert!(matches!(
            home.store()
                .commit(foreign.payload(), Durability::StrictFullSync, ())
                .unwrap(),
            Commit::Durable(_)
        ));
        drop(home);
        assert!(matches!(
            Home::open(RamMedia::new(&disk), schema("open"), config(&clock)),
            Err(Error::Schema("incompatible index or derived declarations"))
        ));
    }
}

// Graft the installed top body over another checkpoint's links, without
// guessing offsets inside pages. Both homes have the same rows and history.
fn graft_slots(installed: Schema, stored: Schema) -> (Home, EntityId) {
    let reader = principal(1);
    let clock = clock();
    let checkpoint = |schema| {
        let disk = RamDisk::new();
        let (home, _) = Home::open(RamMedia::new(&disk), schema, config(&clock)).unwrap();
        admit(&home, reader, SCOPE, &[Ability::Read]);
        let entity = labelled(&home, "name", 7);
        home.checkpoint().unwrap();
        let id = home.store().home();
        drop(home);
        let (store, recovery) = Store::open(RamMedia::new(&disk), StoreConfig::new(id)).unwrap();
        (disk, entity, store, recovery.roots()[0])
    };
    let (_, _, original, top) = checkpoint(installed.clone());
    let body = original.pages().read(top).unwrap();
    let (disk, entity, store, root) = checkpoint(stored);
    let pages = store.pages();
    let graft = pages.write(&body, &pages.children(root).unwrap()).unwrap();
    store.checkpoint(&[graft], store.last_lsn()).unwrap();
    drop(store);
    let (home, _) = Home::open(RamMedia::new(&disk), installed, config(&clock)).unwrap();
    (home, entity)
}

#[test]
fn a_matching_manifest_does_not_excuse_missing_extra_or_wrong_cold_slots() {
    let reader = principal(1);
    for change in ["remove", "add", "kind"] {
        let (home, entity) = graft_slots(schema("open"), schema(change));
        let view = home.view(MAIN, reader, None).unwrap();
        let expected = if change == "kind" {
            "index slot does not match its declaration"
        } else {
            "index slot count"
        };
        assert!(matches!(
            view.ordered(ROUND, 0, Value::Int(14)..),
            Err(Error::Corrupt(reason)) if reason == expected
        ));
        let result = home.act(MAIN, |tx| {
            tx.put(entity, LABEL, vec![Value::text("name"), Value::Int(9)])
        });
        assert!(matches!(result, Err(Error::Corrupt(reason)) if reason == expected));
    }
}

#[test]
fn empty_sequences_bind_the_same_digest_in_the_incarnation_and_top_page() {
    let unnamed = Derivation::new(Domain::Name).framed(b"program").finish();
    let empty = Derivation::new(Domain::Declarations).u64(0).u64(0).finish();
    let expected = [unnamed, empty].concat();
    let disk = RamDisk::new();
    let schema = Schema::builder().build().unwrap();
    let clock = clock();
    let open = || Home::open(RamMedia::new(&disk), schema.clone(), config(&clock));
    let (home, _) = open().unwrap();
    let id = home.store().home();
    drop(home);
    let inspect = || Store::open(RamMedia::new(&disk), StoreConfig::new(id)).unwrap();
    {
        let (_store, recovery) = inspect();
        let [record] = recovery.records() else {
            panic!("one incarnation")
        };
        assert!(record.payload().ends_with(&expected));
    }
    open().unwrap().0.checkpoint().unwrap();
    let (store, recovery) = inspect();
    assert!(recovery.records().is_empty());
    let body = store.pages().read(recovery.roots()[0]).unwrap();
    assert_eq!(
        body.windows(expected.len())
            .filter(|bytes| *bytes == expected)
            .count(),
        1
    );
}

// An extractor reads the entire row. Field zero stays open even when the
// second field makes the corpus sensitive.
fn text_schema(policy: FieldPolicy) -> Schema {
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(
            LABEL,
            NODE,
            &[FieldPolicy::Open, policy],
        ))
        .index(IndexDecl::Text {
            aspect: LABEL,
            field: 0,
        })
        .extract(LABEL, Extractor::new(|row| Ok(row.fields().to_vec())))
        .build()
        .unwrap()
}

#[test]
fn cold_text_policy_must_match_before_ranking_or_feeding() {
    use FieldPolicy::{Open, Sensitive};
    for (installed, stored) in [
        (Sensitive, Open),
        (Open, Sensitive),
        (Sensitive, Sensitive),
        (Open, Open),
    ] {
        let (home, entity) = graft_slots(text_schema(installed), text_schema(stored));
        let rank = |term| {
            home.view(MAIN, principal(1), None)
                .unwrap()
                .rank(LABEL, &[term], 10)
        };
        let ranked = rank("name");
        let update = home.act(MAIN, |tx| {
            tx.put(entity, LABEL, vec![Value::text("edited"), Value::Int(9)])
        });
        if installed != stored {
            let reason = "index slot does not match its declaration";
            assert!(matches!(ranked, Err(Error::Corrupt(e)) if e == reason));
            assert!(matches!(update, Err(Error::Corrupt(e)) if e == reason));
        } else {
            let visible = usize::from(installed == Open);
            assert_eq!(ranked.unwrap().len(), visible);
            update.unwrap();
            assert_eq!(rank("edited").unwrap().len(), visible);
            assert!(rank("name").unwrap().is_empty());
        }
    }
}

#[test]
fn recovery_refuses_previous_incarnation_layouts_by_fingerprint() {
    use worth_value::{TypeFingerprint, WorthBinaryValue};

    let tag = |version| {
        TypeFingerprint::new("worth.relational.logged_delta", 1)
            .field("clock", i64::FINGERPRINT)
            .field(
                "delta",
                TypeFingerprint::new("worth.relational.root_delta", version),
            )
            .wire_tag()
    };
    let clock = clock();
    let source = RamDisk::new();
    let (home, _) = Home::open(RamMedia::new(&source), schema("open"), config(&clock)).unwrap();
    let id = home.store().home();
    drop(home);
    let (_, recovered) = Store::open(RamMedia::new(&source), StoreConfig::new(id)).unwrap();
    let [record] = recovered.records() else {
        panic!("one incarnation")
    };

    // v8 existed with and without a declaration digest. The declaration
    // branch used a plain v9 tag, while master at 4f1b7bc2d0 nested the
    // commit fingerprint in v9 and still omitted the digest.
    const COUNTER_V9: u64 = 726_621_899_258_659_106;
    // v10 nested the commit fingerprint and bound only the layout.
    const LAYOUT_V10: u64 = 2_497_149_754_475_306_080;
    let mut old = record.payload().to_vec();
    old.drain(old.len() - 64..old.len() - 32); // Remove only the program digest.
    let expected = u64::from_le_bytes(old[..8].try_into().unwrap());
    let bound = old.len();
    let unbound = bound - 32;
    for (found, len) in [
        (tag(8), bound),
        (tag(8), unbound),
        (tag(9), bound),
        (COUNTER_V9, unbound),
        (LAYOUT_V10, bound),
    ] {
        old[..8].copy_from_slice(&found.to_le_bytes());
        let bytes = &old[..len];
        let disk = RamDisk::new();
        let (store, _) = Store::open(RamMedia::new(&disk), StoreConfig::new(id)).unwrap();
        assert!(matches!(
            store.commit(bytes, Durability::StrictFullSync, ()).unwrap(),
            Commit::Durable(_)
        ));
        drop(store);
        assert_eq!(
            Home::open(RamMedia::new(&disk), schema("open"), config(&clock)).err(),
            Some(Error::Value(worth_value::Error::FingerprintMismatch {
                expected,
                found,
            }))
        );
    }
}
