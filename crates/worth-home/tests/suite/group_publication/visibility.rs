//! Force metadata and speculative operations into the interval between
//! assignment of a strict record and its coverage.
use super::*;
use crate::suite::{effect_ledger, fixture::on};
use worth_home::{DeleteNote, ForkNote, HomeRecord};
use worth_relational::{DriverOutcome, DurabilityPolicy, EffectState};

fn setup() -> (Home, Arc<GatedMedia>, Arc<Gate>) {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::WalSync, &gate);
    let home = Home::open_shared(media.clone(), schema(), config(&clock()))
        .unwrap()
        .0;
    (home, media, gate)
}

#[test]
fn a_sparse_step_grants_neither_strict_prefix_nor_provider_authority() {
    for fail in [true, false] {
        let (home, media, gate) = setup();
        let effect = effect_ledger::enqueue(&home, 701);
        let memory = home
            .fork(MAIN, DurabilityPolicy::MemoryOnly, ForkNote::None)
            .unwrap();
        let provider = Arc::new(effect_ledger::provider(DriverOutcome::Completed));
        gate.arm();
        let (owner, driver) = (home.clone(), provider.clone());
        let mut driving = spawn(move || owner.drive_effects(&*driver, 1));
        gate.await_parked();
        let assigned = home.last_lsn().get();
        let node = on(&home, memory, "sparse");
        assert_eq!(home.last_lsn().get(), assigned + 1);
        assert!(home.begin(memory, None).unwrap().exists(node).unwrap());
        assert_eq!(home.unshown_deltas().unwrap(), 1);
        let view = home.view(MAIN, principal(1), None).unwrap();
        assert_eq!(home.shown_prefix(&view).unwrap(), None);
        assert_eq!(home.effect(effect).unwrap().state(), EffectState::Pending);
        assert!(provider.sent.lock().unwrap().is_empty());
        assert!(!driving.finished());
        if fail {
            media.fail_next(MediaOp::Sync, Storage::Crashed);
        }
        gate.release();
        let result = driving.finish("reservation");
        if fail {
            assert!(matches!(result, Err(Error::OutcomeUnknown(_))));
            assert!(provider.sent.lock().unwrap().is_empty());
            assert!(home.begin(memory, None).unwrap().exists(node).unwrap());
        } else {
            assert_eq!(result.unwrap().dispatched, 1);
            assert_eq!(provider.sent.lock().unwrap().len(), 1);
        }
    }
}

fn wait_pending(home: &Home, count: usize) {
    let timer = SystemClock::default();
    let start = timer.monotonic();
    while home.unshown_deltas().unwrap() < count {
        assert!(timer.monotonic().saturating_duration_since(start) < DEADLOCK);
        std::thread::yield_now();
    }
}

#[test]
fn closed_operations_publish_their_indexes_with_their_branch() {
    for fail in [false, true] {
        let (home, media, gate) = setup();
        let durable = DurabilityPolicy::PowerLossDurable;
        let old = home
            .fork(MAIN, durable, ForkNote::Name("old".into()))
            .unwrap();
        let spare = home.fork(MAIN, durable, ForkNote::None).unwrap();
        let leader = pause(&home, &gate);
        let owner = home.clone();
        let fork = spawn(move || owner.fork(spare, durable, ForkNote::Name("next".into())));
        wait_pending(&home, 2);
        let owner = home.clone();
        let delete = spawn(move || owner.delete_branch(old, None, DeleteNote::Name("old".into())));
        wait_pending(&home, 3);
        let before = home.home_records().unwrap();
        assert_eq!(before.named_branch("old").unwrap(), Some(old));
        assert_eq!(before.named_branch("next").unwrap(), None);
        if fail {
            media.fail_next(MediaOp::Sync, Storage::Crashed);
        }
        gate.release();
        let result = leader.finish("leader");
        let fork = fork.finish("fork");
        let delete = delete.finish("delete");
        let after = home.home_records().unwrap();
        assert_eq!(before.named_branch("old").unwrap(), Some(old));
        if fail {
            assert!(matches!(result, CommitOutcome::Indeterminate(_)));
            assert!(matches!(fork, Err(Error::OutcomeUnknown(_))));
            assert!(matches!(delete, Err(Error::OutcomeUnknown(_))));
            assert_eq!(after.named_branch("old").unwrap(), Some(old));
            assert_eq!(after.named_branch("next").unwrap(), None);
        } else {
            assert!(result.is_committed());
            let next = fork.unwrap();
            assert!(delete.unwrap().changed());
            assert_eq!(
                after.branch_names().unwrap(),
                vec![("next".to_string(), next)]
            );
            assert!(home.branch(old).is_err());
        }
    }
}

