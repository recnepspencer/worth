//! A collapsed WAL-first run joins the two roots on media through every
//! member in WAL order, and holds each member to the step predicate.

use super::*;

fn appended(
    source_generation: u64,
    number: u64,
    extent: u64,
    offset: u64,
) -> PersistedPhysicalRecoveryProjection {
    let projected = route(number, extent, offset);
    let CurrentPhysicalRecordPlacement::Extent(placement) = projected else {
        unreachable!()
    };
    let chunk =
        ExtentChunkCoordinate::new(record(number), placement.extent_cell(), 100, 0, 1).unwrap();
    let coordinate =
        RecordFrameCoordinate::new(RecordArtifactFile::ExtentArena { arena: 1 }, offset, 4)
            .unwrap();
    let frame = PersistedPhysicalRecoveryFrame::new(
        PersistedPhysicalDataFrameSubject::ExtentChunk(chunk),
        coordinate,
        &[0; 4],
    )
    .unwrap();
    let root = PersistedPhysicalRecoveryRootState::new(4096, 1, 4, vec![], None, None).unwrap();
    PersistedPhysicalRecoveryProjection::new(
        source_generation,
        root,
        vec![record(number)],
        vec![frame],
        vec![projected],
        vec![],
        vec![],
    )
    .unwrap()
}

fn member(operation: u8, lsn: u64) -> VerifiedOrdinaryRunMember {
    VerifiedOrdinaryRunMember {
        operation: [operation; 32],
        group: PhysicalRedoGroupBinding::new([operation; 32], [2; 32], 1, 1, [3; 32]).unwrap(),
        fate: RecoveryOperationFate::AcknowledgedDurable,
        redo_sha256: [operation.wrapping_add(1); 32],
        lsn_range: WalLsnRange::new(LogSequenceNumber::new(lsn), LogSequenceNumber::new(lsn + 1))
            .unwrap(),
    }
}

struct Chain {
    format: PhysicalRecordFormatDeclaration,
    roots: Vec<(DurablePhysicalRootManifest, DurableFreeSpaceManifestHeader)>,
    routes: Vec<Vec<CurrentPhysicalRecordPlacement>>,
    entries: Vec<Vec<RecordFreeSpaceManifestEntry>>,
    first: PersistedPhysicalRecoveryProjection,
    second: PersistedPhysicalRecoveryProjection,
}

impl Chain {
    /// Generations 1, 2 and 3: two appends, each carving the next 4 KiB of
    /// arena 1. Generation 2 is the root a collapse never writes.
    fn new() -> Self {
        let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
        let routes = vec![
            vec![route(1, 1, 0), route(2, 2, 4096)],
            vec![route(1, 1, 0), route(2, 2, 4096), route(3, 3, 8192)],
            vec![
                route(1, 1, 0),
                route(2, 2, 4096),
                route(3, 3, 8192),
                route(4, 4, 12288),
            ],
        ];
        let entries = vec![
            vec![free_entry(8192, 12288, 1)],
            vec![free_entry(12288, 8192, 2)],
            vec![free_entry(16384, 4096, 3)],
        ];
        let roots = (0..3)
            .map(|index| {
                let generation = index as u64 + 1;
                snapshot(
                    generation,
                    &routes[index],
                    &entries[index],
                    generation + 2,
                    None,
                    format,
                )
            })
            .collect();
        Self {
            format,
            roots,
            routes,
            entries,
            first: appended(1, 3, 3, 8192),
            second: appended(2, 4, 4, 12288),
        }
    }

    fn view(&self, generation: usize) -> ReleasedInventoryView<'_> {
        let (root, free) = &self.roots[generation - 1];
        ReleasedInventoryView::new(
            root,
            free,
            &self.routes[generation - 1],
            &[],
            &self.entries[generation - 1],
        )
    }

    fn run<'p>(
        &self,
        source: usize,
        result: usize,
        members: &[(
            VerifiedOrdinaryRunMember,
            &'p PersistedPhysicalRecoveryProjection,
        )],
    ) -> Result<VerifiedOrdinaryRootRun, OrdinaryRootStepDenial> {
        VerifiedOrdinaryRootRun::check(
            self.view(source),
            self.view(result),
            members.iter().copied(),
            members.len(),
            self.format,
            16,
            1 << 20,
        )
    }
}

