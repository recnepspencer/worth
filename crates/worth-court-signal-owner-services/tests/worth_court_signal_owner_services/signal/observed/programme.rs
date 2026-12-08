use std::num::NonZeroUsize;
use std::sync::Arc;

use worth_execution::{ExecutionImmutableBytes, ExecutionRequest};
use worth_foundational::facade::{
    CompositeAttemptAssociation, DurableCompositePublicationAttemptIdentity,
    DurableProductBranchIdentity, DurableProductBranchIncarnation, DurableWorldOwnerIdentity,
    HomeIdentity, WorldOwnerSlotIdentity,
};
use worth_proof::InstalledCompositeSignalPublicationOwner;
use worth_signal::facade::branch::SignalOwnerCancellationSource;
use worth_signal::facade::durability::{
    SignalBridgeAuthoredSection, SignalDurableAdvanceOutput, SignalDurableAdvanceProgress,
    SignalDurableAdvanceTask, SignalDurableOwner, SignalDurableTierVocabulary,
    SignalInitialSourceProgress, SignalObservedValue, SignalOnlyOwnerInstallation,
    SignalRecordedIdentityContribution,
};
use worth_signal::facade::{ClockTick, SignalGraph, SignalRuntime};

use super::{advance, funding, install_channel, key, runtime_with_channel};

mod medium;
use medium::MemorySignalJournal;

#[test]
fn programme_cutover_discards_key_slots_and_ordinary_advance_keeps_them() {
    let (runtime, channel) = runtime_with_channel(NonZeroUsize::MIN);
    let request = funding();
    let execution = ExecutionRequest::serial(&request);
    let home = HomeIdentity::from_observed_bytes([1; 16]).unwrap();
    let owner = open_owner(runtime, home, &execution);
    let source = owner.source_port();
    let [(branch, handle)] = source.branches().unwrap().try_into().unwrap();
    let selected = source
        .readmit_descriptor(&source.observe(branch).unwrap())
        .unwrap();
    let mutation = owner.mutation_port();
    let basis = owner.basis_port();
    let clock = || Some(advance(0));
    mutation
        .publish_observed(
            &execution,
            selected.basis(),
            &channel,
            key(1),
            17_u64,
            &clock,
        )
        .unwrap()
        .unwrap();

    let ordinary = finish(
        mutation
            .begin_advance(execution, &selected, &mut (), |_| Ok(()))
            .unwrap(),
        &execution,
    );
    assert_eq!(
        basis
            .capture_observed(ordinary.branch().basis(), &channel, key(1))
            .unwrap()
            .copy_value(),
        Some(SignalObservedValue::Fresh {
            value: 17_u64,
            observed_at: ClockTick::new(0)
        }),
    );

    let issuer = InstalledCompositeSignalPublicationOwner::fresh();
    owner
        .bind_composite_owner(issuer.authority(), &execution)
        .unwrap();
    let world =
        DurableWorldOwnerIdentity::from_recorded(home, WorldOwnerSlotIdentity::from_recorded(1));
    let association = CompositeAttemptAssociation::from_recorded(
        DurableCompositePublicationAttemptIdentity::from_recorded(world, 1),
        DurableProductBranchIdentity::from_recorded(world, handle.name).unwrap(),
        DurableProductBranchIncarnation::from_recorded(world, 1),
    )
    .unwrap();
    let mut successor = SignalGraph::new();
    let _ = install_channel(&mut successor, NonZeroUsize::MIN);
    successor.node().on_demand().build();
    let image = successor
        .capture_authored_image(&execution, branch)
        .unwrap();
    let (_, config) = source
        .capture_authored_images(ordinary.branch(), &execution)
        .unwrap();
    let expected = ordinary.branch().basis();
    let programme = mutation
        .prepare_programme_topology(expected, &image, &config, &execution)
        .unwrap();
    let binding = mutation
        .prepare_composite_binding(&execution, expected, association)
        .unwrap();
    let grant = issuer.admit_original(binding.commitment());
    let cutover = finish(
        mutation
            .begin_composite_programme_publication(
                execution,
                binding,
                grant,
                &mut (),
                &SignalOwnerCancellationSource::new().token(),
                programme,
            )
            .unwrap(),
        &execution,
    );
    assert_ne!(
        cutover.branch().descriptor().definition(),
        ordinary.branch().descriptor().definition()
    );
    assert_eq!(
        basis
            .capture_observed(cutover.branch().basis(), &channel, key(1))
            .unwrap()
            .copy_value(),
        Some(SignalObservedValue::<u64>::Absent),
    );
    mutation
        .publish_observed(
            &execution,
            cutover.branch().basis(),
            &channel,
            key(2),
            23_u64,
            &clock,
        )
        .unwrap()
        .expect("cutover releases the only slot for a different key");
}

fn open_owner(
    runtime: SignalRuntime<(), (), (), (), ()>,
    home: HomeIdentity,
    execution: &ExecutionRequest<'_, '_>,
) -> SignalDurableOwner<(), (), (), (), ()> {
    let medium = MemorySignalJournal::new(home, execution);
    let identities = SignalRecordedIdentityContribution::empty(medium.owner());
    let vocabulary = SignalDurableTierVocabulary::declare([((), "base")]).unwrap();
    let mut initial = Box::new(runtime)
        .prepare_initial_authored_source(medium, identities, vocabulary, execution, |_| {
            Ok(SignalBridgeAuthoredSection::from_bridge_bytes(
                ExecutionImmutableBytes::from_external_bytes(Arc::new(Box::new([]))),
            )
            .unwrap())
        })
        .unwrap_or_else(|refusal| panic!("prepare initial source: {:?}", refusal.cause()));
    assert_eq!(
        initial.advance(execution).unwrap(),
        SignalInitialSourceProgress::Published
    );
    initial
        .try_into_published()
        .unwrap_or_else(|_| panic!("the original source must be published"))
        .readmit_authored_owner(&mut SignalOnlyOwnerInstallation, execution)
        .unwrap()
}

fn finish(
    task: SignalDurableAdvanceTask,
    execution: &ExecutionRequest<'_, '_>,
) -> SignalDurableAdvanceOutput {
    let progress = task
        .drive(execution)
        .unwrap_or_else(|refusal| panic!("drive: {:?}", refusal.denial()));
    let SignalDurableAdvanceProgress::Finished(completion) = progress else {
        panic!("the in-memory journal completes synchronously");
    };
    completion
        .into_committed()
        .unwrap_or_else(|completion| panic!("publish: {:?}", completion.fate()))
}
