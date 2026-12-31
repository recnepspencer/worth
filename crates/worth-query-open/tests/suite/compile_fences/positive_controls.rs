//! Positive controls paired with the `worth-query-host` compile fences.
//!
//! Running these against the public crate boundary inside `tests/suite` checks
//! the exact lawful doors without forcing `trybuild` into full `cargo build`
//! codegen and sequential per-case invocations.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Duration;
use worth_query_host::SnapshotRead;
use worth_query_ops::{OpsSessionBranchesExt, PinnedSnapshotOpsExt};

use worth_id::HomeId;
use worth_query_decl::lowering::{
    Declares, FieldRef, NoRefusal, PairProducer, Settled, WorthPairProducer,
};
use worth_query_decl::Detailed;
use worth_query_decl::{
    lowering::OpenOf, worth_program, Ability, BoundedString, BranchAuthorization, EntityId,
    EntityRef, InlineBytes, RebacPolicy, Rights, ScopeKey, Timestamp, Violation, WorthAction,
    WorthBinaryValue, WorthEntity, WorthProgram,
};
use worth_query_host::{
    ChargedBytes, Committed, Draft, Error, ExecutionBudget, Grant, GrantTarget, Home, Receipt, Run,
    Session, MAIN,
};
use worth_query_open::{
    CursorKey, HomeBuilder, HomeConfig, ManualClock, ProducerReads, ProducerStop, RamDisk,
    RamMedia, VerifiedBase, VerifiedPrefix,
};
use worth_query_ops::{
    AnchorRequest, AuditInterval, Coverage, Dispatch, DriverOutcome, EffectDriver, EffectIntent,
    Probe, ReconcileOutcome, SchedulePosture,
};
use worth_store::{Durability, Store, StoreConfig};

#[test]
fn whole_program_operations_accept_a_program_and_branch_reads_need_no_bound() {
    fn review<P: WorthProgram>(
        session: &Session<P>,
        commit: worth_query_host::CommitId,
        proposal: &worth_query_host::ApprovalProposal,
    ) -> Result<(), Error> {
        let branches = session.branches();
        branches.cherry_pick(commit)?;
        branches.revert_commit(commit)?;
        branches.reapply_undone_merge(commit)?;
        branches.approve(proposal)?;
        Ok(())
    }

    fn lookup<P: worth_query_decl::lowering::ProgramScope>(
        session: &Session<P>,
    ) -> Result<(), Error> {
        session.branches().lookup("fork")?;
        Ok(())
    }

    let _ = (
        review::<draft_group_read::Bank>,
        lookup::<draft_group_read::Bank>,
    );
}

#[test]
fn positive_controls_compile_for_backup_and_job_doors() {
    fn export_audit(
        custody: &Coverage<'_>,
        interval: AuditInterval,
    ) -> Result<AnchorRequest, Error> {
        custody.export_audit(interval, &mut Vec::new())
    }

    fn read_isolated<P: WorthProgram>(
        one: HomeBuilder<P>,
        two: HomeBuilder<P>,
        base: VerifiedBase<'_>,
        prefix: VerifiedPrefix<'_>,
        who: EntityId,
    ) -> Result<(), Error> {
        let (a, _) = one.restore_isolated(base)?;
        let (b, report) = two.restore_through(prefix)?;
        let _ = report.point();
        let _ = a.inspect(who)?.commit();
        let _ = b.inspect(who)?.commit();
        a.close()?;
        b.close()
    }

    fn tally<P: worth_query_decl::lowering::ProgramScope>(
        session: &Session<P>,
        rows: &[EntityId],
    ) -> Result<usize, Error> {
        const UNITS: NonZeroU64 = NonZeroU64::MIN.saturating_add(999);
        const BYTES: NonZeroU64 = NonZeroU64::MIN.saturating_add(4_095);
        let job = session.pin()?.compute_job(
            ExecutionBudget::bounded(UNITS, BYTES),
            worth_query_ops::CancellationSource::new().token(),
        )?;
        let (seen, _ledger) = job.run(|ctx| {
            let seen = ctx.work().map_ordered(rows, |piece, _| {
                piece.charge(1, ChargedBytes::ZERO)?;
                Ok::<_, Error>(1)
            })?;
            Ok(seen.len())
        })?;
        Ok(seen)
    }

    let _ = (
        export_audit,
        read_isolated::<draft_group_read::Bank>,
        tally::<draft_group_read::Bank>,
    );
}

