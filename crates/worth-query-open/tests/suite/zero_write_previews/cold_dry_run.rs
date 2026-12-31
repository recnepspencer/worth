//! A cold standalone dry run: a home's process exited, and a new one opens
//! its directory, reads, previews an action that settles rows and blobs,
//! previews one a rule refuses, and exits. Every file keeps its length and
//! SHA-256 throughout, so a dry run leaves no trace; the first real action
//! after it logs the open's incarnation with its record and survives a torn
//! second frame or a lost receipt.

use std::path::Path;

use worth_query_decl::EntityRef;
use worth_query_host::{Error, Home, SnapshotRead};
use worth_query_open::DirectoryMode::{CreateOnly, ExistingOnly};
use worth_query_open::{OpenReport, RamDisk, RamMedia};
use worth_store::{FaultEffect, FaultPlan, Media, MediaOp};

use super::super::directory_open::in_directory;
use super::super::fixture::{principal, refused_by, EDITOR};
use super::{
    bound, config, draw, fingerprint, preview, read_out, refused_preview, rendering, upload,
    writes, DrawOp, Render, Sheet, Sheets, FOREIGN, KIND, KINDS, STRANGE,
};

const DRAFTER: &str = "drafter";

/// A small sheet and a large one rendered out of line holding an authored
/// drawing, both committed; answers them and the last position.
fn built(home: Home<Sheets>) -> ([EntityRef<Sheet>; 2], u64) {
    let session = home.session(principal(&home, DRAFTER, EDITOR)).unwrap();
    let staged = upload(&session, &[9; 30_000]);
    let (out, lsn) = draw(
        &session,
        vec![
            DrawOp::Insert {
                kind: KIND,
                size: 100,
            },
            DrawOp::InsertWithBlob {
                size: 20_000,
                staged,
            },
        ],
    )
    .unwrap();
    ([out.sheets[0], out.sheets[1]], lsn)
}

/// Reads both sheets, previews a sheet rendered out of line beside the
/// large one's drawing and the base grown, then previews a sheet the kinds
/// rule refuses; answers what the reads and the preview saw.
fn dry_run(home: &Home<Sheets>, [base, large]: [EntityRef<Sheet>; 2]) -> Vec<String> {
    let (drafter, _) = worth_query_ops::OpsHome::new(home)
        .governance()
        .find_principal(DRAFTER.as_bytes())
        .unwrap();
    let session = home.session(drafter).unwrap();
    let pin = session.pin().unwrap();
    let mut seen = vec![super::seen(&pin, base), super::seen(&pin, large)];
    let previewed = preview(
        &session,
        vec![
            DrawOp::SetSize {
                row: base,
                size: 30_000,
            },
            DrawOp::Insert {
                kind: KIND,
                size: 40_000,
            },
        ],
        |out, snapshot| {
            let wide = out.sheets[0];
            assert_eq!(snapshot.output::<Render>(wide)?, Some(rendering(40_000)));
            assert_eq!(snapshot.output::<Render>(base)?, Some(rendering(30_000)));
            let drawing = snapshot.open_blob(large, Sheet::DRAWING)?.map(read_out);
            assert_eq!(drawing, Some(vec![9; 30_000]));
            Ok(super::seen(snapshot, base))
        },
    );
    seen.push(previewed.unwrap());
    let refused = refused_preview(
        &session,
        vec![DrawOp::Insert {
            kind: STRANGE,
            size: 1,
        }],
    );
    refused_by(Err::<(), _>(refused), KINDS, FOREIGN);
    seen
}

fn reopened(root: &Path) -> (Home<Sheets>, OpenReport) {
    bound(worth_query_open::HomeBuilder::<Sheets>::directory(
        root,
        ExistingOnly,
        config(),
    ))
    .open()
    .unwrap()
}

#[test]
fn a_cold_dry_run_leaves_every_file_byte_identical_until_the_first_real_action() {
    in_directory("cold-dry-run", |root| {
        let (sheets, lsn) = built(super::opened(root, CreateOnly));
        let exited = fingerprint(root);
        let mut runs = Vec::new();
        for _ in 0..2 {
            let (home, report) = reopened(root);
            assert!(!report.writer_active);
            runs.push((dry_run(&home, sheets), report.epoch, report.incarnation));
            assert_eq!(
                writes(worth_query_ops::OpsHome::new(&home).media_counters()),
                [0; 8]
            );
            drop(home);
            assert_eq!(fingerprint(root), exited);
        }
        assert_eq!(runs[0], runs[1]);
        assert!(runs[0].0[2].contains("30000"), "{:?}", runs[0].0);
        let (home, report) = reopened(root);
        let (drafter, _) = worth_query_ops::OpsHome::new(&home)
            .governance()
            .find_principal(DRAFTER.as_bytes())
            .unwrap();
        let session = home.session(drafter).unwrap();
        let (_, acted) = draw(
            &session,
            vec![DrawOp::SetSize {
                row: sheets[0],
                size: 200,
            }],
        )
        .unwrap();
        assert_eq!(acted, lsn + 2, "the incarnation precedes the record");
        drop((session, home));
        assert_ne!(fingerprint(root), exited);
        let (home, next) = reopened(root);
        assert!(!next.writer_active);
        assert_eq!(
            (next.epoch, next.incarnation),
            (report.epoch + 1, report.incarnation + 1)
        );
        let seen = dry_run(&home, sheets);
        assert!(seen[0].contains("200"), "{seen:?}");
    });
}

