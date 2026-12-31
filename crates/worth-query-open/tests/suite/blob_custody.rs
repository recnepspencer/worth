//! Only a staged attachment can introduce blob content into a field.

use super::fixture::{
    clock, config, config_at, editor_home, entrant, open_on, open_on_with_hooks, principal, text,
    AttachVaultBlob, Cad, CadHooks, CadOp, CadOps, Drawing, EditCad, Vault, EDITOR, OWNER, VIEWER,
};
use std::io::{Read, Seek, SeekFrom};
use std::time::Duration;
use worth_query_decl::lowering::{BlobRef, FieldType, Value};
use worth_query_decl::{BlobField, EntityRef, InlineBytes};
use worth_query_host::{
    Acted, Error, Home, Run, RunKey, Session, SnapshotRead, StagedBlobId, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::ReclaimLimits;

mod forks;
mod pinned_reads;
mod replacements;
mod retained_readers;

const CHUNK: usize = 64 * 1024;

pub(super) fn staged_bytes(id: StagedBlobId) -> InlineBytes<128> {
    InlineBytes::new(
        worth_query_decl::lowering::encode_column(&id)
            .unwrap()
            .as_bytes(),
    )
    .unwrap()
}

fn upload(session: &Session<Cad>, bytes: &[u8]) -> StagedBlobId {
    let mut writer = session.upload_blob().unwrap();
    writer.push(bytes).unwrap();
    writer.commit().unwrap()
}

fn vault_with(session: &Session<Cad>, drawing: StagedBlobId) -> EntityRef<Vault> {
    session
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertVaultWithBlob {
                    scope: None,
                    label: text("v"),
                    staged: staged_bytes(drawing),
                }],
            },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .vaults[0]
}

fn attach(
    session: &Session<Cad>,
    vault: EntityRef<Vault>,
    id: StagedBlobId,
    run: Option<worth_query_host::RunKey>,
) -> Result<Acted<()>, Error> {
    let request = Run::fresh(AttachVaultBlob {
        vault,
        staged: staged_bytes(id),
        pause: false,
    });
    session.act(match run {
        Some(key) => request.with_request_key(key),
        None => request,
    })
}

fn bytes(mut reader: worth_query_host::BlobReader) -> Vec<u8> {
    let mut read = Vec::new();
    reader.read_to_end(&mut read).unwrap();
    read
}

fn read_all(session: &Session<Cad>, vault: EntityRef<Vault>) -> Vec<u8> {
    let blobs = &session;
    bytes(blobs.open_blob(vault, Vault::DRAWING).unwrap().unwrap())
}

fn sweep(home: &Home<Cad>) -> worth_query_ops::ReclaimReport {
    worth_query_ops::OpsHome::new(home)
        .reclaim_within_budget(ReclaimLimits::UNBOUNDED)
        .unwrap()
}

#[test]
fn a_blob_opens_only_through_a_disclosed_field_and_seeks() {
    let (home, editor) = editor_home();
    let vault = vault_with(&editor, upload(&editor, b"outline of the bracket"));
    let mut reader = editor.open_blob(vault, Vault::DRAWING).unwrap().unwrap();
    assert_eq!(reader.len(), 22);
    reader.seek(SeekFrom::Start(11)).unwrap();
    let mut tail = String::new();
    reader.read_to_string(&mut tail).unwrap();
    assert_eq!(tail, "the bracket");
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let withheld = viewer.open_blob(vault, Vault::DRAWING).map(|_| ());
    assert!(matches!(
        withheld,
        Err(ref __e) if __e.code() == "HOST_WITHHELD"));
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    let hidden = stranger.open_blob(vault, Vault::DRAWING).map(|_| ());
    assert!(matches!(hidden, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound));
}

#[test]
fn foreign_and_absent_tickets_refuse_identically_without_spending_custody() {
    let (home, owner) = editor_home();
    let other = home.session(principal(&home, "other", EDITOR)).unwrap();
    let vault = vault_with(&owner, upload(&owner, b"before"));
    let private = upload(&owner, b"private");
    let absent = upload(&owner, b"aborted");
    worth_query_host::BlobUpload::abort_staged(&owner, absent).unwrap();
    let refused = |id| {
        let error = attach(&other, vault, id, None).unwrap_err();
        assert_eq!(error.spec().code, "STORE_LEASE_MISSING");
        (error.to_string(), format!("{error:?}"))
    };
    assert_eq!(refused(private), refused(absent));
    assert!(worth_query_host::BlobUpload::abort_staged(&other, private).is_err());
    assert_eq!(read_all(&owner, vault), b"before");
    attach(&owner, vault, private, None)
        .unwrap()
        .executed()
        .unwrap();
    assert_eq!(read_all(&owner, vault), b"private");
    let mut writer = owner.upload_blob().unwrap();
    writer.push(&vec![4; CHUNK]).unwrap();
    let lease = writer.lease();
    drop(writer);
    assert!(worth_query_host::BlobUpload::resume(&other, lease).is_err());
    assert!(worth_query_host::BlobUpload::abort_staged(&other, lease).is_err());
    worth_query_host::BlobUpload::abort_staged(&owner, lease).unwrap();
    assert_eq!(sweep(&home).chunks_removed, 2);
}

