//! A concrete codec and recompute route for the derived Signal oracle.
use super::{program, WorldHomeFixture};
use std::sync::atomic::AtomicUsize;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::DurableProductBranchReference;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_runtime_world::facade::ProductBranchObservation;
use worth_signal::facade::durability::{
    DisclosureScopeKey, InputDependencyDigest, OverlayEntryKey, SchemaVersionDigest,
};

impl WorldHomeFixture {
    pub fn persist_derived_signal_overlay(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        value: u64,
    ) -> (DurableProductBranchReference, OverlayEntryKey) {
        let branch = self
            .home
            .world()
            .observation_port()
            .observe_root_product_branch()
            .unwrap();
        self.persist_derived_signal_overlay_for(&branch, execution, value)
            .expect("publish the selected derived page")
    }

    pub fn persist_derived_signal_overlay_for(
        &self,
        branch: &ProductBranchObservation,
        execution: &ExecutionRequest<'_, '_>,
        value: u64,
    ) -> Option<(DurableProductBranchReference, OverlayEntryKey)> {
        let source = self.admit_initial_program_source(branch);
        let overlay = self.home.signal_overlay(branch, &source)?;
        let reference = branch.durable_product_reference().ok()??;
        let key = key(overlay.schema_version());
        overlay.persist(
            0,
            key.disclosure_scope_key,
            execution,
            &[(key, &value.to_be_bytes())],
        )?;
        Some((reference, key))
    }

    pub fn read_derived_signal_overlay(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        calls: &AtomicUsize,
    ) -> u64 {
        let branch = self
            .home
            .world()
            .observation_port()
            .observe_root_product_branch()
            .unwrap();
        let source = self.admit_initial_program_source(&branch);
        let overlay = self.home.signal_overlay(&branch, &source).unwrap();
        overlay
            .lookup_or_recompute(
                0,
                key(overlay.schema_version()),
                execution,
                |bytes| Some(u64::from_be_bytes(bytes.try_into().ok()?)),
                |branch| {
                    Ok::<_, std::convert::Infallible>(self.demand_reference_signal_branch(
                        execution,
                        calls,
                        branch.clone(),
                    ))
                },
            )
            .unwrap()
    }
}

fn key(schema_version_digest: SchemaVersionDigest) -> OverlayEntryKey {
    let (_, node_id) = program();
    OverlayEntryKey {
        node_id,
        input_dependency_digest: InputDependencyDigest::from_inputs(&[]).unwrap(),
        disclosure_scope_key: DisclosureScopeKey(CanonicalDigestId::new([1; 32])),
        schema_version_digest,
    }
}
