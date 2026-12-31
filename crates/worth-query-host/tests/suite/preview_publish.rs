//! End-to-end `Session::prepare_preview` + `Session::publish_preview` settles
//! once and persists across crash/reopen, refuses stale heads and revoked
//! authority cleanly, and `TailFence::WalDurable` commits persist and expose
//! snapshots on demand via `Home::fence_tail`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthProducer, WorthSchema,
};
use worth_query_host::{
    Acted, CursorKey, DirectoryMode, Error, Home, HomeConfig, ManualClock, PreparedPreview,
    RamDisk, RamMedia, Run, SnapshotRead, TailFence,
};

use super::fixture::{clock, principal, EDITOR, HOME};

#[derive(WorthSchema)]
#[worth(entity = "cad.preview.part")]
pub struct PreviewPart {
    pub tag: i64,
}

#[derive(WorthProducer)]
#[worth(producer = "cad.preview.mesh", subject = PreviewPart, output = Vec<u8>, reads(PreviewPart::TAG))]
pub struct PreviewMesh;

#[derive(WorthAction)]
#[worth(action = "cad.preview.edit", writes(PreviewPart))]
pub struct PreviewEdit {}

worth_program! {
    pub struct PreviewCad;
    name: "cad.preview.program",
    version: 1,
    entities: [PreviewPart],
    actions: [PreviewEdit],
    producers: [PreviewMesh],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn host_config() -> HomeConfig {
    HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
}

pub(super) fn open_ram(disk: &RamDisk, calls: Arc<AtomicUsize>) -> Home<PreviewCad> {
    open_media(RamMedia::new(disk), calls).unwrap()
}

pub(super) fn open_clocked(
    disk: &RamDisk,
    clock: &Arc<ManualClock>,
    calls: Arc<AtomicUsize>,
) -> Home<PreviewCad> {
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    open_with(RamMedia::new(disk), config, calls).unwrap()
}

pub(super) fn open_media(
    media: RamMedia,
    calls: Arc<AtomicUsize>,
) -> Result<Home<PreviewCad>, Error> {
    open_with(media, host_config(), calls)
}

fn open_with(
    media: RamMedia,
    config: HomeConfig,
    calls: Arc<AtomicUsize>,
) -> Result<Home<PreviewCad>, Error> {
    let (home, _) = Home::builder(media, config)
        .produce::<PreviewMesh>(move |reads, part| {
            calls.fetch_add(1, Ordering::SeqCst);
            let tag = reads.field(part, PreviewPart::TAG)?;
            let byte = u8::try_from(tag.rem_euclid(251)).unwrap();
            Ok(vec![byte; 20 << 10])
        })
        .open()?;
    Ok(home)
}

fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("preview-publish")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn session_prepare_and_publish_preview_settles_once_and_persists() {
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = open_ram(&disk, calls.clone());
    let actor = principal(&home, "editor", EDITOR);
    let session = home.session(actor).unwrap();

    let ((part, preview_mesh), staged) = session
        .prepare_preview::<PreviewEdit, _, _>(
            Run::Fresh,
            session.principal(),
            None,
            |draft| draft.insert(PreviewPart { tag: 17 }),
            |part, snap| {
                let mesh = snap.produced::<PreviewMesh>(*part)?.unwrap();
                Ok((*part, mesh))
            },
        )
        .and_then(PreparedPreview::settled)
        .unwrap();

    assert_eq!(preview_mesh, vec![17; 20 << 10]);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "prepare_preview settles once"
    );

    let (landed_part, _) = session
        .publish_preview(staged)
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(landed_part, part);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "publish_preview must not re-run producers"
    );

    let snap = session.pin().unwrap();
    assert_eq!(
        snap.produced::<PreviewMesh>(part).unwrap(),
        Some(vec![17; 20 << 10])
    );
    drop(snap);
    drop(session);
    drop(home);
    disk.crash();

    let reopened = open_ram(&disk, calls);
    let snap = reopened.session(actor).unwrap().pin().unwrap();
    assert_eq!(
        snap.produced::<PreviewMesh>(part).unwrap(),
        Some(vec![17; 20 << 10])
    );
}

