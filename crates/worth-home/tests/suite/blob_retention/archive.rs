mod reopen;
use super::*;
use worth_home::inspect_prefix;
use worth_store::{
    ArchiveEnd, ArchivePlan, ArchiveState, BackupArchive, BackupRequest, DirectoryMode, Media,
    RamMedia, RecoveryLimits,
};

fn plan(cap: u64) -> ArchivePlan {
    ArchivePlan {
        archive_id: [4; 32],
        hold_bytes_cap: cap,
        max_frames_per_range: 16,
        request: BackupRequest {
            attempt: [5; 32],
            deployment: [2; 32],
            limits: RecoveryLimits::default(),
        },
    }
}

fn archive(disk: &RamDisk) -> BackupArchive {
    BackupArchive::on_media(Arc::new(RamMedia::new(disk)), DirectoryMode::CreateOnly).unwrap()
}

const MIB: usize = 1 << 20;

/// `(kind, chunks the frame declares)` of every WAL frame the archive on
/// `sink` bundled, by LSN: each `r-*-frames` part holds `u64 len || wire
/// bytes` per record, and a record's wire bytes are its frames (24-byte
/// header: payload length, CRC, LSN, epoch, kind; a `Begin` payload opens
/// with the record's total length and chunk count).
fn archived(sink: &RamDisk) -> BTreeMap<u64, Vec<(u8, u32)>> {
    let word = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    let mut frames: BTreeMap<u64, Vec<(u8, u32)>> = BTreeMap::new();
    for name in RamMedia::new(sink).list("").unwrap() {
        if !(name.starts_with("r-") && name.ends_with("-frames")) {
            continue;
        }
        let bundle = sink.contents(&name).unwrap();
        let mut at = 0;
        while at < bundle.len() {
            let len = u64::from_le_bytes(bundle[at..at + 8].try_into().unwrap()) as usize;
            let wire = &bundle[at + 8..at + 8 + len];
            let mut f = 0;
            while f < wire.len() {
                let lsn = u64::from_le_bytes(wire[f + 8..f + 16].try_into().unwrap());
                let declared = if wire[f + 20] == 3 {
                    word(wire, f + 32)
                } else {
                    1
                };
                frames
                    .entry(lsn)
                    .or_default()
                    .push((wire[f + 20], declared));
                f += 24 + word(wire, f) as usize;
            }
            at += 8 + len;
        }
    }
    frames
}

/// Whether `frames` are one whole record: a lone record frame, or a `Begin`
/// declaring as many chunks as follow it, `Cont`s and a closing `End`.
fn whole(frames: &[(u8, u32)]) -> bool {
    match frames {
        [(1, _)] => true,
        [(3, n), middle @ .., (5, _)] => {
            *n as usize == frames.len() && middle.iter().all(|&(kind, _)| kind == 4)
        }
        _ => false,
    }
}