#[test]
fn positive_controls_compile_for_publication_schedule_and_effect_doors() {
    fn consume_evidence(receipt: &Committed, send: &Dispatch<'_>) {
        let _ = receipt.stamp();
        let _ = send.attempt();
    }

    fn consume_publication(
        home: &worth_home::Home,
        receipt: &worth_home::Receipt,
        action: &Committed,
        send: &worth_home::Dispatch<'_>,
        probe: &worth_home::Probe<'_>,
    ) {
        let _ = (home.epoch(), home.media_counters(), home.blobs());
        let _ = (receipt.stamp(), action.stamp(), send.pin(), probe.pin());
    }

    fn change_schedule_posture<P: WorthProgram>(home: &Home<P>) -> Result<Receipt, Error> {
        let _: SchedulePosture = worth_query_ops::OpsHome::new(home).schedule_posture()?;
        worth_query_ops::OpsHome::new(home).set_schedule_posture(SchedulePosture::Running)
    }

    let _ = (
        consume_evidence,
        consume_publication,
        change_schedule_posture::<draft_group_read::Bank>,
        draft_group_read::inspect,
        move_scope_door::relocate,
        image_puller_door::drive::<draft_group_read::Bank>,
        image_puller_door::Pull::Ready,
        image_puller_door::Pull::Rejected,
        image_puller_door::Pull::Lost,
        image_puller_door::Pull::Running,
    );
}

#[test]
fn positive_control_named_scope_and_subject_construct_cleanly() {
    #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, worth_query_decl::WorthKey)]
    #[worth(name = "catalog.part_key", version = 1, life = owner)]
    pub struct PartKey(pub u32);

    #[derive(WorthEntity)]
    #[worth(name = "catalog.part", keyed = PartKey)]
    pub struct Part {
        pub complete: bool,
    }

    let id = b"42";
    let _ = ScopeKey::DEFAULT;
    let _ = ScopeKey::named("commercial");
    let scope = ScopeKey::derived("vendor", id);
    let part_ref = EntityRef::<Part>::keyed(scope, &PartKey(42)).unwrap();
    let _ = Violation::with_subject("incomplete", part_ref);
}