#[test]
fn session_publish_preview_refuses_stale_head_and_revoked_authority() {
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = open_ram(&disk, calls.clone());
    let admin = principal(&home, "admin", EDITOR);
    let actor = principal(&home, "actor", EDITOR);

    let admin_sess = home.session(admin).unwrap();
    let (seed, _) = admin_sess
        .act::<PreviewEdit, _>(Run::Fresh, admin, None, |draft| {
            draft.insert(PreviewPart { tag: 1 })
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Case 1: concurrent head move refuses without re-settling.
    let (_, staged_head) = admin_sess
        .prepare_preview::<PreviewEdit, _, _>(
            Run::Fresh,
            admin,
            None,
            |draft| draft.set(seed, PreviewPart::TAG, 2),
            |_, _| Ok(()),
        )
        .and_then(PreparedPreview::settled)
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    admin_sess
        .act::<PreviewEdit, _>(Run::Fresh, admin, None, |draft| {
            draft.set(seed, PreviewPart::TAG, 3)
        })
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    let err = admin_sess.publish_preview(staged_head).unwrap_err();
    assert!(
        !err.is_fatal(),
        "expected typed stale-head refusal, got {err:?}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    // Case 2: actor deactivated before publish refuses without re-settling.
    let user = home.session(actor).unwrap();
    let (_, staged_auth) = user
        .prepare_preview::<PreviewEdit, _, _>(
            Run::Fresh,
            actor,
            None,
            |draft| draft.set(seed, PreviewPart::TAG, 4),
            |_, _| Ok(()),
        )
        .and_then(PreparedPreview::settled)
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    home.governance().deactivate_principal(actor).unwrap();

    let outcome = user.publish_preview(staged_auth);
    assert!(
        matches!(outcome, Ok(Acted::Withheld)) || matches!(&outcome, Err(err) if !err.is_fatal()),
        "expected S8 Withheld or typed authority refusal, got {outcome:?}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    assert_eq!(admin_sess.pin().unwrap().view(seed).unwrap().tag, 3);
}

#[test]
fn wal_durable_home_commits_persist_and_fence_tail_for_read_only_snapshots() {
    let dir = scratch_dir("wal-durable-host");
    let config = host_config().storage(worth_query_host::StoragePolicy {
        tail_fence: TailFence::WalDurable,
        ..Default::default()
    });
    let (home, _) = Home::<PreviewCad>::directory(&dir, DirectoryMode::CreateOnly, config.clone())
        .produce::<PreviewMesh>(|reads, part| {
            let tag = reads.field(part, PreviewPart::TAG)?;
            Ok(vec![u8::try_from(tag).unwrap(); 64])
        })
        .open()
        .unwrap();

    let actor = principal(&home, "editor", EDITOR);
    let sess = home.session(actor).unwrap();
    let (part, _) = sess
        .act::<PreviewEdit, _>(Run::Fresh, actor, None, |draft| {
            draft.insert(PreviewPart { tag: 42 })
        })
        .and_then(Acted::executed)
        .unwrap();

    // Fence durable_tail on demand so an external read-only snapshot observes the commit.
    let fenced = home.fence_tail().unwrap();
    assert!(fenced >= 1);

    let ro = Home::<PreviewCad>::directory(&dir, DirectoryMode::ExistingOnly, config)
        .produce::<PreviewMesh>(|reads, part| {
            let tag = reads.field(part, PreviewPart::TAG)?;
            Ok(vec![u8::try_from(tag).unwrap(); 64])
        })
        .open_read_only()
        .unwrap();
    let ro_view = ro.inspect(actor).unwrap();
    assert_eq!(ro_view.view(part).unwrap().tag, 42);
    drop(ro_view);
    ro.close().unwrap();

    drop(sess);
    home.close().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
