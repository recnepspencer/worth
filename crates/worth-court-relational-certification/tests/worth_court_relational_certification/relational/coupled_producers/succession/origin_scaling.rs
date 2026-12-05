//! One field edit in a real owned route with ten or one hundred unchanged members.
use super::*;
use worth_relational::facade::inspection::observe_maintenance_work;

#[test]
fn ownership_and_presence_origin_cost() {
    let small = measure(10);
    let large = measure(100);
    for (owner, (small, large)) in ["ownership", "presence"]
        .into_iter()
        .zip(small.into_iter().zip(large))
    {
        // For one edit, leaf data and the publication reference are fixed-width
        // except for their small textual coordinates. An extra internal path
        // node hashes the domain, tag, prefix bit and its two child digests.
        let branch_preimage = (b"worth.relational.content-index.v1\0".len() + 1 + 4 + 64) as u64;
        assert!(
            small.path > branch_preimage && large.path > branch_preimage,
            "{owner} must hash dirty paths"
        );
        let small_reference_and_leaf = small.total - small.path;
        let large_reference_and_leaf = large.total - large.path;
        assert!(
            small_reference_and_leaf > 0
                && large_reference_and_leaf > 0
                && large_reference_and_leaf * 10 <= small_reference_and_leaf * 11,
            "{owner} re-encoded unchanged data: {small_reference_and_leaf} -> {large_reference_and_leaf}",
        );
        assert!(
            large.path <= small.path + 4 * branch_preimage,
            "{owner} exceeded the logarithmic path growth: {} -> {}",
            small.path,
            large.path,
        );
    }
}

#[derive(Debug)]
struct OriginHashWork {
    total: u64,
    path: u64,
}

fn measure(unchanged: usize) -> [OriginHashWork; 2] {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let world = World::new(execution, true, true);
    let prior = seed(&world, execution, unchanged + 1);
    let warmup = world.publish(execution, edit(&world, execution, &prior, "warmup", 2));
    let prior = published(&world, execution, &warmup);
    release_test_commit_snapshot(&world.runtime, &warmup);
    let proposal = edit(&world, execution, &prior, "edited", 3);
    let ((result, allocations), observation) = observe_maintenance_work(256, || {
        let region = stats_alloc::Region::new(&stats_alloc::INSTRUMENTED_SYSTEM);
        let result = world.publish(execution, proposal);
        (result, region.change())
    });
    let root_work = observation
        .phases
        .iter()
        .find(|phase| phase.phase == "root_admission" && phase.accounted)
        .expect("publish charges real root-admission work")
        .charged_work;
    let work = [
        OriginHashWork {
            total: observation.ownership_origin_hash_bytes,
            path: observation.ownership_origin_path_hash_bytes,
        },
        OriginHashWork {
            total: observation.presence_origin_hash_bytes,
            path: observation.presence_origin_path_hash_bytes,
        },
    ];
    assert_eq!(
        observation.reopened_origin_hash_bytes, 0,
        "a warm commit must carry its authenticated predecessor"
    );
    eprintln!(
        "{unchanged} unchanged: ownership={:?} presence={:?} envelope={} root_work={root_work} allocations={allocations:?}",
        work[0], work[1], observation.commit_payload_hash_bytes,
    );
    let next = published(&world, execution, &result);
    assert_eq!(
        next.members().collect::<Vec<_>>(),
        prior.members().collect::<Vec<_>>()
    );
    let touched: Vec<_> = next
        .members()
        .map(|(_, _, _, id)| id)
        .filter(|id| result.changed_records.contains(&RecordRef::Entity(*id)))
        .collect();
    assert_eq!(touched, [output(&prior)]);
    release_test_commit_snapshot(&world.runtime, &result);

    let (replayed, installed) = world
        .replay_installed(execution)
        .expect("WAL replay parity");
    assert_membership(&replayed, &installed, execution, &next);
    let (reopened, installed) = super::super::cold::reopen(&world, execution, true);
    assert_membership(&reopened, &installed, execution, &next);
    work
}

fn assert_membership(
    runtime: &RelationalRuntime,
    installed: &RelationalInstalledApplicationPublicationAuthority,
    execution: &ExecutionRequest<'_, '_>,
    expected: &RelationalRequiredOutputPublication,
) {
    let basis = runtime
        .observe_branch(&runtime.main_branch_identity())
        .unwrap()
        .1;
    let actual = runtime
        .readmit_current_owned_output_successor(
            execution,
            installed,
            &basis,
            expected.producer(),
            expected.meaning(),
        )
        .unwrap()
        .expect("the recovered route has current custody");
    assert_eq!(
        actual.members().collect::<Vec<_>>(),
        expected.members().collect::<Vec<_>>()
    );
}

fn seed(
    world: &World,
    execution: &ExecutionRequest<'_, '_>,
    count: usize,
) -> RelationalRequiredOutputPublication {
    let keys: Vec<_> = (0..count).map(|i| format!("output-{i:03}")).collect();
    let keys: Vec<_> = keys.iter().map(String::as_str).collect();
    let seed = world
        .prepare(
            execution,
            &assemble(|execution, candidate| {
                candidate.append_publication(
                    execution,
                    birth(world, execution, &keys),
                    &none(),
                    creates(&keys, "initial"),
                )
            }),
        )
        .unwrap();
    let seed = world.publish(execution, seed);
    let prior = seed
        .required_output_publications(&world.installed, execution)
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(prior.members().len(), count);
    release_test_commit_snapshot(&world.runtime, &seed);
    prior
}

fn published(
    world: &World,
    execution: &ExecutionRequest<'_, '_>,
    result: &CommitResult,
) -> RelationalRequiredOutputPublication {
    result
        .required_output_publications(&world.installed, execution)
        .next()
        .unwrap()
        .unwrap()
}

fn edit(
    world: &World,
    execution: &ExecutionRequest<'_, '_>,
    prior: &RelationalRequiredOutputPublication,
    value: &str,
    epoch: u8,
) -> ValidatedRelationalProposal {
    let edited = output(prior);
    world
        .prepare(
            execution,
            &assemble(|execution, candidate| {
                let RelationalCoupledProducerPosture::Publication(
                    RequiredOutputPublication::Preserve {
                        admission,
                        predecessor,
                        mut meaning,
                        ..
                    },
                ) = preserve(world, prior)
                else {
                    unreachable!()
                };
                meaning.source_epoch =
                    worth_foundational_identities::facade::CanonicalDigestId::new([epoch; 32]);
                let roles = prior
                    .members()
                    .map(|(role, name, _, id)| RequiredOutputRoleTarget {
                        role: role.into(),
                        entity_name: name.into(),
                        kind: KindId(1),
                        posture: RequiredOutputRolePosture::Preserve,
                        target: EntityReference::Existing(id),
                    })
                    .collect();
                candidate.append_publication(
                    execution,
                    RelationalCoupledProducerPosture::Publication(
                        RequiredOutputPublication::Preserve {
                            admission,
                            predecessor,
                            meaning,
                            roles,
                        },
                    ),
                    &none(),
                    vec![update(edited, value)],
                )
            }),
        )
        .unwrap()
}