#[test]
fn a_refused_or_overwritten_attachment_is_retryable_and_keyed_replay_skips_consumption() {
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let who = principal(&home, "owner", OWNER);
    let owner = home.session(who).unwrap();
    let vault = vault_with(&owner, upload(&owner, b"initial"));
    let id = upload(&owner, b"replacement");
    let refused = owner.act(Run::fresh(EditCad {
        batch: CadOps {
            ops: vec![
                CadOp::AttachVaultBlob {
                    vault,
                    staged: staged_bytes(id),
                },
                CadOp::InsertVault {
                    scope: None,
                    label: text("v"),
                },
                CadOp::InsertVault {
                    scope: None,
                    label: text("v"),
                },
            ],
        },
    }));
    assert!(
        matches!(refused, Err(ref __e) if __e.category() == worth_query_host::ErrorKind::Invariant),
        "{refused:?}"
    );
    let cleared = owner.act(Run::fresh(EditCad {
        batch: CadOps {
            ops: vec![
                CadOp::AttachVaultBlob {
                    vault,
                    staged: staged_bytes(id),
                },
                CadOp::SetVaultDrawing {
                    vault,
                    drawing: None,
                },
            ],
        },
    }));
    assert!(cleared.is_err());
    assert_eq!(read_all(&owner, vault), b"initial");
    assert_eq!(sweep(&home).objects_removed, 0);
    let run = Some(RunKey::unbounded([8; 32]).with_request([9; 32]));
    attach(&owner, vault, id, run).unwrap().executed().unwrap();
    assert!(attach(&owner, vault, id, None).is_err());
    drop((owner, home));
    disk.crash();
    let home = open_on(RamMedia::new(&disk), config());
    let owner = home.session(who).unwrap();
    assert!(matches!(
        attach(&owner, vault, id, run),
        Ok(Acted::Replayed { .. })
    ));
    assert!(worth_query_host::BlobUpload::abort_staged(&owner, id).is_err());
    assert_eq!(read_all(&owner, vault), b"replacement");
}

#[test]
fn a_decoded_reference_cannot_authorize_an_insert_or_field_write() {
    let (_home, session) = editor_home();
    let vault = vault_with(&session, upload(&session, b"real"));
    let forged = Value::blob(BlobRef::new([7; 32], [8; 32], 4));
    let drawing = BlobField::<Drawing>::from_value(&forged).unwrap();
    assert!(session
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertVaultWithDrawing {
                    scope: None,
                    label: text("v"),
                    drawing: Some(drawing),
                }],
            },
        }))
        .is_err());
    assert!(session
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::SetVaultDrawing {
                    vault,
                    drawing: Some(drawing),
                }],
            },
        }))
        .is_err());
    assert_eq!(read_all(&session, vault), b"real");
}

#[test]
fn expiry_at_seal_refuses_and_releases_both_parked_chunks_and_finished_objects() {
    let time = clock();
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(
        RamMedia::new(&RamDisk::new()),
        config_at(time.clone()),
        hooks.clone(),
    );
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    let vault = vault_with(&owner, upload(&owner, b"keep"));
    let id = upload(&owner, b"expired");
    let mut parked = owner.upload_blob().unwrap();
    parked.push(&vec![4; CHUNK]).unwrap();
    let lease = parked.lease();
    drop(parked);
    let expired = std::thread::scope(|scope| {
        let attaching = scope.spawn(|| {
            owner.act(Run::fresh(AttachVaultBlob {
                vault,
                staged: staged_bytes(id),
                pause: true,
            }))
        });
        hooks.blob_attach_pause.wait_entered();
        time.advance(Duration::from_secs(86400)).unwrap();
        hooks.blob_attach_pause.release();
        attaching.join().unwrap()
    });
    assert_eq!(expired.unwrap_err().spec().code, "STORE_LEASE_MISSING");
    assert!(worth_query_host::BlobUpload::resume(&owner, lease).is_err());
    let report = sweep(&home);
    assert_eq!((report.objects_removed, report.chunks_removed), (1, 2));
    assert_eq!(read_all(&owner, vault), b"keep");
}

