use super::*;
use crate::suite::fixture::entrant;
use crate::suite::lean_vectors::{definition, numbers};
use crate::suite::one_job::{answered, runs, AskOnce, SaveOnce};
use worth_query_decl::lowering::encode_column;
use worth_query_ops::OpsHome;

// A supplier may have a private measurement overriding the shared part.
#[worth_query_decl::question(name = "inspection.sync_value", question = EntityRef<Part>, output = u64, probes(Nearby))]
pub struct SyncValue;

#[derive(WorthEntity)]
#[worth(name = "inspection.erp_sync", answers = SyncValue)]
pub struct ErpSync {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<SyncValue>,
    #[worth(answer)]
    pub result: Option<u64>,
}

#[worth_query_host::action(name = "inspection.request_sync", subject = row, writes(ErpSync))]
pub fn request_sync(
    d: &mut Draft<'_, Inspection, RequestSync>,
    row: Row,
) -> Result<EntityRef<ErpSync>, Error> {
    Ok(d.request_answer::<ErpSync>(row)?.row())
}

#[worth_query_decl::question(name = "inspection.sync_status", question = EntityRef<Part>, output = u64, memo = none)]
pub struct SyncStatus;

#[worth_query_host::action(name = "inspection.mark_sync", writes(Part), with = Interlude)]
pub fn mark_sync(
    d: &mut Draft<'_, Inspection, MarkSync>,
    pause: &Interlude,
    row: Row,
) -> Result<(), Error> {
    let value = d
        .current_answer::<ErpSync>(row)?
        .map_or(0, |answer| answer.value);
    pause.pause();
    d.set(row, Part::COLOR, value)?;
    Ok(())
}

#[test]
fn current_answer_records_the_empty_prefix_for_memo_and_writer() {
    let pause = Interlude::default();
    let home = open_with_pause(&RamDisk::new(), clock(), pause.clone());
    let editor = home.session(principal(&home, "owner", OWNER)).unwrap();
    let row = apply(&editor, InspectOp::InsertPart).parts[0];
    let demand = || {
        let pin = editor.pin().unwrap();
        runs::<_, SyncStatus, _>(&home, &pin, || pin.once::<SyncStatus>(row).unwrap())
    };
    assert_eq!(demand(), (0, 1));
    assert_eq!(demand(), (0, 0));
    let other = home.session(principal(&home, "peer", OWNER)).unwrap();
    let ((), committed) = pause.during(
        || {
            editor
                .observe_publication(|s| s.act(MarkSync { row }))
                .unwrap()
        },
        || {
            sync(&other, row);
        },
    );
    assert_eq!(
        (
            editor.pin().unwrap().view(row).unwrap().color,
            committed.unwrap().attempts()
        ),
        (7, 2)
    );
    assert_eq!(demand(), (7, 1));
}

fn sync(s: &Editor, row: Row) -> EntityRef<ErpSync> {
    s.act(RequestSync { row }).unwrap()
}

#[test]
fn current_answer_replays_the_newest_disclosed_ask_and_retirement() {
    const MODEL: &str = include_str!("../../../../../proofs/lean/HostSoundness/DynamicReads.lean");
    let (home, s, row) = world(&RamDisk::new(), clock());
    let reader = home.session(entrant(&home, "supplier")).unwrap();
    let hidden = || {
        reader
            .pin()
            .unwrap()
            .current_answer::<ErpSync>(row)
            .unwrap()
            .is_some()
    };
    let mut observations = Vec::new();
    let mut observe = |expected| {
        let answer = s.pin().unwrap().current_answer::<ErpSync>(row).unwrap();
        assert_eq!(answer.as_ref().map(|a| a.row), expected);
        observations.push(answer.map_or(0, |a| a.value));
    };
    let _other_table = ask(&s, row);
    observe(None);
    assert!(!hidden());
    let first = sync(&s, row);
    observe(Some(first));
    let second = sync(&s, row);
    assert_ne!(first, second);
    observe(Some(second));
    assert!(!hidden());
    apply(&s, InspectOp::SetPartLength { row, length: 8 });
    observe(None);
    assert!(!hidden());
    assert_eq!(observations, numbers(definition(MODEL, "unifiedVector")));
}

fn private_override(home: &Home<Inspection>, supplier: &Editor, clerk: &Editor, subject: Row) {
    let private = movable(home, supplier);
    apply(
        supplier,
        InspectOp::SetPartLength {
            row: private,
            length: 9,
        },
    );
    apply(
        supplier,
        InspectOp::SetPartArea {
            row: private,
            x: CanonicalF64::from_f64(0.).unwrap(),
        },
    );
    apply(
        supplier,
        InspectOp::MovePartScope {
            row: private,
            scope: EDITED_ELSEWHERE[0].get(),
        },
    );
    assert!(clerk.pin().unwrap().exists(subject).unwrap());
    assert!(!clerk.pin().unwrap().exists(private).unwrap());
}