/// The first update is one 18 MiB chunked record, so the archive must
/// bundle five frames under its LSN; each state reports how many
/// acknowledged updates the archived bytes hold whole.
#[test]
fn partial_archive_acknowledgment_survives_double_crash() {
    let (source, sink) = (RamDisk::new(), RamDisk::new());
    let mut dst = archive(&sink);
    let mut home = open(&source, schema(), &clock());
    let base = home
        .start_archive(&mut dst, plan(64 << 20), [3; 32])
        .unwrap();
    worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    let key = principal(4);
    let id = home.blobs().put(b"r").unwrap();
    home.act(MAIN, |tx| {
        // Each name is the longest a row holds in place: a longer one
        // would leave the record for the blob store.
        let width = worth_relational::SPILL_THRESHOLD_BYTES - 1 - 8;
        for n in 0..18 * MIB / width {
            let padding = crate::suite::fixture::varied_text(n, width);
            let node = tx.create(NODE, 0, SCOPE)?;
            tx.put(node, LABEL, vec![Value::text(format!("{n:08}{padding}"))])?;
        }
        tx.put_record(key, vec![reference(id)])
    })
    .unwrap();
    let wide = base.cut.through + 1;
    home.act(MAIN, |tx| tx.delete_record(key)).unwrap();
    let mut states = Vec::new();
    let mut applied = 0;
    for op in ["step", "crash", "crash", "inspect", "step", "inspect"] {
        match op {
            "step" => {
                home.archive_step(&mut dst, 1).unwrap();
            }
            "crash" => {
                drop(home);
                source.crash();
                home = open(&source, schema(), &clock());
            }
            "inspect" => {}
            _ => unreachable!(),
        }
        let tip = worth_store::Store::archive_status(home.archive_control())
            .unwrap()
            .unwrap()
            .acknowledged
            .unwrap();
        let ack = tip.through() - base.cut.through;
        if op == "inspect" {
            let limits = RecoveryLimits::default();
            let chain = dst.verify_chain(tip, limits).unwrap();
            let report = inspect_prefix(
                &chain,
                chain.point(tip.through()).unwrap(),
                base.cut.home,
                ([2; 32], [3; 32]),
                &schema(),
                limits,
            )
            .unwrap();
            applied = report.applied;
            assert_eq!(report.blobs, usize::from(ack == 1));
        }
        let frames = archived(&sink);
        let chunks = &frames[&wide];
        assert!(chunks.len() >= 18_usize.div_ceil(4), "{chunks:?}");
        assert!(whole(chunks) && !whole(&chunks[..chunks.len() - 1]) && !whole(&chunks[1..]));
        let held = (1..=ack)
            .filter(|n| {
                frames
                    .get(&(base.cut.through + n))
                    .is_some_and(|f| whole(f))
            })
            .count();
        states.push(format!(
            r#"    {{ "op": "{op}", "ack": {ack}, "applied": {applied}, "whole": {held} }}"#
        ));
    }
    let produced = format!(
        "{{\n  \"vars\": [\"s\"],\n  \"states\": [\n    {{}},\n{}\n  ]\n}}\n",
        states.join(",\n")
    );
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../proofs/quint/store/archive.itf.json"
    );
    if std::env::var_os("WORTH_BLESS_TRACES").is_some() {
        std::fs::write(path, &produced).unwrap();
    } else {
        assert_eq!(
            produced,
            include_str!("../../../../../proofs/quint/store/archive.itf.json")
        );
    }
}

#[test]
fn archive_keeps_replaced_content_through_delete_gc_and_restart() {
    let disk = RamDisk::new();
    let sink = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    let bytes = vec![123; 140_000];
    let old = home.blobs().put(&bytes).unwrap();
    let mut dst = archive(&sink);
    let base = home
        .start_archive(&mut dst, plan(1 << 20), [3; 32])
        .unwrap();
    worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let (node, _) = insert_blob(&home, branch, old);
    let middle = home.last_lsn().get();
    let new = home.blobs().put(b"b").unwrap();
    home.act(branch, |tx| tx.put(node, LABEL, vec![reference(new)]))
        .unwrap();
    home.delete_branch(branch, None, worth_home::DeleteNote::None)
        .unwrap();
    drop(home);
    disk.crash();
    let home = open(&disk, schema(), &clock());
    assert!(
        worth_store::Store::archive_status(home.archive_control())
            .unwrap()
            .unwrap()
            .held_bytes
            > 140_000
    );
    // Even raw collection with an empty final-root set encounters the
    // restored suffix pins before it may reclaim either blob.
    let blobs = home.blobs();
    assert_eq!(
        blobs
            .reclaim_within_budget(&[], ReclaimLimits::UNBOUNDED)
            .unwrap()
            .objects_removed,
        0
    );
    assert_eq!(blobs.read_all(old).unwrap(), bytes);
    assert!(matches!(
        home.reclaim_blobs(ReclaimLimits::UNBOUNDED),
        Err(Error::Store(worth_store::Error::ArchiveBehind))
    ));
    let tip = home
        .archive_step(&mut dst, 16)
        .unwrap()
        .acknowledged
        .unwrap();
    assert_eq!(sweep(&home), 2);
    let limits = RecoveryLimits::default();
    let chain = dst.verify_chain(tip, limits).unwrap();
    assert_eq!(chain.blobs().read_all(old).unwrap(), bytes);
    for (lsn, branches, blobs) in [(middle, 2, 1), (tip.through(), 1, 0)] {
        let report = inspect_prefix(
            &chain,
            chain.point(lsn).unwrap(),
            base.cut.home,
            ([2; 32], [3; 32]),
            &schema(),
            limits,
        )
        .unwrap();
        assert_eq!((report.branches, report.blobs), (branches, blobs));
    }
    let media = RamMedia::new(&sink);
    let chunk = media
        .list("")
        .unwrap()
        .into_iter()
        .find(|n| n.contains("-3-") && media.stat(n).unwrap().unwrap() > 1)
        .unwrap();
    media.remove(&chunk).unwrap();
    assert!(dst.verify_chain(tip, limits).is_err());
}