#[test]
fn only_durable_whole_chunks_resume_after_close_and_cold_reopen() {
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let who = principal(&home, "owner", OWNER);
    let session = home.session(who).unwrap();
    let mut writer = session.upload_blob().unwrap();
    let bytes: Vec<_> = (0..80u8).flat_map(|byte| vec![byte; CHUNK]).collect();
    writer.push(&bytes).unwrap();
    writer.push(b"lost tail").unwrap();
    assert!(writer.durable_len() < (bytes.len() + b"lost tail".len()) as u64);
    writer.flush().unwrap();
    assert_eq!(writer.durable_len(), bytes.len() as u64);
    let saved = worth_query_decl::lowering::encode_column(&writer.lease()).unwrap();
    let mut short = session.upload_blob().unwrap();
    short.push(b"tail").unwrap();
    short.flush().unwrap();
    assert_eq!(short.durable_len(), 0);
    let zero = short.lease();
    drop((short, writer, session));
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .census()
            .unwrap()
            .blob_staging_leases,
        0
    );
    home.close().unwrap();
    drop(home);
    disk.crash();
    let home = open_on(RamMedia::new(&disk), config());
    let session = home.session(who).unwrap();
    let short = worth_query_host::BlobUpload::resume(&session, zero).unwrap();
    assert_eq!(short.durable_len(), 0);
    short.abort().unwrap();
    let id = saved.decode().unwrap();
    let mut writer = worth_query_host::BlobUpload::resume(&session, id).unwrap();
    assert_eq!(writer.durable_len(), bytes.len() as u64);
    writer.push(b"final").unwrap();
    let vault = vault_with(&session, writer.commit().unwrap());
    assert_eq!(
        read_all(&session, vault),
        [bytes.as_slice(), b"final"].concat()
    );
    let direct = vault_with(
        &session,
        upload(&session, &[bytes.as_slice(), b"final"].concat()),
    );
    let pin = session.pin().unwrap();
    let reference = |key: EntityRef<Vault>| pin.view(key).unwrap().drawing;
    assert_eq!(reference(direct), reference(vault));
}

#[test]
fn overwritten_content_and_the_redo_future_remain_reachable_across_sweeps() {
    let (home, owner) = editor_home();
    let vault = vault_with(&owner, upload(&owner, b"old"));
    attach(&owner, vault, upload(&owner, b"new"), None)
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(sweep(&home).objects_removed, 0);
    owner.history().undo(&owner.branch_head().unwrap()).unwrap();
    assert_eq!(read_all(&owner, vault), b"old");
    assert_eq!(sweep(&home).objects_removed, 0);
    owner.history().redo(&owner.branch_head().unwrap()).unwrap();
    assert_eq!(read_all(&owner, vault), b"new");
}

#[test]
fn active_io_keeps_close_waiting_while_parked_logs_do_not() {
    let (home, owner) = editor_home();
    let vault = vault_with(&owner, upload(&owner, b"read"));
    let reader = owner.open_blob(vault, Vault::DRAWING).unwrap().unwrap();
    let writer = owner.upload_blob().unwrap();
    drop(owner);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .census()
            .unwrap()
            .blob_staging_leases,
        2
    );
    assert!(home.close().is_err());
    drop(writer);
    assert!(home.close().is_err());
    drop(reader);
    home.close().unwrap();
}

#[test]
fn a_ticket_cannot_cross_homes_even_when_the_owner_and_lease_numbers_match() {
    use super::fixture::{issuer, Invoice};
    use worth_query_host::HomeId;
    use worth_query_open::{CursorKey, HomeConfig};
    let (_, owner) = editor_home();
    let config = HomeConfig::new(
        HomeId::from_bytes([19; 16]),
        clock(),
        CursorKey::new([9; 32]),
    )
    .action_issuer::<Invoice, _>(issuer());
    let home = open_on(RamMedia::new(&RamDisk::new()), config);
    let other = home.session(principal(&home, "editor", EDITOR)).unwrap();
    assert_eq!(owner.principal(), other.principal());
    let foreign = upload(&owner, b"source");
    let local = upload(&other, b"local");
    let vault = vault_with(&other, upload(&other, b"base"));
    assert!(attach(&other, vault, foreign, None).is_err());
    attach(&other, vault, local, None)
        .unwrap()
        .executed()
        .unwrap();
    assert_eq!(read_all(&other, vault), b"local");
}

#[test]
fn a_concurrent_spend_on_another_row_refuses_the_stale_draft() {
    let hooks = CadHooks::default();
    let home = open_on_with_hooks(RamMedia::new(&RamDisk::new()), config(), hooks.clone());
    let who = principal(&home, "owner", OWNER);
    let owner = home.session(who).unwrap();
    let first = vault_with(&owner, upload(&owner, b"one"));
    let second = vault_with(&owner, upload(&owner, b"two"));
    let id = upload(&owner, b"once");
    let stale = std::thread::scope(|scope| {
        let attaching = scope.spawn(|| {
            owner.act(Run::fresh(AttachVaultBlob {
                vault: first,
                staged: staged_bytes(id),
                pause: true,
            }))
        });
        hooks.blob_attach_pause.wait_entered();
        let other = home.session(who).unwrap();
        attach(&other, second, id, None)
            .unwrap()
            .executed()
            .unwrap();
        hooks.blob_attach_pause.release();
        attaching.join().unwrap()
    });
    assert!(stale.is_err());
    assert_eq!(read_all(&owner, first), b"one");
    assert_eq!(read_all(&owner, second), b"once");
}

#[test]
fn expiry_reports_remaining_work_until_the_last_batch_retires() {
    let time = clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(time.clone()));
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    for byte in 0..65 {
        upload(&owner, &[byte]);
    }
    time.advance(Duration::from_secs(86400)).unwrap();
    let first = sweep(&home);
    assert!(first.more_remaining);
    assert_eq!(first.objects_removed, 64);
    let last = sweep(&home);
    assert!(!last.more_remaining);
    assert_eq!(last.objects_removed, 1);
}

mod reclamation;