#[test]
fn current_answer_preserves_the_older_disclosed_ask() {
    const MODEL: &str = include_str!("../../../../../proofs/lean/HostSoundness/DynamicReads.lean");
    let (home, supplier, subject) = world(&RamDisk::new(), clock());
    let clerk = home.session(principal(&home, "clerk", OWNER)).unwrap();
    private_override(&home, &supplier, &clerk, subject);
    let older = sync(&clerk, subject);
    let observe = |asks: &[EntityRef<ErpSync>]| {
        let answer = clerk
            .pin()
            .unwrap()
            .current_answer::<ErpSync>(subject)
            .unwrap()
            .unwrap();
        assert_eq!(answer.row, older);
        let index = asks.iter().position(|&id| id == answer.row).unwrap();
        let vector = [u64::try_from(index + 1).unwrap(), answer.value];
        assert_eq!(vector.as_slice(), numbers(definition(MODEL, "mixedVector")));
        encode_column(&(answer.row, (answer.value, answer.asked_on.to_bytes())))
            .unwrap()
            .into_vec()
    };
    let before = observe(&[older]);
    let newer = sync(&supplier, subject);
    assert_ne!(older, newer);
    let full = supplier
        .pin()
        .unwrap()
        .current_answer::<ErpSync>(subject)
        .unwrap()
        .unwrap();
    assert_eq!((full.row, full.value), (newer, 9));
    assert!(clerk.pin().unwrap().standing(newer).unwrap().is_none());
    assert_eq!(observe(&[older, newer]), before);
}

#[test]
fn current_answer_visits_only_subject_postings_among_a_thousand_unrelated_asks() {
    let (_home, s, row) = world(&RamDisk::new(), clock());
    apply(&s, InspectOp::SeedBatch { count: 1000 });
    for i in 0..1000 {
        let other = Row::keyed(SCOPE, &TextKey(text(&format!("p{i}")))).unwrap();
        sync(&s, other);
    }
    let wanted = sync(&s, row);
    let pin = s.pin().unwrap();
    let before = pin.lookup_work().unwrap();
    let found = pin.current_answer::<ErpSync>(row).unwrap().unwrap();
    assert_eq!((found.row, found.value), (wanted, 7));
    let after = pin.lookup_work().unwrap();
    assert_eq!((after.0 - before.0, after.1 - before.1), (1, 0));
}

#[test]
fn current_answer_watch_wakes_at_expiry_without_publication() {
    use worth_query_host::Live;
    let time = clock();
    let (_home, s, row) = world(&RamDisk::new(), time.clone());
    sync(&s, row);
    let mut watch = s
        .watch_sample(
            move |r, _| Ok(r.current_answer::<ErpSync>(row)?.map(|a| a.value)),
            || {},
        )
        .unwrap();
    assert_eq!(watch.poll().unwrap(), Live::Value(Some(7)));
    assert_eq!(watch.next_wake().unwrap(), part().until);
    time.advance(Duration::from_micros(2)).unwrap();
    assert_eq!(watch.poll().unwrap(), Live::Value(None));
}
#[test]
fn answer_request_is_a_batch_birth() {
    let (_home, s, row) = world(&RamDisk::new(), clock());
    let born = s
        .batch(worth_query_host::batch![RequestSync { row }])
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(born.len(), 1);
    assert_eq!(
        pin.view(EntityRef::<ErpSync>::new(born[0]).unwrap())
            .unwrap(),
        row
    );
}

#[derive(WorthEntity)]
#[worth(name = "inspection.status_report", answers = SyncStatus)]
pub struct StatusReport {
    pub part: EntityRef<Part>,
    #[worth(evidence)]
    pub asked: EvidenceRef<SyncStatus>,
    #[worth(answer)]
    pub result: Option<u64>,
}

#[worth_query_host::action(name = "inspection.request_report", subject = row, writes(StatusReport))]
pub fn request_report(
    d: &mut Draft<'_, Inspection, RequestReport>,
    row: Row,
) -> Result<EntityRef<StatusReport>, Error> {
    Ok(d.request_answer::<StatusReport>(row)?.row())
}

fn reopen(disk: &RamDisk, home: Home<Inspection>, s: Editor) -> (Home<Inspection>, Editor) {
    let who = s.principal();
    drop((s, home));
    let home = open(disk, clock());
    let editor = home.session(who).unwrap();
    (home, editor)
}

fn save_lookups(home: &Home<Inspection>, s: &Editor, row: Row) -> EntityRef<Batch> {
    let batch = apply(s, InspectOp::SeedBatch { count: 0 }).batches[0];
    s.act(RequestBatchMeasurement { batch }).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(home.save::<SyncStatus>(&pin, row).unwrap(), 0);
    assert!(home.save::<BatchStanding>(&pin, batch).unwrap());
    batch
}

fn recalled(home: &Home<Inspection>, s: &Editor, row: Row, batch: EntityRef<Batch>) {
    let pin = s.pin().unwrap();
    assert_eq!(
        runs::<_, SyncStatus, _>(home, &pin, || {
            pin.cached_answer::<SyncStatus>(&row).unwrap().map(answered)
        }),
        (Some(0), 0)
    );
    assert_eq!(
        runs::<_, BatchStanding, _>(home, &pin, || {
            pin.cached_answer::<BatchStanding>(&batch)
                .unwrap()
                .map(answered)
        }),
        (Some(true), 0)
    );
}

