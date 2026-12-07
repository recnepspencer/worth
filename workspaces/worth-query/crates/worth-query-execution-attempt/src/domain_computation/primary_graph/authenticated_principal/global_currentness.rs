//! Live global identity evidence paired with the exact branch grant subject.
use std::sync::Weak;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    AspectFieldLocator, AspectValue, ContractValidatedAspectValueView,
};
use worth_query_execution_contracts::facade::{
    WorthQueryPrincipalResolutionDenial, WorthQueryPrincipalResolutionDenialKind,
    WorthQueryPrincipalResolutionRefusalKind,
};
use worth_relational::facade::{
    identity::{EntityId, KindId},
    runtime::RelationalRuntime,
    snapshots::SnapshotHandle,
};
use worth_runtime_world::facade::{ExpectedSubstrateRev, GlobalRelationalWorld, SubstrateSeq};

#[derive(Clone)]
pub struct GlobalPrincipalCurrentness {
    world: Weak<GlobalRelationalWorld>,
    revision: ExpectedSubstrateRev,
    subject: EntityId,
    kind: KindId,
    locator: AspectFieldLocator,
    key: AspectValue,
}

impl GlobalPrincipalCurrentness {
    pub fn new(
        world: Weak<GlobalRelationalWorld>,
        revision: ExpectedSubstrateRev,
        subject: EntityId,
        kind: KindId,
        locator: AspectFieldLocator,
        key: AspectValue,
    ) -> Self {
        Self {
            world,
            revision,
            subject,
            kind,
            locator,
            key,
        }
    }

    pub const fn sequence(&self) -> SubstrateSeq {
        self.revision.sequence()
    }

    pub(crate) const fn subject_kind(&self) -> KindId {
        self.kind
    }

    /// The branch grant subject this identity resolved to.
    pub const fn subject(&self) -> EntityId {
        self.subject
    }

    /// The branch subject field that holds the global principal identity.
    pub const fn subject_locator(&self) -> &AspectFieldLocator {
        &self.locator
    }

    /// Whether the global registry is still at the revision this identity
    /// was resolved on. Any later global commit answers `false`.
    pub fn revision_is_current(&self) -> bool {
        self.world
            .upgrade()
            .and_then(|world| world.snapshot().ok().map(|current| current.rev()))
            == Some(self.revision)
    }

    pub fn validate(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        binding: &str,
    ) -> Result<(), WorthQueryPrincipalResolutionDenial> {
        let stale = || {
            WorthQueryPrincipalResolutionDenial::new(
                WorthQueryPrincipalResolutionDenialKind::Refused(
                    WorthQueryPrincipalResolutionRefusalKind::StalePrincipalProof,
                ),
                binding,
            )
        };
        if !self.revision_is_current() {
            return Err(stale());
        }
        let view = runtime
            .read_truth()
            .project_snapshot_in_request(snapshot, execution)
            .map_err(|_| stale())?
            .ok_or_else(stale)?;
        let matching = view
            .read_exact_entity_state(execution, self.subject, |metadata, state| {
                if metadata.kind_id != self.kind {
                    return false;
                }
                let value = state.and_then(|row| row.get(self.locator.aspect().aspect_key()));
                value.is_some_and(|value| match value.view() {
                    ContractValidatedAspectValueView::Scalar(value) => value == &self.key,
                    ContractValidatedAspectValueView::Struct(value) => {
                        value.get(&self.locator.field_path().fields()[0]) == Some(&self.key)
                    }
                })
            })
            .map_err(|_| stale())?;
        matching
            .filter(|matched| *matched)
            .map(|_| ())
            .ok_or_else(stale)
    }
}