#[test]
fn archive_pressure_before_assignment_preserves_writer_and_close_retry() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let mut dst = archive(&RamDisk::new());
    let base = home.start_archive(&mut dst, plan(8192), [3; 32]).unwrap();
    worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    let big = home.blobs().put(&vec![1; 8192]).unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    let node = tx.create(NODE, 0, SCOPE).unwrap();
    tx.put(
        node,
        LABEL,
        vec![Value::blob(BlobRef::new(
            big.to_bytes(),
            big.to_bytes(),
            8192,
        ))],
    )
    .unwrap();
    assert!(matches!(
        home.commit(tx),
        worth_home::CommitOutcome::ProvenNoEffect(Error::Store(
            worth_store::Error::ArchivePressure
        ))
    ));
    assert_eq!(home.last_lsn().get(), base.cut.through);
    assert_eq!(home.branch(MAIN).unwrap().head(), base.cut.main);
    let small = home.blobs().put(b"b").unwrap();
    insert_blob(&home, MAIN, small);
    assert!(matches!(
        home.close(),
        Err(Error::Store(worth_store::Error::ArchiveBehind))
    ));
    let tip = home
        .archive_step(&mut dst, 1)
        .unwrap()
        .acknowledged
        .unwrap();
    assert_eq!(tip.through(), base.cut.through + 1);
    assert_eq!(
        home.end_archive([4; 32], ArchiveEnd::Drain).unwrap().state,
        ArchiveState::Drained
    );
    home.close().unwrap();
}

#[test]
fn archive_refuses_roll_forward_before_an_incarnation_or_replay() {
    let disk = RamDisk::new();
    let mut dst = archive(&RamDisk::new());
    let release = worth_home::recovery_release("test", 1, [2; 32]);
    let start = |v| {
        Home::open(
            RamMedia::new(&disk),
            schema(),
            config(&clock()).archive_program("test", v),
        )
    };
    let (home, _) = start(1).unwrap();
    let base = home
        .start_archive(&mut dst, plan(1 << 20), release)
        .unwrap();
    worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    drop(home);
    let before = disk.contents("manifest").unwrap();
    assert!(matches!(start(2), Err(Error::Schema(_))));
    assert_eq!(disk.contents("manifest").unwrap(), before);
    let (home, _) = start(1).unwrap();
    home.end_archive([4; 32], ArchiveEnd::BreakCoverage)
        .unwrap();
    drop(home);
    assert!(start(2).is_ok());
}

/// A publication takes the blobs its hold keeps from the change itself;
/// reopening takes them from the record that change logged.
#[test]
fn a_hold_is_charged_the_same_by_a_publication_as_by_the_replay_of_its_record() {
    let (source, sink) = (RamDisk::new(), RamDisk::new());
    let home = open(&source, schema(), &clock());
    let base = home
        .start_archive(&mut archive(&sink), plan(64 << 20), [3; 32])
        .unwrap();
    worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    let held = |home: &Home| {
        let status = worth_store::Store::archive_status(home.archive_control());
        status.unwrap().unwrap().held_bytes
    };
    let empty = held(&home);
    let [field, record, effect] =
        [1, 2, 3].map(|n: u8| home.blobs().put(&vec![n; usize::from(n) * MIB]).unwrap());
    let of = |id: BlobId, n: u64| BlobRef::new(id.to_bytes(), id.to_bytes(), n * MIB as u64);
    let long = "s".repeat(4 * MIB);
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, SCOPE)?;
        tx.put(node, LABEL, vec![Value::blob(of(field, 1))])?;
        let spilled = tx.create(NODE, 0, SCOPE)?;
        tx.put(spilled, LABEL, vec![Value::text(long.as_str())])?;
        tx.enqueue_effect(EffectIntent {
            destination: 3,
            operation: 7,
            payload: EffectPayload::Blob(of(effect, 3)),
            max_sends: None,
        });
        tx.put_record(principal(4), vec![Value::blob(of(record, 2))])
    })
    .unwrap();
    let published = held(&home);
    let kept = published - empty;
    assert!((10 * MIB as u64..11 * MIB as u64).contains(&kept), "{kept}");
    drop(home);
    source.crash();
    let home = open(&source, schema(), &clock());
    assert_eq!(held(&home), published);
}