/// A RAM twin of the dry run's image: a process that built it and exited.
fn image() -> (RamDisk, [EntityRef<Sheet>; 2]) {
    let disk = RamDisk::new();
    let home = bound(worth_query_open::HomeBuilder::new(
        RamMedia::new(&disk),
        config(),
    ))
    .open()
    .unwrap()
    .0;
    let (sheets, _) = built(home);
    disk.crash();
    (disk, sheets)
}

fn on(media: impl Media + 'static) -> (Home<Sheets>, OpenReport) {
    bound(worth_query_open::HomeBuilder::new(media, config()))
        .open()
        .unwrap()
}

/// Resizes the base sheet in one real action.
fn resize(home: &Home<Sheets>, base: EntityRef<Sheet>, size: u32) -> Result<u64, Error> {
    let (drafter, _) = worth_query_ops::OpsHome::new(home)
        .governance()
        .find_principal(DRAFTER.as_bytes())
        .unwrap();
    let session = home.session(drafter).unwrap();
    draw(&session, vec![DrawOp::SetSize { row: base, size }]).map(|(_, lsn)| lsn)
}

/// Measured on a twin, the first action's last file sync (the one that
/// makes its frames durable) and how much of its append keeps the
/// incarnation's frame whole and tears the record's in half: every frame
/// is 24 bytes of header before a payload whose length leads it.
fn first_action() -> (u64, usize) {
    let (disk, [base, _]) = image();
    let tip = || {
        let files = RamMedia::new(&disk).list("wal").unwrap();
        disk.contents(&format!("wal/{}", files.last().unwrap()))
            .unwrap()
    };
    let before = tip().len();
    let (home, _) = on(RamMedia::new(&disk));
    resize(&home, base, 200).unwrap();
    // The final sync is durable_tail; the WAL sync just before receipt publication is file_syncs - 1.
    let receipt = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .file_syncs()
        - 1;
    let appended = tip().split_off(before);
    let frame = |at: usize| {
        let length = <[u8; 4]>::try_from(&appended[at..at + 4]).unwrap();
        24 + usize::try_from(u32::from_le_bytes(length)).unwrap()
    };
    let (incarnation, record) = (frame(0), frame(frame(0)));
    assert_eq!(incarnation + record, appended.len());
    (receipt, incarnation + record / 2)
}

#[test]
fn a_torn_second_frame_or_a_lost_receipt_after_a_dry_run_recovers_exactly() {
    let (receipt, keep) = first_action();
    // Where power fails and how many of the incarnation's and the record's
    // frames survive: a torn record, or a durable one whose receipt is lost.
    for (op, nth, edge, frames) in [
        (MediaOp::Append, 1, FaultEffect::TornWrite { keep }, 1),
        (MediaOp::Sync, receipt, FaultEffect::CrashAfter, 2),
    ] {
        let (disk, [base, large]) = image();
        let (home, cold) = on(RamMedia::new(&disk));
        dry_run(&home, [base, large]);
        assert_eq!(
            writes(worth_query_ops::OpsHome::new(&home).media_counters()),
            [0; 8]
        );
        drop(home);
        let plan = FaultPlan::crash_at(op, nth, edge);
        let (home, _) = on(RamMedia::with_faults(&disk, plan));
        assert!(resize(&home, base, 200).is_err(), "{plan:?}");
        drop(home);
        let (home, report) = on(RamMedia::new(&disk));
        assert!(report.writer_active, "{plan:?}");
        assert_eq!(report.replayed, cold.replayed + frames, "{plan:?}");
        assert_eq!(report.epoch, cold.epoch + 1, "{plan:?}");
        let seen = dry_run(&home, [base, large]);
        assert_eq!(seen[0].contains("200"), frames == 2, "{seen:?}");
        resize(&home, base, 300).unwrap();
        assert!(dry_run(&home, [base, large])[0].contains("300"));
    }
}