#[test]
fn a_run_joins_the_roots_on_media_exactly_when_each_of_its_steps_holds() {
    let chain = Chain::new();
    let step = |source, result, projection| {
        let member = member(9, 1);
        VerifiedOrdinaryRootStep::check(
            chain.view(source),
            chain.view(result),
            Some(member.lsn_range),
            member.operation,
            member.group,
            member.fate,
            member.redo_sha256,
            projection,
            chain.format,
            16,
            1 << 20,
        )
    };
    assert!(step(1, 2, &chain.first).is_ok());
    assert!(step(2, 3, &chain.second).is_ok());

    let members = [
        (member(4, 10), &chain.first),
        (member(5, 20), &chain.second),
    ];
    let run = chain.run(1, 3, &members).unwrap();
    assert_eq!(run.source_generation(), 1);
    assert_eq!(run.result_generation(), 3);
    assert_eq!(run.members(), &[member(4, 10), member(5, 20)]);
    assert_eq!(run.lsn_end(), member(5, 20).lsn_range);
    assert_eq!(
        run.source_topology(),
        transcript(chain.view(1), chain.format, 16).unwrap()
    );
    assert_eq!(
        run.result_topology(),
        transcript(chain.view(3), chain.format, 16).unwrap()
    );
}

#[test]
fn a_run_refuses_reordered_short_mismatched_or_repeated_members() {
    let chain = Chain::new();
    let (first, second) = (&chain.first, &chain.second);
    let invalid = Err(OrdinaryRootStepDenial::InvalidMember);
    // Each member names the generation it extends: WAL order is fixed.
    assert_eq!(
        chain.run(1, 3, &[(member(5, 10), second), (member(4, 20), first)]),
        invalid
    );
    // One member is a root step, never a run.
    assert_eq!(chain.run(1, 2, &[(member(4, 10), first)]), invalid);
    // Two members reach generation 3, not 2.
    assert_eq!(
        chain.run(1, 2, &[(member(4, 10), first), (member(5, 20), second)]),
        invalid
    );
    // A later member may not precede an earlier one in the WAL.
    assert_eq!(
        chain.run(1, 3, &[(member(4, 20), first), (member(5, 10), second)]),
        invalid
    );
    // An operation commits once.
    assert_eq!(
        chain.run(1, 3, &[(member(4, 10), first), (member(4, 20), second)]),
        invalid
    );
    let proven_no_effect = VerifiedOrdinaryRunMember {
        fate: RecoveryOperationFate::ProvenNoEffect,
        ..member(5, 20)
    };
    assert_eq!(
        chain.run(1, 3, &[(member(4, 10), first), (proven_no_effect, second)]),
        invalid
    );
}

#[test]
fn a_run_refuses_a_result_its_members_do_not_produce() {
    let chain = Chain::new();
    let members = [
        (member(4, 10), &chain.first),
        (member(5, 20), &chain.second),
    ];
    // Route 4 moved to another range and the free space with it: each is a
    // well-formed root, but not the one the members carve.
    let moved = [
        route(1, 1, 0),
        route(2, 2, 4096),
        route(3, 3, 8192),
        route(4, 4, 16384),
    ];
    let moved_free = [free_entry(12288, 4096, 3)];
    let (root, free) = snapshot(3, &moved, &moved_free, 5, None, chain.format);
    let result = ReleasedInventoryView::new(&root, &free, &moved, &[], &moved_free);
    assert!(transcript(result, chain.format, 16).is_ok());
    assert_eq!(
        VerifiedOrdinaryRootRun::check(
            chain.view(1),
            result,
            members.iter().copied(),
            2,
            chain.format,
            16,
            1 << 20,
        ),
        Err(OrdinaryRootStepDenial::InvalidDelta)
    );
}

#[test]
fn store_recheck_of_a_run_requires_every_exact_member_and_the_same_media() {
    let chain = Chain::new();
    let members = [
        (member(4, 10), &chain.first),
        (member(5, 20), &chain.second),
    ];
    let run = chain.run(1, 3, &members).unwrap();
    let observed = |member: VerifiedOrdinaryRunMember, projection| ObservedOrdinaryRootMember {
        operation: member.operation,
        group: member.group,
        fate: member.fate,
        canonical_redo_sha256: member.redo_sha256,
        lsn_range: member.lsn_range,
        projection,
    };
    let exact = [
        observed(member(4, 10), &chain.first),
        observed(member(5, 20), &chain.second),
    ];
    let recheck = |members: &[ObservedOrdinaryRootMember<'_>]| {
        run.recheck_actual_media(
            chain.view(1),
            chain.view(3),
            members,
            chain.format,
            16,
            1 << 20,
        )
    };
    assert_eq!(recheck(&exact), Ok(run.scratch_bytes()));
    assert_eq!(
        recheck(&exact[..1]),
        Err(OrdinaryRootStepDenial::InvalidMember)
    );
    let wrong_redo = [
        exact[0],
        ObservedOrdinaryRootMember {
            canonical_redo_sha256: [0; 32],
            ..exact[1]
        },
    ];
    assert_eq!(
        recheck(&wrong_redo),
        Err(OrdinaryRootStepDenial::InvalidMember)
    );
    // Media the run never saw: the intermediate root as the result.
    assert!(run
        .recheck_actual_media(
            chain.view(1),
            chain.view(2),
            &exact,
            chain.format,
            16,
            1 << 20
        )
        .is_err());
}
