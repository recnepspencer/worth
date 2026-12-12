//! Run each phase in its own process to keep setup out of peak RSS.
//! Set WORTH_SCALE_DIR to a fresh, absolute working directory, WORTH_SCALE_MIB
//! to the attachment size and WORTH_SCALE_PHASE to seed, backup, verify,
//! restore, rotate (in order). Optional WORTH_SCALE_FRAMES adds a suffix
//! via the "append" phase between backup and verify. Use "walk" for clocks.
//! Compare "pending" with "write" on identical backups with 8 and 80
//! frames at WORTH_SCALE_KIB=1024. Both overwrite the same record.
//! Compare seed, backup, attach, restore with and without WORTH_SCALE_INDEX=1.
//! For deletion failures, set TMPDIR to an empty scratch directory, deny
//! delete_child on it, then run "check-scratch". For an interrupted prune,
//! kill "prune" after the old -base disappears, rerun it and check "verify".
use super::*;
use std::{
    env, fs,
    path::{Path, PathBuf},
};
use worth_id::HomeId;
use worth_relational::HomeConfig;
use worth_store::{FsMedia, RangeReceipt, StoreSource};

fn release() -> Schema {
    if env::var_os("WORTH_SCALE_INDEX").is_none() {
        return schema();
    }
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .index(worth_relational::IndexDecl::Multikey { aspect: LABEL })
        .extract(
            LABEL,
            worth_relational::Extractor::new(|input| {
                let Some(Value::Blob(blob)) = input.fields().first() else {
                    return Ok(Vec::new());
                };
                let mut first = None;
                input.visit_blob(blob, |chunk| {
                    assert!(chunk.len() <= 65536);
                    first = first.or_else(|| chunk.first().copied());
                })?;
                Ok(first
                    .map(|byte| Value::UInt(u64::from(byte)))
                    .into_iter()
                    .collect())
            }),
        )
        .build()
        .unwrap()
}

fn chunk(i: u64) -> Vec<u8> {
    i.to_le_bytes().repeat(8192)
}

fn seed(home: &Home, mib: u64) {
    let mut writer = home.store().blobs().writer().unwrap();
    for i in 0..mib * 16 {
        writer.push(&chunk(i)).unwrap();
    }
    insert_blob(home, MAIN, writer.commit().unwrap());
    home.checkpoint().unwrap();
}

fn overwrite(home: &Home) {
    let count: u64 = env::var("WORTH_SCALE_FRAMES").unwrap().parse().unwrap();
    let width = env::var("WORTH_SCALE_KIB").map_or(64, |s| s.parse::<usize>().unwrap());
    for i in 0..count {
        home.act(MAIN, |tx| {
            tx.put_record(
                principal(3),
                vec![Value::UInt(i), Value::text("a".repeat(width * 1024))],
            )
        })
        .unwrap();
    }
}