#[test]
fn positive_control_chunked_commit_frames_wide_records_through_admission() {
    let disk = RamDisk::new();
    let config = StoreConfig::new(HomeId::from_bytes([1; 16])).with_max_commit_bytes(32 << 20);
    let wide = vec![7u8; (16 << 20) + 1];
    let (store, _) = Store::open(RamMedia::new(&disk), config.clone()).unwrap();
    let _ = store
        .commit_owned(wide.clone(), Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    drop(store);
    let (_, recovery) = Store::open(RamMedia::new(&disk), config).unwrap();
    assert_eq!(recovery.records()[0].payload(), wide.as_slice());
}

#[test]
fn positive_control_spilled_field_round_trips_across_checkpoint_and_reopen() {
    #[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
    #[worth(name = "cad.solid_payload")]
    pub struct SolidPayload {
        pub shell_bytes: InlineBytes<{ 32 << 20 }>,
        pub face_count: u32,
    }

    #[derive(WorthEntity)]
    #[worth(name = "cad.solid_body")]
    pub struct SolidBody {
        pub name: BoundedString<128>,
        pub solid: SolidPayload,
    }

    #[worth_query_host::action(name = "cad.create_body", writes(SolidBody))]
    pub fn create_body(
        draft: &mut Draft<'_, Solids, CreateBody>,
        name: BoundedString<128>,
        solid: SolidPayload,
    ) -> Result<EntityRef<SolidBody>, Error> {
        draft.insert(SolidBody { name, solid })
    }

    #[worth_query_host::action(name = "cad.update_body", writes(SolidBody))]
    pub fn update_body(
        draft: &mut Draft<'_, Solids, UpdateBody>,
        body: EntityRef<SolidBody>,
        name: BoundedString<128>,
        solid: SolidPayload,
    ) -> Result<(), Error> {
        draft.set(body, SolidBody::NAME, name)?;
        draft.set(body, SolidBody::SOLID, solid)
    }

    worth_program! {
        pub struct Solids;
        name: "cad.solids",
        version: 1,


    declare: [SolidBody, CreateBody, UpdateBody],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let config = || {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        HomeConfig::new(HomeId::from_bytes([42; 16]), clock, CursorKey::new([7; 32])).storage(
            worth_query_open::StoragePolicy {
                max_commit_bytes: 64 << 20,
                ..Default::default()
            },
        )
    };

    let disk = RamDisk::new();
    let (home, _) = worth_query_open::HomeBuilder::<Solids>::new(RamMedia::new(&disk), config())
        .open()
        .unwrap();
    let engineer = home
        .govern(|tx| tx.set_principal(b"engineer", true))
        .unwrap()
        .0;
    let rows = [Ability::Read, Ability::ReadSensitive, Ability::Write];
    let branch = [
        rows.as_slice(),
        &[Ability::Enter, Ability::Fork, Ability::Commit],
    ]
    .concat();
    for (label, target, abilities) in [
        (
            "rows",
            GrantTarget::Scope(ScopeKey::DEFAULT),
            rows.as_slice(),
        ),
        ("main", GrantTarget::Branch(MAIN), branch.as_slice()),
    ] {
        let id = worth_query_host::grant_named(label.as_bytes());
        let grant = Grant::allow(id, engineer, Rights::of(abilities), target);
        home.govern(|tx| tx.grant(&grant)).unwrap();
    }
    let session = home.session(engineer).unwrap();
    let wrap_cut = SolidPayload {
        shell_bytes: InlineBytes::new(vec![0xCD; 25_800_000]).unwrap(),
        face_count: 1_420,
    };
    let (body, _) = session
        .act(Run::fresh(CreateBody {
            name: BoundedString::new("wrap_cut_34").unwrap(),
            solid: wrap_cut.clone(),
        }))
        .unwrap()
        .executed()
        .unwrap();
    assert_eq!(session.pin().unwrap().row(body).unwrap().solid, wrap_cut);

    let recut = SolidPayload {
        shell_bytes: InlineBytes::new(vec![0xCE; 25_800_000]).unwrap(),
        face_count: 1_428,
    };
    session
        .act(Run::fresh(UpdateBody {
            body,
            name: BoundedString::new("wrap_cut_34b").unwrap(),
            solid: recut.clone(),
        }))
        .unwrap()
        .executed()
        .unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(session);
    home.close().unwrap();
    drop(home);

    let (home, _) = worth_query_open::HomeBuilder::<Solids>::new(RamMedia::new(&disk), config())
        .open()
        .unwrap();
    let row = home
        .session(engineer)
        .unwrap()
        .pin()
        .unwrap()
        .row(body)
        .unwrap();
    assert_eq!((row.name.as_str(), row.solid), ("wrap_cut_34b", recut));
}

#[path = "../ui/draft_group_read.rs"]
#[allow(dead_code)]
mod draft_group_read;
mod move_scope_door {
    use super::*;

    #[derive(WorthEntity)]
    #[worth(name = "scope.row")]
    pub struct Row {
        pub rank: i64,
    }

    #[derive(WorthAction)]
    #[worth(name = "scope.change", writes(Row))]
    pub struct Change {}

    worth_program! {
        pub struct Records;
        name: "scope.records",


    declare: [Row, Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    pub fn relocate(draft: &mut Draft<'_, Records, Change>, row: EntityRef<Row>) {
        let _ = draft.move_scope(row, ScopeKey::named("private"));
    }
}

mod image_puller_door {
    use super::*;

    pub struct ImagePuller {
        start: fn(&Dispatch<'_>, &EffectIntent) -> Result<fn(Duration) -> Pull, DriverOutcome>,
        resolve_through: fn(&Probe<'_>) -> Option<ReconcileOutcome>,
    }

    pub enum Pull {
        Ready,
        Rejected,
        Lost,
        Running,
    }

    impl EffectDriver for ImagePuller {
        fn dispatch(&self, send: &Dispatch<'_>, intent: &EffectIntent) -> DriverOutcome {
            let poll = match (self.start)(send, intent) {
                Ok(job) => job,
                Err(outcome) => return outcome,
            };
            loop {
                match poll(Duration::from_secs(5)) {
                    Pull::Ready => return DriverOutcome::Completed,
                    Pull::Rejected => return DriverOutcome::Failed,
                    Pull::Lost => return DriverOutcome::Uncertain,
                    Pull::Running => {
                        if send.renew().is_err() {
                            return DriverOutcome::Uncertain;
                        }
                    }
                }
            }
        }

        fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
            (self.resolve_through)(probe).unwrap_or(ReconcileOutcome::StillUncertain)
        }
    }

    pub fn drive<P: WorthProgram>(home: &Home<P>, driver: ImagePuller) -> Result<(), Error> {
        worth_query_ops::OpsHome::new(home).drive_effects(&driver, 8)?;
        Ok(())
    }
}

mod typed_declarations;