#[test]
fn a_saved_lookup_is_recalled_after_reopen() {
    enum Storage {
        Wal,
        Checkpoint,
        Tail,
    }
    for storage in [Storage::Wal, Storage::Checkpoint, Storage::Tail] {
        let disk = RamDisk::new();
        let (home, s, row) = world(&disk, clock());
        if matches!(storage, Storage::Tail) {
            OpsHome::new(&home).checkpoint().unwrap();
        }
        let batch = save_lookups(&home, &s, row);
        recalled(&home, &s, row, batch);
        if matches!(storage, Storage::Checkpoint) {
            OpsHome::new(&home).checkpoint().unwrap();
            apply(&s, InspectOp::SetPartColor { row, color: 4 });
        }
        let (home, s) = reopen(&disk, home, s);
        recalled(&home, &s, row, batch);
    }
}

#[test]
fn a_recalled_lookup_follows_later_changes() {
    for change_before_reopen in [false, true] {
        for counts in [&[1][..], &[1, 0]] {
            let disk = RamDisk::new();
            let (home, s, row) = world(&disk, clock());
            let batch = save_lookups(&home, &s, row);
            let change = |editor: &Editor| {
                sync(editor, row);
                for &count in counts {
                    apply(editor, InspectOp::SetBatchCount { batch, count });
                }
            };
            if change_before_reopen {
                change(&s);
            }
            let (home, s) = reopen(&disk, home, s);
            if !change_before_reopen {
                recalled(&home, &s, row, batch);
                change(&s);
            }
            let pin = s.pin().unwrap();
            assert!(pin.cached_answer::<SyncStatus>(&row).unwrap().is_none());
            assert!(pin
                .cached_answer::<BatchStanding>(&batch)
                .unwrap()
                .is_none());
            assert_eq!(
                runs::<_, SyncStatus, _>(&home, &pin, || pin.once::<SyncStatus>(row).unwrap()),
                (7, 1)
            );
            assert_eq!(
                runs::<_, BatchStanding, _>(&home, &pin, || pin
                    .once::<BatchStanding>(batch)
                    .unwrap()),
                (false, 1)
            );
        }
    }
}

#[test]
fn a_recomputed_lookup_replaces_its_saved_row() {
    let disk = RamDisk::new();
    let (home, s, _) = world(&disk, clock());
    let batch = apply(&s, InspectOp::SeedBatch { count: 0 }).batches[0];
    assert!(!home
        .save::<BatchStanding>(&s.pin().unwrap(), batch)
        .unwrap());
    s.act(RequestBatchMeasurement { batch }).unwrap();
    assert!(home
        .save::<BatchStanding>(&s.pin().unwrap(), batch)
        .unwrap());
    let (_home, s) = reopen(&disk, home, s);
    assert_eq!(
        s.pin()
            .unwrap()
            .cached_answer::<BatchStanding>(&batch)
            .unwrap()
            .map(answered),
        Some(true)
    );
}

#[test]
fn an_answer_that_read_another_answer_keeps_its_evidence() {
    let disk = RamDisk::new();
    let (home, s, row) = world(&disk, clock());
    // The report records that there is no sync yet.
    let report = s.act(RequestReport { row }).unwrap();
    assert_eq!(verdict(&s, report), Current);
    let (_home, s) = reopen(&disk, home, s);
    assert_eq!(verdict(&s, report), Current);
}

#[test]
fn a_hidden_newer_ask_leaves_the_recalled_answer_equal() {
    let observed = |newer| {
        let disk = RamDisk::new();
        let (home, supplier, _) = world(&disk, clock());
        let clerk = home.session(principal(&home, "clerk", OWNER)).unwrap();
        let row = apply(&supplier, InspectOp::InsertPermanentPart).parts[0];
        private_override(&home, &supplier, &clerk, row);
        let older = sync(&clerk, row);
        assert_eq!(
            home.save::<SyncStatus>(&clerk.pin().unwrap(), row).unwrap(),
            7
        );
        if newer {
            let hidden = sync(&supplier, row);
            let full = supplier
                .pin()
                .unwrap()
                .current_answer::<ErpSync>(row)
                .unwrap()
                .unwrap();
            assert_eq!((full.row, full.value), (hidden, 9));
            assert!(clerk.pin().unwrap().standing(hidden).unwrap().is_none());
        }
        drop(supplier);
        let (_home, clerk) = reopen(&disk, home, clerk);
        let pin = clerk.pin().unwrap();
        let answer = pin.current_answer::<ErpSync>(row).unwrap().unwrap();
        assert_eq!(answer.row, older);
        let value = pin.once::<SyncStatus>(row).unwrap();
        assert_eq!(value, 7);
        encode_column(&(answer.row, (value, answer.asked_on.to_bytes())))
            .unwrap()
            .into_vec()
    };
    assert_eq!(observed(false), observed(true));
}
