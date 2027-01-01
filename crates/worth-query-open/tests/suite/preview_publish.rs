//! End-to-end `Session::with` + `ProposedWorld::publish` settles
//! once and persists across crash/reopen, refuses stale heads and revoked
//! authority cleanly, and `TailFence::WalDurable` commits persist and expose
//! snapshots on demand via `Home::fence_tail`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity, WorthProducer,
};
use worth_query_host::{Draft, Error, Home, Proposal};
use worth_query_open::{
    CursorKey, DirectoryMode, HomeConfig, ManualClock, RamDisk, RamMedia, TailFence,
};

use super::fixture::{clock, principal, EDITOR, HOME};

#[derive(WorthEntity)]
#[worth(name = "cad.preview.part")]
pub struct PreviewPart {
    pub tag: i64,
}

#[derive(WorthProducer)]
#[worth(name = "cad.preview.mesh", subject = PreviewPart, output = Vec<u8>, reads(PreviewPart::TAG))]
pub struct PreviewMesh;

#[derive(Clone, Default)]
pub struct PreviewHooks {
    pub panic_on_apply: Arc<AtomicBool>,
    pub refuse_on_apply: Arc<AtomicBool>,
}

#[worth_query_host::action(
    name = "cad.preview.program.insert_preview_part",
    writes(PreviewPart),
    with = PreviewHooks
)]
pub fn insert_preview_part(
    d: &mut Draft<'_, PreviewCad, InsertPreviewPart>,
    hooks: &PreviewHooks,
    scope: Option<u64>,
    tag: i64,
) -> Result<EntityRef<PreviewPart>, Error> {
    if hooks.panic_on_apply.load(Ordering::SeqCst) {
        panic!("replay unexpectedly drafted");
    }
    if hooks.refuse_on_apply.load(Ordering::SeqCst) {
        return Err(Error::release_unavailable());
    }
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(PreviewPart { tag }),
        None => d.insert(PreviewPart { tag }),
    }
}

#[worth_query_host::action(
    name = "cad.preview.program.set_preview_part_tag",
    writes(PreviewPart::TAG)
)]
pub fn set_preview_part_tag(
    d: &mut Draft<'_, PreviewCad, SetPreviewPartTag>,
    row: EntityRef<PreviewPart>,
    value: i64,
) -> Result<(), Error> {
    d.set(row, PreviewPart::TAG, value)
}

#[worth_query_host::action(name = "cad.preview.program.delete_preview_part", writes(PreviewPart))]
pub fn delete_preview_part(
    d: &mut Draft<'_, PreviewCad, DeletePreviewPart>,
    row: EntityRef<PreviewPart>,
) -> Result<(), Error> {
    d.delete(row)
}

#[worth_query_host::action(name="cad.preview.program.import",once_per=delivery,writes(PreviewPart))]
pub fn import_part(
    d: &mut Draft<'_, PreviewCad, ImportPart>,
    delivery: u64,
    tag: i64,
) -> Result<EntityRef<PreviewPart>, Error> {
    let _ = delivery;
    d.insert(PreviewPart { tag })
}

worth_program! {
    pub struct PreviewCad;
    name: "cad.preview.program",
    version: 1,



    resources: [PreviewHooks],
    declare: [
        PreviewPart, PreviewMesh,
        ManualImport, DeliverTag, ImportPart, InsertPreviewPart, SetPreviewPartTag, DeletePreviewPart
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn host_config() -> HomeConfig {
    HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]))
}

pub(super) fn open_ram(disk: &RamDisk, calls: Arc<AtomicUsize>) -> Home<PreviewCad> {
    open_ram_with_hooks(disk, calls, PreviewHooks::default())
}

pub(super) fn open_ram_with_hooks(
    disk: &RamDisk,
    calls: Arc<AtomicUsize>,
    hooks: PreviewHooks,
) -> Home<PreviewCad> {
    open_with_hooks(RamMedia::new(disk), host_config(), calls, hooks).unwrap()
}

pub(super) fn open_clocked(
    disk: &RamDisk,
    clock: &Arc<ManualClock>,
    calls: Arc<AtomicUsize>,
) -> Home<PreviewCad> {
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([7; 32]));
    open_with_hooks(RamMedia::new(disk), config, calls, PreviewHooks::default()).unwrap()
}

pub(super) fn open_media(
    media: RamMedia,
    calls: Arc<AtomicUsize>,
) -> Result<Home<PreviewCad>, Error> {
    open_with_hooks(media, host_config(), calls, PreviewHooks::default())
}

