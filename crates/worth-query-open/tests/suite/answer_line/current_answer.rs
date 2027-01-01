use super::*;
use crate::suite::fixture::entrant;
use crate::suite::lean_vectors::{definition, numbers};
use worth_query_decl::lowering::encode_column;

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
    use crate::suite::one_job::{runs, AskOnce};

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

#[test]
fn current_answer_preserves_the_older_disclosed_ask() {
    const MODEL: &str = include_str!("../../../../../proofs/lean/HostSoundness/DynamicReads.lean");
    let (home, supplier, subject) = world(&RamDisk::new(), clock());
    let clerk = home.session(principal(&home, "clerk", OWNER)).unwrap();
    let private = movable(&home, &supplier);
    apply(
        &supplier,
        InspectOp::SetPartLength {
            row: private,
            length: 9,
        },
    );
    apply(
        &supplier,
        InspectOp::SetPartArea {
            row: private,
            x: CanonicalF64::from_f64(0.).unwrap(),
        },
    );
    apply(
        &supplier,
        InspectOp::MovePartScope {
            row: private,
            scope: EDITED_ELSEWHERE[0].get(),
        },
    );
    assert!(clerk.pin().unwrap().exists(subject).unwrap());
    assert!(!clerk.pin().unwrap().exists(private).unwrap());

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
    assert_eq!(watch.next_wake().unwrap(), Some(part().until));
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
