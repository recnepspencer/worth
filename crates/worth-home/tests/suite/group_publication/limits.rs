//! Admission backpressure, group boundaries and the checkpoint suffix.

use super::*;
use crate::suite::fixture::NODE;
use worth_relational::Schema;
use worth_store::BatchingPolicy;

fn parked() -> (Home, Arc<Gate>, Running<CommitOutcome>) {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
    let table = Schema::builder().table(NODE).build().unwrap();
    let home = Home::open_shared(media, table, config(&clock())).unwrap().0;
    let lead = pause(&home, &gate);
    (home, gate, lead)
}

fn creates(home: &Home, count: usize) -> Running<CommitOutcome> {
    let mut tx = home.begin(MAIN, None).unwrap();
    for _ in 0..count {
        tx.create(NODE, 0, SCOPE).unwrap();
    }
    enqueue(home, tx)
}

fn finish_flushes(
    home: &Home,
    gate: &Gate,
    lead: Running<CommitOutcome>,
    workers: Vec<Running<CommitOutcome>>,
    expected: u64,
) {
    let before = home.media_counters();
    let start = home.last_lsn().get();
    gate.release();
    assert!(lead.finish("leader").is_committed());
    for (i, worker) in workers.into_iter().enumerate() {
        let receipt = worker.finish("queued action").into_result().unwrap();
        assert_eq!(receipt.lsn(), start + 1 + i as u64);
    }
    assert_eq!(home.queued_commits(), 0);
    let spent = home.media_counters().since(&before);
    assert!(spent.write_bytes < BatchingPolicy::default().max_batch_bytes() as u64);
    assert_eq!(
        (spent.writes, spent.full_syncs, spent.atomic_replaces),
        (expected * 2 + 1, expected * 2 + 1, 0)
    );
}

#[test]
fn a_full_queue_wakes_the_next_caller_when_the_leader_drains_it() {
    let (home, gate, lead) = parked();
    let mut workers = Vec::new();
    for _ in 0..BatchingPolicy::default().max_batch_records() {
        workers.push(creates(&home, 1));
    }
    assert_eq!(home.queued_commits(), 256);
    let mut blocked = creates(&home, 1);
    assert_eq!(home.queued_commits(), 257);
    assert!(!blocked.finished());
    workers.push(blocked);
    finish_flushes(&home, &gate, lead, workers, 2);
}

#[test]
fn ordinary_creates_count_toward_the_change_limit_without_splitting_an_action() {
    // Cross the cap, fill it exactly twice, then exceed it in one action.
    for counts in [[130, 1, 130], [128, 128, 256], [257, 1, 1]] {
        let (home, gate, lead) = parked();
        let workers = counts.map(|n| creates(&home, n));
        finish_flushes(&home, &gate, lead, workers.into(), 2);
    }
}

#[test]
fn lease_renewals_count_toward_the_change_limit_even_below_the_byte_limit() {
    renewal_flushes(128, 1);
    renewal_flushes(129, 2);
}

fn renewal_flushes(per_action: usize, expected: u64) {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let subjects = leased_subjects(&home, i64::try_from(2 * per_action).unwrap());
    let lead = pause(&home, &gate);
    let mut workers = Vec::new();
    for chunk in subjects.chunks(per_action) {
        let mut tx = home.begin(MAIN, Some(principal(1).into())).unwrap();
        for &subject in chunk {
            home.renew_lease(&mut tx, subject, 1, Duration::from_secs(10))
                .unwrap();
        }
        workers.push(enqueue(&home, tx));
    }
    finish_flushes(&home, &gate, lead, workers, expected);
    let view = home.view(MAIN, principal(1), None).unwrap();
    for subject in subjects {
        assert_eq!(view.lease(subject).unwrap().unwrap().revision, 2);
    }
}

#[test]
fn checkpoint_install_retains_the_whole_group_published_during_page_flush() {
    let disk = RamDisk::new();
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&disk, Gated::Manifest, &gate);
    let home = Home::open_shared(media.clone(), schema(), config(&clock()))
        .unwrap()
        .0;
    let subjects = fixture(&home);
    media.pages.arm();
    let owner = home.clone();
    let mut checkpoint = spawn(move || owner.checkpoint());
    media.pages.await_parked();
    let lead = pause(&home, &gate);
    let before = home.media_counters();
    let workers: Vec<_> = subjects
        .iter()
        .map(|&id| enqueue(&home, renewal(&home, id)))
        .collect();
    gate.release();
    let start = lead.finish("leader").into_result().unwrap().lsn();
    for (i, worker) in workers.into_iter().enumerate() {
        assert_eq!(
            worker.finish("renewal").into_result().unwrap().lsn(),
            start + i as u64 + 1
        );
    }
    assert!(!checkpoint.finished());
    // One WAL full sync for the group plus two durable_tail syncs (leader + group).
    assert_eq!(home.media_counters().since(&before).full_syncs, 3);
    media.pages.release();
    checkpoint.finish("checkpoint").unwrap();
    let verify = |home: &Home| {
        let view = home.view(MAIN, principal(1), None).unwrap();
        for &subject in &subjects {
            assert_eq!(view.lease(subject).unwrap().unwrap().revision, 2);
        }
    };
    verify(&home);
    media.power_loss(&disk);
    drop(home);
    drop(media);
    let (again, report) = Home::open(RamMedia::new(&disk), schema(), config(&clock())).unwrap();
    assert!(report.from_checkpoint);
    assert!(report.replayed >= 9);
    verify(&again);
}

#[test]
fn configured_admission_splits_queued_changes_before_assignment() {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::Manifest, &gate);
    let table = Schema::builder().table(NODE).build().unwrap();
    let policy = BatchingPolicy::default()
        .with_admission(3, 256 << 10)
        .unwrap();
    let storage = worth_store::StoreConfig::new(config(&clock()).id()).with_batching(policy);
    let cfg = worth_home::HomeConfig::from_store(storage, clock());
    let home = Home::open_shared(media, table, cfg).unwrap().0;
    let lead = pause(&home, &gate);
    let workers = [2, 1, 1].map(|n| creates(&home, n));
    finish_flushes(&home, &gate, lead, workers.into(), 2);
}
