//! Only a staged attachment can introduce blob content into a field.

use super::fixture::{
    clock, config, config_at, editor_home, entrant, open_on, principal, text, Cad, Drawing, Edit,
    Vault, EDITOR, OWNER, VIEWER,
};
use std::io::{Read, Seek, SeekFrom};
use std::time::Duration;
use worth_query_decl::{BlobField, EntityRef, FieldType};
use worth_query_host::{
    Acted, BlobRef, Error, Home, RamDisk, RamMedia, ReclaimLimits, Run, RunKey, Session,
    StagedBlobId, Value, MAIN,
};

mod forks;
mod pinned_reads;
mod replacements;
mod retained_readers;

const CHUNK: usize = 64 * 1024;

fn empty() -> Vault {
    Vault {
        label: text("v"),
        pin: None,
        drawing: None,
    }
}

fn upload(session: &Session<Cad>, bytes: &[u8]) -> StagedBlobId {
    let mut writer = session.blobs().writer().unwrap();
    writer.push(bytes).unwrap();
    writer.commit().unwrap()
}

fn vault_with(session: &Session<Cad>, drawing: StagedBlobId) -> EntityRef<Vault> {
    session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |draft| {
            let id = draft.insert(empty())?;
            draft.attach_blob(id, Vault::DRAWING, drawing)?;
            Ok(id)
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn attach(
    session: &Session<Cad>,
    vault: EntityRef<Vault>,
    id: StagedBlobId,
    run: Run,
) -> Result<Acted<()>, Error> {
    session.act::<Edit, _>(run, vault.id(), None, |draft| {
        draft.attach_blob(vault, Vault::DRAWING, id)
    })
}

fn bytes(mut reader: worth_query_host::BlobReader) -> Vec<u8> {
    let mut read = Vec::new();
    reader.read_to_end(&mut read).unwrap();
    read
}

fn read_all(session: &Session<Cad>, vault: EntityRef<Vault>) -> Vec<u8> {
    let blobs = session.blobs();
    bytes(blobs.open(vault, Vault::DRAWING).unwrap().unwrap())
}

fn sweep(home: &Home<Cad>) -> worth_query_host::ReclaimReport {
    home.storage()
        .reclaim_within_budget(ReclaimLimits::UNBOUNDED)
        .unwrap()
}

#[test]
fn a_blob_opens_only_through_a_disclosed_field_and_seeks() {
    let (home, editor) = editor_home();
    let vault = vault_with(&editor, upload(&editor, b"outline of the bracket"));
    let mut reader = editor.blobs().open(vault, Vault::DRAWING).unwrap().unwrap();
    assert_eq!(reader.len(), 22);
    reader.seek(SeekFrom::Start(11)).unwrap();
    let mut tail = String::new();
    reader.read_to_string(&mut tail).unwrap();
    assert_eq!(tail, "the bracket");
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let withheld = viewer.blobs().open(vault, Vault::DRAWING).map(|_| ());
    assert!(matches!(
        withheld,
        Err(Error::Withheld { field: "drawing" })
    ));
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    let hidden = stranger.blobs().open(vault, Vault::DRAWING).map(|_| ());
    assert!(matches!(hidden, Err(Error::NotFound(_))));
}

#[test]
fn foreign_and_absent_tickets_refuse_identically_without_spending_custody() {
    let (home, owner) = editor_home();
    let other = home.session(principal(&home, "other", EDITOR)).unwrap();
    let vault = vault_with(&owner, upload(&owner, b"before"));
    let private = upload(&owner, b"private");
    let absent = upload(&owner, b"aborted");
    owner.blobs().abort_staged(absent).unwrap();
    let refused = |id| {
        let error = attach(&other, vault, id, Run::Fresh).unwrap_err();
        assert_eq!(error.spec().code, "STORE_LEASE_MISSING");
        (error.to_string(), format!("{error:?}"))
    };
    assert_eq!(refused(private), refused(absent));
    assert!(other.blobs().abort_staged(private).is_err());
    assert_eq!(read_all(&owner, vault), b"before");
    attach(&owner, vault, private, Run::Fresh)
        .unwrap()
        .executed()
        .unwrap();
    assert_eq!(read_all(&owner, vault), b"private");
    let mut writer = owner.blobs().writer().unwrap();
    writer.push(&vec![4; CHUNK]).unwrap();
    let lease = writer.lease();
    drop(writer);
    assert!(other.blobs().resume(lease).is_err());
    assert!(other.blobs().abort_staged(lease).is_err());
    owner.blobs().abort_staged(lease).unwrap();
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
    let refused = owner.act::<Edit, _>(Run::Fresh, who, None, |draft| {
        draft.attach_blob(vault, Vault::DRAWING, id)?;
        draft.insert(empty())?;
        draft.insert(empty())
    });
    assert!(
        matches!(refused, Err(Error::Invariant { .. })),
        "{refused:?}"
    );
    let cleared = owner.act::<Edit, _>(Run::Fresh, who, None, |draft| {
        draft.attach_blob(vault, Vault::DRAWING, id)?;
        draft.clear(vault, Vault::DRAWING)
    });
    assert!(cleared.is_err());
    assert_eq!(read_all(&owner, vault), b"initial");
    assert_eq!(sweep(&home).objects_removed, 0);
    let run = Run::Keyed {
        key: RunKey::unbounded([8; 32]),
        request: [9; 32],
    };
    attach(&owner, vault, id, run).unwrap().executed().unwrap();
    assert!(attach(&owner, vault, id, Run::Fresh).is_err());
    drop((owner, home));
    disk.crash();
    let home = open_on(RamMedia::new(&disk), config());
    let owner = home.session(who).unwrap();
    assert!(matches!(
        attach(&owner, vault, id, run),
        Ok(Acted::Replayed { .. })
    ));
    assert!(owner.blobs().abort_staged(id).is_err());
    assert_eq!(read_all(&owner, vault), b"replacement");
}

#[test]
fn a_decoded_reference_cannot_authorize_an_insert_or_field_write() {
    let (_home, session) = editor_home();
    let vault = vault_with(&session, upload(&session, b"real"));
    let forged = Value::blob(BlobRef::new([7; 32], [8; 32], 4));
    let drawing = BlobField::<Drawing>::from_value(&forged).unwrap();
    let subject = session.principal();
    assert!(session
        .act::<Edit, _>(Run::Fresh, subject, None, |draft| {
            draft.insert(Vault {
                drawing: Some(drawing),
                ..empty()
            })
        })
        .is_err());
    assert!(session
        .act::<Edit, _>(Run::Fresh, subject, None, |draft| {
            draft.set(vault, Vault::DRAWING, Some(drawing))
        })
        .is_err());
    assert_eq!(read_all(&session, vault), b"real");
}

#[test]
fn expiry_at_seal_refuses_and_releases_both_parked_chunks_and_finished_objects() {
    let time = clock();
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(time.clone()));
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    let vault = vault_with(&owner, upload(&owner, b"keep"));
    let id = upload(&owner, b"expired");
    let mut parked = owner.blobs().writer().unwrap();
    parked.push(&vec![4; CHUNK]).unwrap();
    let lease = parked.lease();
    drop(parked);
    let expired = owner.act::<Edit, _>(Run::Fresh, vault.id(), None, |draft| {
        draft.attach_blob(vault, Vault::DRAWING, id)?;
        time.advance(Duration::from_secs(86400)).unwrap();
        Ok(())
    });
    assert_eq!(expired.unwrap_err().spec().code, "STORE_LEASE_MISSING");
    assert!(owner.blobs().resume(lease).is_err());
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
    let mut writer = session.blobs().writer().unwrap();
    let bytes: Vec<_> = (0..80u8).flat_map(|byte| vec![byte; CHUNK]).collect();
    writer.push(&bytes).unwrap();
    writer.push(b"lost tail").unwrap();
    assert!(writer.durable_len() < writer.len());
    writer.flush().unwrap();
    assert_eq!(writer.durable_len(), bytes.len() as u64);
    let saved = worth_query_decl::encode_column(&writer.lease()).unwrap();
    let mut short = session.blobs().writer().unwrap();
    short.push(b"tail").unwrap();
    short.flush().unwrap();
    assert_eq!(short.durable_len(), 0);
    let zero = short.lease();
    drop((short, writer, session));
    assert_eq!(home.census().unwrap().blob_staging_leases, 0);
    home.close().unwrap();
    drop(home);
    disk.crash();
    let home = open_on(RamMedia::new(&disk), config());
    let session = home.session(who).unwrap();
    let short = session.blobs().resume(zero).unwrap();
    assert!(short.is_empty());
    short.abort().unwrap();
    let id = saved.decode().unwrap();
    let mut writer = session.blobs().resume(id).unwrap();
    assert_eq!(writer.len(), bytes.len() as u64);
    assert_eq!(writer.durable_len(), writer.len());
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
    attach(&owner, vault, upload(&owner, b"new"), Run::Fresh)
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(sweep(&home).objects_removed, 0);
    owner
        .history()
        .undo(&owner.expected_head().unwrap())
        .unwrap();
    assert_eq!(read_all(&owner, vault), b"old");
    assert_eq!(sweep(&home).objects_removed, 0);
    owner
        .history()
        .redo(&owner.expected_head().unwrap())
        .unwrap();
    assert_eq!(read_all(&owner, vault), b"new");
}

#[test]
fn active_io_keeps_close_waiting_while_parked_logs_do_not() {
    let (home, owner) = editor_home();
    let vault = vault_with(&owner, upload(&owner, b"read"));
    let reader = owner.blobs().open(vault, Vault::DRAWING).unwrap().unwrap();
    let writer = owner.blobs().writer().unwrap();
    drop(owner);
    assert_eq!(home.census().unwrap().blob_staging_leases, 2);
    assert!(home.close().is_err());
    drop(writer);
    assert!(home.close().is_err());
    drop(reader);
    home.close().unwrap();
}

#[test]
fn a_ticket_cannot_cross_homes_even_when_the_owner_and_lease_numbers_match() {
    use super::fixture::{issuer, Invoice};
    use worth_query_host::{CursorKey, HomeConfig, HomeId};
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
    assert!(attach(&other, vault, foreign, Run::Fresh).is_err());
    attach(&other, vault, local, Run::Fresh)
        .unwrap()
        .executed()
        .unwrap();
    assert_eq!(read_all(&other, vault), b"local");
}

#[test]
fn a_concurrent_spend_on_another_row_refuses_the_stale_draft() {
    let (_home, owner) = editor_home();
    let first = vault_with(&owner, upload(&owner, b"one"));
    let second = vault_with(&owner, upload(&owner, b"two"));
    let id = upload(&owner, b"once");
    let stale = owner.act::<Edit, _>(Run::Fresh, first.id(), None, |draft| {
        draft.attach_blob(first, Vault::DRAWING, id)?;
        attach(&owner, second, id, Run::Fresh)?.executed()?;
        Ok(())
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

#[test]
fn upload_custody_and_reclaim_limits_advance_on_separate_turns() {
    use worth_query_host::{MaintenancePolicy, TickSpan};
    let time = clock();
    let policy = MaintenancePolicy {
        upload_custody: TickSpan::from_secs(2).unwrap(),
        expired_uploads: std::num::NonZeroUsize::MIN,
        cadence: TickSpan::from_secs(2).unwrap(),
        continuation: TickSpan::from_millis(5).unwrap(),
        blobs: ReclaimLimits::new(1, u64::MAX),
        ..Default::default()
    };
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config_at(time.clone()).maintenance(policy),
    );
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    for byte in 0..3 {
        upload(&owner, &[byte]);
    }
    let mut work = home.home_work(|| {}).unwrap();
    let never = |error: &Error| panic!("{error}");
    assert!(work.advance(None, &never).unwrap().is_empty());
    time.advance(Duration::from_millis(1999)).unwrap();
    assert_eq!(sweep(&home).objects_removed, 0);
    time.advance(Duration::from_millis(1)).unwrap();
    let (job, run) = work.advance(None, &never).unwrap().pop().unwrap();
    work.complete(job, run(), &never).unwrap();
    assert!(work.advance(None, &never).unwrap().is_empty());
    assert_eq!(
        work.wake_in(home.clock().unwrap()),
        Some(Duration::from_millis(5))
    );
    let second = sweep(&home);
    assert!(second.more_remaining);
    assert_eq!(second.objects_removed, 1);
    assert_eq!(second.chunks_removed, 2);
    let last = sweep(&home);
    assert!(!last.more_remaining);
    assert_eq!(last.objects_removed, 1);
}

#[test]
fn a_foreground_commit_does_not_accelerate_an_oversized_blob_retry() {
    use super::fixture::ParkedReads;
    use worth_query_host::{MaintenancePolicy, TickSpan};

    let time = clock();
    let policy = MaintenancePolicy {
        blobs: ReclaimLimits::new(64, 1),
        cadence: TickSpan::from_secs(2).unwrap(),
        ..Default::default()
    };
    let (media, parked) = ParkedReads::of(&RamDisk::new(), |_, _| false);
    let home = open_on(media, config_at(time.clone()).maintenance(policy));
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    let garbage = upload(&owner, b"larger than the deletion budget");
    owner.blobs().abort_staged(garbage).unwrap();
    let mut work = home.home_work(|| {}).unwrap();
    let never = |error: &Error| panic!("{error}");
    assert!(work.advance(None, &never).unwrap().is_empty());
    time.advance(Duration::from_secs(2)).unwrap();
    let (job, run) = work.advance(None, &never).unwrap().pop().unwrap();
    parked.park_next_page_write();
    let result = std::thread::scope(|scope| {
        let collecting = scope.spawn(run);
        parked.arrived();
        let edit = owner.act::<Edit, _>(Run::Fresh, owner.principal(), None, |draft| {
            draft.insert(empty())
        });
        parked.resume();
        edit.and_then(Acted::executed).unwrap();
        collecting.join().unwrap()
    });
    work.complete(job, result, &never).unwrap();
    assert!(work.advance(None, &never).unwrap().is_empty());
    assert_eq!(
        work.wake_in(home.clock().unwrap()),
        Some(Duration::from_secs(2))
    );
    let blocked = home.storage().reclaim_within_budget(policy.blobs).unwrap();
    assert!(blocked.more_remaining);
    assert_eq!((blocked.objects_removed, blocked.chunks_removed), (0, 0));
    assert_eq!(sweep(&home).objects_removed, 1);
}

#[test]
fn retiring_empty_uploads_alone_resumes_until_custody_is_clear() {
    use worth_query_host::{MaintenancePolicy, TickSpan};
    let time = clock();
    let policy = MaintenancePolicy {
        upload_custody: TickSpan::from_secs(2).unwrap(),
        expired_uploads: std::num::NonZeroUsize::MIN,
        cadence: TickSpan::from_secs(2).unwrap(),
        ..Default::default()
    };
    let home = open_on(
        RamMedia::new(&RamDisk::new()),
        config_at(time.clone()).maintenance(policy),
    );
    let owner = home.session(principal(&home, "owner", OWNER)).unwrap();
    // Neither parked writer has produced an object or a chunk.
    for _ in 0..2 {
        drop(owner.blobs().writer().unwrap());
    }
    let mut work = home.home_work(|| {}).unwrap();
    let never = |error: &Error| panic!("{error}");
    assert!(work.advance(None, &never).unwrap().is_empty());
    let cadence = Duration::from_secs(2);
    let delay = Duration::from_millis(1);
    for (elapsed, next) in [(cadence, delay), (delay, cadence)] {
        time.advance(elapsed).unwrap();
        let (job, run) = work.advance(None, &never).unwrap().pop().unwrap();
        work.complete(job, run(), &never).unwrap();
        assert!(work.advance(None, &never).unwrap().is_empty());
        assert_eq!(work.wake_in(home.clock().unwrap()), Some(next));
    }
}