fn open_with_hooks(
    media: RamMedia,
    config: HomeConfig,
    calls: Arc<AtomicUsize>,
    hooks: PreviewHooks,
) -> Result<Home<PreviewCad>, Error> {
    let (home, _) = worth_query_open::HomeBuilder::new(media, config)
        .provide(hooks)
        .bind_producer::<PreviewMesh>(move |reads, part| {
            calls.fetch_add(1, Ordering::SeqCst);
            let tag = reads.read_field(part, PreviewPart::TAG)?;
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
fn session_prepare_and_publish_settles_once_and_persists() {
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = open_ram(&disk, calls.clone());
    let actor = principal(&home, "editor", EDITOR);
    let session = home.session(actor).unwrap();

    let ((part, preview_mesh), staged) = session
        .with((
            &session
                .plan(InsertPreviewPart {
                    scope: None,
                    tag: 17,
                })
                .unwrap(),
            None,
        ))
        .and_then(|proposal| {
            proposal.inspect(|part, snap| {
                let mesh = snap.output::<PreviewMesh>(*part)?.unwrap();
                Ok((*part, mesh))
            })
        })
        .and_then(Proposal::settled)
        .unwrap();

    assert_eq!(preview_mesh, vec![17; 20 << 10]);
    assert_eq!(calls.load(Ordering::SeqCst), 1, "with settles once");

    let landed_part = staged.publish().unwrap();
    assert_eq!(landed_part, part);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "publish must not re-run producers"
    );

    let snap = session.pin().unwrap();
    assert_eq!(
        snap.output::<PreviewMesh>(part).unwrap(),
        Some(vec![17; 20 << 10])
    );
    drop(snap);
    drop(session);
    drop(home);
    disk.crash();

    let reopened = open_ram(&disk, calls);
    let snap = reopened.session(actor).unwrap().pin().unwrap();
    assert_eq!(
        snap.output::<PreviewMesh>(part).unwrap(),
        Some(vec![17; 20 << 10])
    );
}

#[test]
fn sibling_proposals_compare_private_rows_and_land_only_the_inspected_one() {
    let calls = Arc::new(AtomicUsize::new(0));
    let home = open_ram(&RamDisk::new(), calls.clone());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let row = s
        .act(InsertPreviewPart {
            scope: None,
            tag: 1,
        })
        .unwrap();
    let (_, first) = s
        .with(SetPreviewPartTag { row, value: 2 })
        .unwrap()
        .settled()
        .unwrap();
    let (_, second) = s
        .with(SetPreviewPartTag { row, value: 3 })
        .unwrap()
        .settled()
        .unwrap();
    assert_eq!(second.diff(&first).unwrap().rows[0].entity, row.id());
    let shown = second.inspect(|view| Ok(view.row(row)?.tag)).unwrap();
    assert_eq!(shown, 3);
    second.publish().unwrap();
    assert_eq!(s.pin().unwrap().row(row).unwrap().tag, shown);
    assert_eq!(first.publish().unwrap_err().code(), "REL_HEAD_MOVED");
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[test]
fn session_publish_refuses_stale_head_and_revoked_authority() {
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let home = open_ram(&disk, calls.clone());
    let admin = principal(&home, "admin", EDITOR);
    let actor = principal(&home, "actor", EDITOR);

    let admin_sess = home.session(admin).unwrap();
    let seed = admin_sess
        .act(InsertPreviewPart {
            scope: None,
            tag: 1,
        })
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let before = admin_sess.at(admin_sess.pin().unwrap().commit()).unwrap();
    admin_sess.branches().create("comparison").unwrap();
    let sibling = admin_sess.branch("comparison").unwrap();
    // Case 1: concurrent head move refuses without re-settling.
    let (_, staged_head) = admin_sess
        .with((
            &admin_sess
                .plan(SetPreviewPartTag {
                    row: seed,
                    value: 2,
                })
                .unwrap(),
            None,
        ))
        .and_then(|proposal| proposal.inspect(|_, _| Ok(())))
        .and_then(Proposal::settled)
        .unwrap();
    let tag = |world: &worth_query_host::World<PreviewCad>| {
        world.inspect(|v| Ok(v.row(seed)?.tag)).unwrap()
    };
    assert_eq!([tag(&before), tag(&sibling), tag(&staged_head)], [1, 1, 2]);
    assert!(before.diff(&sibling).unwrap().is_empty());
    assert_eq!(staged_head.diff(&before).unwrap().rows[0].entity, seed.id());
    assert_eq!(before.diff(&staged_head).unwrap().rows[0].entity, seed.id());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    admin_sess
        .act(SetPreviewPartTag {
            row: seed,
            value: 3,
        })
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    let err = staged_head.publish().unwrap_err();
    assert_eq!(err.code(), "REL_HEAD_MOVED");
    assert_eq!(admin_sess.pin().unwrap().row(seed).unwrap().tag, 3);
    assert_eq!(calls.load(Ordering::SeqCst), 3);

    // Case 2: actor deactivated before publish refuses without re-settling.
    let user = home.session(actor).unwrap();
    let (_, staged_auth) = user
        .with((
            &user
                .plan(SetPreviewPartTag {
                    row: seed,
                    value: 4,
                })
                .unwrap(),
            None,
        ))
        .and_then(|proposal| proposal.inspect(|_, _| Ok(())))
        .and_then(Proposal::settled)
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .deactivate_principal(actor)
        .unwrap();

    assert!(staged_auth
        .inspect::<()>(|_| panic!("revoked reader"))
        .is_err());
    let outcome = staged_auth.publish();
    assert!(
        matches!(outcome, Err(ref error) if error.code()=="HOST_RELEASE_UNAVAILABLE")
            || matches!(&outcome, Err(err) if !err.is_fatal()),
        "expected S8 Withheld or typed authority refusal, got {outcome:?}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    assert_eq!(admin_sess.pin().unwrap().view(seed).unwrap().tag, 3);
}

#[test]
fn wal_durable_home_commits_persist_and_fence_tail_for_read_only_snapshots() {
    let dir = scratch_dir("wal-durable-host");
    let config = host_config().storage(worth_query_open::StoragePolicy {
        tail_fence: TailFence::WalDurable,
        ..Default::default()
    });
    let (home, _) = worth_query_open::HomeBuilder::<PreviewCad>::directory(
        &dir,
        DirectoryMode::CreateOnly,
        config.clone(),
    )
    .provide(PreviewHooks::default())
    .bind_producer::<PreviewMesh>(|reads, part| {
        let tag = reads.read_field(part, PreviewPart::TAG)?;
        Ok(vec![u8::try_from(tag).unwrap(); 64])
    })
    .open()
    .unwrap();

    let actor = principal(&home, "editor", EDITOR);
    let sess = home.session(actor).unwrap();
    let part = sess
        .act(InsertPreviewPart {
            scope: None,
            tag: 42,
        })
        .unwrap();

    // Fence durable_tail on demand so an external read-only snapshot observes the commit.
    let fenced = worth_query_ops::OpsHome::new(&home).fence_tail().unwrap();
    assert!(fenced >= 1);

    let ro = worth_query_open::HomeBuilder::<PreviewCad>::directory(
        &dir,
        DirectoryMode::ExistingOnly,
        config,
    )
    .provide(PreviewHooks::default())
    .bind_producer::<PreviewMesh>(|reads, part| {
        let tag = reads.read_field(part, PreviewPart::TAG)?;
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

#[test]
fn once_per_returns_the_original_identity_across_reopen_and_rejects_changed_input() {
    use worth_query_host::{IdempotencyKey, Refused};
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let request = |tag| ImportPart { delivery: 51, tag };
    let (who, original) = {
        let home = open_ram(&disk, calls.clone());
        let who = principal(&home, "editor", EDITOR);
        let session = home.session(who).unwrap();
        let plan = session.plan(request(8)).unwrap();
        assert_ne!(plan.intent(), session.plan(request(9)).unwrap().intent());
        let original = session.act(request(8)).unwrap();
        let head = session.branch_head().unwrap();
        assert_eq!(session.execute(&plan, None).unwrap(), original);
        assert_eq!(
            session
                .act_keyed(IdempotencyKey::unbounded([7; 32]), request(8))
                .unwrap(),
            original
        );
        assert_eq!(head, session.branch_head().unwrap());
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        (who, original)
    };
    disk.crash();
    let home = open_ram(&disk, calls);
    let session = home.session(who).unwrap();
    assert_eq!(session.act(request(8)).unwrap(), original);
    assert!(matches!(
        session
            .act(request(9))
            .map_err(worth_query_host::Refused::from),
        Err(Refused::IdempotencyConflict { .. })
    ));
    assert_eq!(session.pin().unwrap().view(original).unwrap().tag, 8);
}

#[test]
fn once_per_delivery_is_private_to_the_acting_principal() {
    let home = open_ram(&RamDisk::new(), Arc::new(AtomicUsize::new(0)));
    let first = home.session(principal(&home, "first", EDITOR)).unwrap();
    let second = home.session(principal(&home, "second", EDITOR)).unwrap();
    let request = |tag| ImportPart { delivery: 51, tag };
    let plan = first.plan(request(8)).unwrap();
    assert!(
        second.execute(&plan, None).is_err(),
        "implicit actor changed"
    );
    let a = first.act(request(8)).unwrap();
    let b = second.act(request(9)).unwrap();
    assert_ne!(a, b);
    assert_eq!(second.act(request(9)).unwrap(), b);
    assert_eq!(first.act(request(8)).unwrap(), a);
}

#[test]
fn transferred_explicit_subject_scopes_once_per_to_executor() {
    let home = open_ram(&RamDisk::new(), Arc::default());
    let first = home.session(principal(&home, "first", EDITOR)).unwrap();
    let second = home.session(principal(&home, "second", EDITOR)).unwrap();
    let row = first
        .act(ImportPart {
            delivery: 1,
            tag: 1,
        })
        .unwrap();
    let input = || DeliverTag {
        row,
        delivery: 91,
        value: 8,
    };
    let plan = first.plan(input()).unwrap();
    second.execute(&plan, None).unwrap();
    second.act(SetPreviewPartTag { row, value: 9 }).unwrap();
    second.act(input()).unwrap();
    assert_eq!(second.pin().unwrap().row(row).unwrap().tag, 9);
    first.act(input()).unwrap();
    assert_eq!(first.pin().unwrap().row(row).unwrap().tag, 8);
}
#[worth_query_host::action(name="cad.preview.program.deliver",subject=row,once_per=delivery,writes(PreviewPart::TAG))]
pub fn deliver_tag(
    d: &mut Draft<'_, PreviewCad, DeliverTag>,
    row: EntityRef<PreviewPart>,
    delivery: u64,
    value: i64,
) -> Result<(), Error> {
    let _ = delivery;
    d.set(row, PreviewPart::TAG, value)
}
#[test]
fn replay_through_with_returns_the_original_answer() {
    let home = open_ram(&RamDisk::new(), Arc::default());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let input = || ImportPart {
        delivery: 2,
        tag: 3,
    };
    let made = s.act(input()).unwrap();
    assert!(matches!(s.with(input()),Ok(Proposal::Answered(answer)) if answer==made));
    assert_eq!(s.act(input()).unwrap(), made);
}

#[derive(worth_query_decl::WorthAction)]
#[worth(name = "cad.preview.program.manual", writes(PreviewPart))]
pub struct ManualImport {
    delivery: u64,
}
impl worth_query_host::InstalledAction<PreviewCad> for ManualImport {
    type Made = ();
    type Refusal = Error;
    fn once_per(&self) -> Result<Option<Vec<u8>>, Error> {
        Ok(Some(self.delivery.to_le_bytes().to_vec()))
    }
    fn apply(
        d: &mut Draft<'_, PreviewCad, Self>,
        _: Self,
        _: &<PreviewCad as worth_query_decl::lowering::ProgramScope>::Resources,
    ) -> Result<(), Error> {
        d.insert(PreviewPart { tag: 1 }).map(drop)
    }
}
#[test]
fn once_per_action_cannot_enter_a_batch_through_a_manual_impl() {
    let home = open_ram(&RamDisk::new(), Arc::default());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let before = s.branch_head().unwrap();
    let failure = s
        .batch(worth_query_host::batch![ManualImport { delivery: 1 }])
        .unwrap_err();
    assert_eq!(failure.batch_item().unwrap().0, 0);
    assert_eq!(s.branch_head().unwrap(), before);
}
#[test]
fn no_op_receipt_does_not_consume_the_first_publication() {
    let home = open_ram(&RamDisk::new(), Arc::default());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let row = s
        .act(ImportPart {
            delivery: 4,
            tag: 1,
        })
        .unwrap();
    let (_, receipt) = s
        .observe_publication(|w| {
            w.act(SetPreviewPartTag { row, value: 1 })?;
            w.act(SetPreviewPartTag { row, value: 2 })
        })
        .unwrap();
    assert_eq!(receipt.unwrap().commit(), Some(s.pin().unwrap().commit()));
}

#[test]
fn once_per_action_requires_its_own_publication_outside_signed_merges() {
    let home = open_ram(&RamDisk::new(), Arc::default());
    let s = home
        .session(principal(&home, "editor", super::fixture::OWNER))
        .unwrap();
    let fork = s.branches().create("source").unwrap();
    s.branches().switch(fork).unwrap();
    s.act(ImportPart {
        delivery: 1,
        tag: 7,
    })
    .unwrap();
    s.branches().switch(worth_query_host::MAIN).unwrap();
    let review = s
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert!(review
        .land_with(ImportPart {
            delivery: 2,
            tag: 8
        })
        .is_err());
}

#[test]
fn once_per_cannot_be_composed_by_writes_from() {
    #[derive(worth_query_decl::WorthAction)]
    #[worth(name = "cad.preview.compose", writes_from(ImportPart))]
    struct Compose {}
    worth_program! {
        struct Composition;
        name:"cad.preview.composition",
        declare:[PreviewPart,ImportPart,Compose],
        authorization:BranchAuthorization::all_from(RebacPolicy::new()),
    }
    let error = worth_query_decl::ProgramDecl::of::<Composition>().unwrap_err();
    assert!(error.to_string().contains("once_per"), "{error}");
}