fn restore(
    root: &Path,
    chain: &worth_store::VerifiedChain,
    tip: RangeReceipt,
    limits: RecoveryLimits,
) {
    let point = chain.point(tip.through()).unwrap();
    let (child, report) = Home::restore(
        StoreSource::Directory(root.join("child"), DirectoryMode::CreateOnly),
        release(),
        HomeConfig::new(HomeId::from_bytes([8; 16]), clock()),
        (point.home(), [2; 32], [3; 32]),
        (chain, point, limits),
    )
    .unwrap();
    assert_eq!(report.blobs, 1);
    let store = child.store().blobs();
    let mut i = 0;
    store
        .reader(store.blob_ids()[0])
        .unwrap()
        .visit_chunks(|bytes| {
            assert_eq!(bytes, chunk(i));
            i += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(i, mib() * 16);
}

fn mib() -> u64 {
    env::var("WORTH_SCALE_MIB").unwrap().parse().unwrap()
}

fn read(root: &Path, name: &str) -> RangeReceipt {
    RangeReceipt::from_bytes(&fs::read(root.join(name)).unwrap()).unwrap()
}

fn inspect(root: &Path, dst: &BackupArchive, phase: &str, limits: RecoveryLimits) {
    let tip = read(root, "tip");
    let chain = dst.verify_chain(tip, limits).unwrap();
    match phase {
        "walk" => {
            for mark in worth_relational::authority_marks(&chain) {
                std::hint::black_box(mark.unwrap());
            }
        }
        "restore" => restore(root, &chain, tip, limits),
        "check-scratch" => {
            drop(chain);
            assert_eq!(fs::read_dir(env::temp_dir()).unwrap().count(), 0);
        }
        "verify" => (),
        _ => panic!("unknown phase"),
    }
}

fn prune(root: &Path, dst: &mut BackupArchive, home: &Home, limits: RecoveryLimits) {
    let tip = read(root, "tip");
    let chain = dst.verify_chain(tip, limits).unwrap();
    let request = chain
        .anchor_request(
            None,
            tip.through(),
            worth_store::AuditSigner {
                key_id: [7; 32],
                policy_epoch: 1,
            },
            None,
        )
        .unwrap();
    home.store()
        .confirm_witness(&request, request.id())
        .unwrap();
    drop(chain);
    let old = read(root, "old");
    let report = dst.prune(home.store(), old, limits, None).unwrap();
    dst.prune(home.store(), old, limits, Some(report)).unwrap();
}

fn rotate(root: &Path, dst: &mut BackupArchive, home: &Home, mut req: BackupRequest, phase: &str) {
    if phase == "admit" {
        home.store().verify_archive(dst, req.limits).unwrap();
    }
    req.attempt = if phase == "retry" { [7; 32] } else { [6; 32] };
    let (old, _) = home.rotate_archive(dst, req, [3; 32]).unwrap();
    fs::write(root.join("old"), old.to_bytes()).unwrap();
}

#[test]
#[ignore = "manual multi-process directory and peak memory measurement"]
fn archive_directory_scale() {
    let root = PathBuf::from(env::var_os("WORTH_SCALE_DIR").unwrap())
        .canonicalize()
        .unwrap();
    let phase = env::var("WORTH_SCALE_PHASE").unwrap();
    let mut p = plan(1 << 30);
    p.request.limits.max_bytes = 16 << 30;
    p.max_frames_per_range = 1280;
    let limits = p.request.limits;
    let vault = root.join("vault");
    if matches!(
        phase.as_str(),
        "verify" | "restore" | "walk" | "check-scratch"
    ) {
        return inspect(&root, &BackupArchive::open(vault).unwrap(), &phase, limits);
    }
    let home = Home::open(
        FsMedia::open(root.join("source")).unwrap(),
        release(),
        config(&clock()),
    )
    .unwrap()
    .0;
    match phase.as_str() {
        "open" => return,
        "seed" => return seed(&home, mib()),
        "backup" | "restart" => {
            if phase == "restart" {
                home.end_archive(p.archive_id, ArchiveEnd::BreakCoverage)
                    .unwrap();
                p.archive_id = [12; 32];
                p.request.attempt = [13; 32];
            }
            let mut dst = BackupArchive::create(vault).unwrap();
            let base = home.start_archive(&mut dst, p, [3; 32]).unwrap();
            home.store().activate_archive(&base).unwrap();
        }
        _ => {
            let mut dst = BackupArchive::open(vault).unwrap();
            if matches!(phase.as_str(), "append" | "pending" | "write") {
                overwrite(&home);
            }
            match phase.as_str() {
                "write" => return,
                "prune" => return prune(&root, &mut dst, &home, limits),
                "rotate" | "retry" | "admit" | "pending" => {
                    rotate(&root, &mut dst, &home, p.request, &phase)
                }
                "attach" | "append" => {
                    if phase == "attach" {
                        insert_blob(&home, MAIN, home.store().blobs().blob_ids()[0]);
                    }
                    loop {
                        let status = home.archive_step(&mut dst, p.max_frames_per_range).unwrap();
                        if status.acknowledged.unwrap().through() == home.store().last_lsn().get() {
                            break;
                        }
                    }
                }
                _ => panic!("unknown phase"),
            }
        }
    }
    let tip = home
        .store()
        .archive_status()
        .unwrap()
        .unwrap()
        .acknowledged
        .unwrap();
    fs::write(root.join("tip"), tip.to_bytes()).unwrap();
}
