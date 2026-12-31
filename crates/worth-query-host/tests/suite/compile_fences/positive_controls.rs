//! Positive controls paired with the `worth-query-host` compile fences.
//!
//! Running these against the public crate boundary inside `tests/suite` checks
//! the exact lawful doors without forcing `trybuild` into full `cargo build`
//! codegen and sequential per-case invocations.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Duration;
use worth_query_host::SnapshotRead;

use worth_id::HomeId;
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, Declares, Detailed, EntityId,
    EntityRef, FieldRef, InlineBytes, NoRefusal, OpenOf, PairProducer, RebacPolicy, Rights,
    ScopeKey, Settled, Timestamp, Violation, WorthAction, WorthBinaryValue, WorthPairProducer,
    WorthProgram, WorthSchema, WorthSettledRow,
};
use worth_query_host::{
    AnchorRequest, AuditInterval, ChargedBytes, Committed, Coverage, CursorKey, Dispatch, Draft,
    DriverOutcome, EffectDriver, EffectIntent, Error, ExecutionBudget, Grant, GrantTarget, Home,
    HomeBuilder, HomeConfig, ManualClock, Probe, ProducerReads, ProducerStop, RamDisk, RamMedia,
    Receipt, ReconcileOutcome, Run, SchedulePosture, Session, VerifiedBase, VerifiedPrefix, MAIN,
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

    fn lookup<P>(session: &Session<P>) -> Result<(), Error> {
        session.branches().lookup("fork")?;
        Ok(())
    }

    let _ = (review::<draft_group_read::Bank>, lookup::<()>);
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

    fn tally<P>(session: &Session<P>, rows: &[EntityId]) -> Result<usize, Error> {
        const UNITS: NonZeroU64 = NonZeroU64::MIN.saturating_add(999);
        const BYTES: NonZeroU64 = NonZeroU64::MIN.saturating_add(4_095);
        let job = session.compute_job(
            ExecutionBudget::bounded(UNITS, BYTES),
            worth_query_host::CancellationSource::new().token(),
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
        let _: SchedulePosture = home.schedule_posture()?;
        home.set_schedule_posture(SchedulePosture::Running)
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
    #[derive(WorthSchema)]
    #[worth(entity = "catalog.part")]
    pub struct Part {
        pub complete: bool,
    }

    let id = b"42";
    let _ = ScopeKey::DEFAULT;
    let _ = ScopeKey::named("commercial");
    let scope = ScopeKey::derived("vendor", id);
    let part_ref = EntityRef::<Part>::keyed(scope, id);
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
    #[worth(namespace = "cad.solid_payload")]
    pub struct SolidPayload {
        pub shell_bytes: InlineBytes<{ 32 << 20 }>,
        pub face_count: u32,
    }

    #[derive(WorthSchema)]
    #[worth(entity = "cad.solid_body")]
    pub struct SolidBody {
        pub name: BoundedString<128>,
        pub solid: SolidPayload,
    }

    #[derive(WorthAction)]
    #[worth(action = "cad.create_body", writes(SolidBody))]
    pub struct CreateBody {}

    worth_program! {
        pub struct Solids;
        name: "cad.solids",
        version: 1,
        entities: [SolidBody],
        actions: [CreateBody],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    let config = || {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        HomeConfig::new(HomeId::from_bytes([42; 16]), clock, CursorKey::new([7; 32])).storage(
            worth_query_host::StoragePolicy {
                max_commit_bytes: 64 << 20,
                ..Default::default()
            },
        )
    };

    let disk = RamDisk::new();
    let (home, _) = Home::<Solids>::open(RamMedia::new(&disk), config()).unwrap();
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
        .act::<CreateBody, _>(Run::Fresh, engineer, None, |draft| {
            draft.insert(SolidBody {
                name: BoundedString::new("wrap_cut_34")?,
                solid: wrap_cut.clone(),
            })
        })
        .unwrap()
        .executed()
        .unwrap();
    assert_eq!(session.pin().unwrap().row(body).unwrap().solid, wrap_cut);

    let recut = SolidPayload {
        shell_bytes: InlineBytes::new(vec![0xCE; 25_800_000]).unwrap(),
        face_count: 1_428,
    };
    session
        .act::<CreateBody, _>(Run::Fresh, engineer, None, |draft| {
            draft.set(body, SolidBody::NAME, BoundedString::new("wrap_cut_34b")?)?;
            draft.set(body, SolidBody::SOLID, recut.clone())
        })
        .unwrap()
        .executed()
        .unwrap();
    home.checkpoint().unwrap();
    drop(session);
    home.close().unwrap();
    drop(home);

    let (home, _) = Home::<Solids>::open(RamMedia::new(&disk), config()).unwrap();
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

    #[derive(WorthSchema)]
    #[worth(entity = "scope.row")]
    pub struct Row {
        pub rank: i64,
    }

    #[derive(WorthAction)]
    #[worth(action = "scope.change", writes(Row))]
    pub struct Change {}

    worth_program! {
        pub struct Records;
        name: "scope.records",
        entities: [Row],
        actions: [Change],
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
        home.drive_effects(&driver, 8)?;
        Ok(())
    }
}

#[test]
fn inspected_revert_and_merge_keep_distinct_doors() {
    fn lawful<P: WorthProgram>(
        s: &Session<P>,
        id: worth_query_host::CommitId,
        source: worth_query_host::BranchId,
    ) -> Result<(), Error> {
        let b = s.branches();
        let r = b.review_revert(id)?;
        r.inspect_sides(|_, _, _| Ok(()))?;
        let (shown, ()) = r.inspect(|_| Ok(()))?;
        b.land_revert(shown)?;
        let mut merge: worth_query_host::MergeReview<P> = b.review(source)?;
        if let Some(field) = merge.field_conflicts().first().cloned() {
            merge.choose(&field, worth_query_host::Side::Target)?;
        }
        let _ = merge.digest();
        b.land(merge, None)?;
        Ok(())
    }
    let _ = lawful::<move_scope_door::Records>;
}

#[test]
fn positive_controls_compile_for_pair_producers() {
    #[derive(WorthSchema)]
    #[worth(entity = "fence.part")]
    pub struct Part {
        pub size: u64,
    }

    #[derive(WorthSettledRow)]
    #[worth(settled = "fence.pair", key(left, right), witnessed_by(left, right))]
    pub struct Pair {
        pub left: EntityRef<Part>,
        pub right: EntityRef<Part>,
        pub gap: u64,
        #[worth(sensitive)]
        pub price: Detailed<i64, NoRefusal>,
    }

    fn reads_each_side<
        W: WorthPairProducer<Left = Part, Right = Part> + worth_query_decl::ReadsField<Part, 0>,
    >(
        reads: &mut ProducerReads<'_, W>,
        (left, right): (EntityRef<Part>, EntityRef<Part>),
        size: FieldRef<Part, u64, 0>,
    ) -> Result<u64, ProducerStop> {
        Ok(reads.field(left, size)? + reads.field(right, size)?)
    }

    fn installs<P, W>(builder: HomeBuilder<P>) -> HomeBuilder<P>
    where
        P: WorthProgram + Declares<PairProducer, W> + Declares<Settled, Pair>,
        W: WorthPairProducer<Left = Part, Right = Part, Row = Pair>
            + worth_query_decl::ReadsField<Part, 0>,
    {
        builder.produce_pairs_with_detail::<W>(
            |reads, left, right| {
                let gap = reads_each_side(reads, (left, right), Part::SIZE)?;
                Ok::<Option<OpenOf<Pair>>, _>(Some(PairOpen { gap }))
            },
            |_, _, _, _| Ok(0),
        )
    }

    #[allow(dead_code)]
    fn check<P, W>(builder: HomeBuilder<P>)
    where
        P: WorthProgram + Declares<PairProducer, W> + Declares<Settled, Pair>,
        W: WorthPairProducer<Left = Part, Right = Part, Row = Pair>
            + worth_query_decl::ReadsField<Part, 0>,
    {
        let _ = installs::<P, W>(builder);
    }
}

#[test]
fn strict_name_controls() {
    use pick_parts::*;
    use worth_query_decl::*;
    #[derive(WorthSchema)]
    #[worth(entity = "pick.assembly", structural)]
    pub struct Assembly {
        pub version: u64,
    }
    #[derive(WorthSchema)]
    #[worth(entity = "pick.use", disclosed_with = Assembly)]
    pub struct Pick {
        pub assembly: EntityRef<Assembly>,
        #[worth(link = Uses)]
        pub part: EntityRef<Part>,
        #[worth(within = part, on_broken = clear, standing = state)]
        pub face: Option<NamedRef<Names>>,
        pub state: Option<NameStanding>,
    }
    #[derive(WorthSchema)]
    #[worth(relation = "pick.uses", from = Pick, to = Part, max_out = 1, on_delete = block)]
    pub struct Uses;
    let parts = ProgramParts {
        entities: &[Assembly::ENTITY, Part::ENTITY, Face::ENTITY, Pick::ENTITY],
        naming: &[Names::SCHEME],
        relations: &[Uses::RELATION],
        ..ProgramParts::EMPTY
    };
    ProgramDecl::assemble("pick", 1, &parts).unwrap();
}

#[test]
fn imported_ask_is_discovered_without_a_field_list() {
    use pick_parts::{Face, Imported, Names, Part};
    use worth_query_decl::*;
    #[derive(WorthReferenceGate)]
    #[worth(gate = "release.references")]
    struct ReleaseReferences;

    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "release.policy",
        &[BranchGateDecl::reference::<ReleaseReferences>()],
        &[],
    );
    let parts = ProgramParts {
        entities: &[Part::ENTITY, Face::ENTITY, Imported::ENTITY],
        naming: &[Names::SCHEME],
        policies: &[POLICY],
        ..ProgramParts::EMPTY
    };
    let program = ProgramDecl::assemble("pick", 1, &parts).unwrap();
    assert_eq!(
        program.reference_fields(ReleaseReferences::NAME),
        Some([(Imported::ENTITY.table(), Imported::FACE.index())].as_slice())
    );
}

#[test]
fn structural_labels_and_nested_typed_values_compile() {
    use worth_query_decl::{AdmittedIn, BoundedVec, Label, Structural, WorthEntity, WorthProducer};
    #[derive(WorthBinaryValue)]
    #[worth(namespace = "stock.point", structural)]
    struct Point {
        coordinates: [i32; 3],
    }
    #[derive(WorthBinaryValue)]
    #[repr(u8)]
    #[worth(namespace = "stock.status")]
    enum Status {
        Open = 1,
        Closed = 2,
    }
    #[derive(WorthSchema)]
    #[worth(entity = "stock.pick", structural)]
    struct Pick {
        title: Label<80>,
        status: Status,
        points: BoundedVec<Option<Point>, 8>,
    }
    #[derive(WorthProducer)]
    #[worth(producer="stock.show", evaluation=fresh, output=bool, labels(Pick::TITLE), reads(Pick::TITLE))]
    struct Show;
    fn admitted<T: AdmittedIn<Structural>>() {}
    admitted::<BoundedVec<Option<Point>, 8>>();
    assert!(Pick::ENTITY.is_structural());
    assert_eq!(Show::PRODUCER.label_fields(), &[Pick::TITLE.id()]);
}