#[test]
fn raw_transaction_writes_cannot_replace_or_erase_registry_rows() {
    let (home, _, _) = setup();
    let branch = home
        .fork(
            MAIN,
            DurabilityPolicy::PowerLossDurable,
            ForkNote::Name("kept".into()),
        )
        .unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    for (space, key) in [
        ("worth.host.branch-name", b"kept".as_slice()),
        ("worth.host.branch-label", &branch.get().to_le_bytes()),
        ("worth.host.history-line", b"\0index"),
        ("worth.host.history-boundary", b""),
        ("worth.host.bookmark", b"\0index"),
    ] {
        let id = worth_home::HomeRecords::record_id(space, key);
        assert!(tx.put_record(id, vec![Value::UInt(0)]).is_err(), "{space}");
        assert!(tx.delete_record(id).is_err(), "{space}");
        for fields in [Some(vec![]), None] {
            assert!(
                tx.write_program_record(space, key, fields).is_err(),
                "{space}"
            );
        }
    }
    let keyed_id = worth_id::EntityId::new(worth_relational::KEYED_RECORD_TABLE, 1, 0);
    assert!(tx.put_record(keyed_id, vec![Value::UInt(0)]).is_err());
    assert!(tx.delete_record(keyed_id).is_err());
    assert!(!home.commit(tx).into_result().unwrap().changed());
    assert_eq!(
        home.home_records().unwrap().named_branch("kept").unwrap(),
        Some(branch)
    );
}

#[test]
fn a_fused_store_rejects_the_batch_without_assigning_a_position() {
    let (home, media, _) = setup();
    on(&home, MAIN, "base");
    let start = home.last_lsn();
    media.fail_next(
        MediaOp::Sync,
        Storage::Media {
            op: MediaOp::Sync,
            name: "pages/slots".into(),
            kind: std::io::ErrorKind::Other,
            detail: "checkpoint writeback failed".into(),
        },
    );
    assert!(home.checkpoint().is_err());
    let commit = || {
        let mut tx = home.begin(MAIN, None).unwrap();
        tx.set_principal(principal(73), true).unwrap();
        home.commit(tx)
    };
    assert!(matches!(
        commit(),
        CommitOutcome::ProvenNoEffect(Error::Store(Storage::Poisoned))
    ));
    assert!(matches!(
        commit(),
        CommitOutcome::ProvenNoEffect(Error::Poisoned)
    ));
    assert_eq!(home.last_lsn(), start);
}

#[test]
fn up_to_date_merge_executes_governance_commit_writes() {
    struct Marker(u64);
    impl worth_home::HomeRecord for Marker {
        const SPACE: &'static str = "worth.record.up-to-date-marker";
        fn decode(_: &[u8], fields: &[Value]) -> Result<Self, Error> {
            match fields {
                [Value::UInt(v)] => Ok(Self(*v)),
                _ => Err(Error::Corrupt("marker")),
            }
        }
    }

    let (home, _, _) = setup();
    let actor = principal(1);
    let mut tx = home.begin(MAIN, None).unwrap();
    tx.set_principal(actor, true).unwrap();
    tx.grant(&worth_authz::Grant::allow(
        worth_id::EntityId::new(worth_id::TableId::new(91), 1, 0),
        actor,
        worth_authz::Rights::of(&[
            worth_authz::Ability::Enter,
            worth_authz::Ability::Read,
            worth_authz::Ability::Write,
            worth_authz::Ability::Commit,
            worth_authz::Ability::Merge,
        ]),
        worth_authz::GrantTarget::Branch(MAIN),
    ))
    .unwrap();
    home.commit(tx).into_result().unwrap();
    on(&home, MAIN, "base");
    let side = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let write = worth_home::keyed_record_write(Marker::SPACE.to_owned(), b"k".to_vec(), |_, _| {
        Ok(Some(vec![Value::UInt(77)]))
    });
    let opts = worth_home::MergeOptions {
        actor: Some(actor),
        ..Default::default()
    };
    home.ref_transaction(MAIN, worth_relational::Reader::new(actor))
        .with_commit_write(write)
        .merge(side, &opts, None)
        .unwrap();
    let found = home
        .home_records()
        .unwrap()
        .scan_prefix::<Marker>(b"", None, 8)
        .unwrap()
        .items;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1 .0, 77);
}
