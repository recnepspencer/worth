use std::borrow::Cow;
use std::sync::Arc;

use worth_foundational::facade::{
    AspectFieldLocator, AspectKey, AspectLocator, AspectMask, ProjectionMask,
};

use crate::identity::record::BridgeRecordIdentity;
use crate::mapping::SubscriptionSliceKind;
use crate::mapping::TruthDeltaSurfaceKind;
use crate::relational_source::identity_parts::RelationalBridgeRecordIdentityParts;
use crate::routing::matching::FineGrainedMatchStatus;
use crate::routing::surfaces::TruthDeltaSurface;
use crate::snapshot::SnapshotReadContract;

use super::slice_target_identity::{
    subscription_slice_target_identity, BridgeSubscriptionSliceTargetIdentity,
};

use super::slice_support::subscription_slice_canonical_basis;
#[cfg(test)]
use super::slice_support::{
    assert_subscription_slice_target_shape, subscription_committed_patch_target,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeSubscriptionSlice {
    record: BridgeRecordIdentity,
    aspect_locator: AspectLocator,
    field_locator: Option<AspectFieldLocator>,
    projection_mask: AspectMask<ProjectionMask>,
    slice_target_identity: BridgeSubscriptionSliceTargetIdentity,
    snapshot_read_contract: SnapshotReadContract,
    native_target_basis: Arc<str>,
    surface_kind: TruthDeltaSurfaceKind,
    slice_kind: SubscriptionSliceKind,
    match_status: FineGrainedMatchStatus,
    canonical_basis: Arc<str>,
}

impl BridgeSubscriptionSlice {
    pub(crate) fn from_truth_delta_surface(
        surface: &TruthDeltaSurface,
        snapshot_read_contract: SnapshotReadContract,
        slice_kind: SubscriptionSliceKind,
        match_status: FineGrainedMatchStatus,
    ) -> Self {
        let projection_mask = surface.projection_mask().clone();
        let slice_target_identity = subscription_slice_target_identity(
            surface.entity_identity().as_ref(),
            surface.target(),
            &slice_kind,
        );
        let canonical_basis = subscription_slice_canonical_basis(
            slice_target_identity.as_str(),
            snapshot_read_contract.canonical_basis(),
            match_status,
        );
        Self {
            record: surface.record().clone(),
            aspect_locator: surface.aspect_locator().clone(),
            field_locator: surface.field_locator().cloned(),
            projection_mask,
            slice_target_identity,
            snapshot_read_contract,
            native_target_basis: Arc::from(surface.native_target_basis()),
            surface_kind: surface.surface_kind(),
            slice_kind,
            match_status,
            canonical_basis: canonical_basis.into(),
        }
    }

    pub fn entity_identity(&self) -> Cow<'_, str> {
        self.record.reporting_label()
    }

    pub(crate) fn record(&self) -> &BridgeRecordIdentity {
        &self.record
    }

    pub fn relational_record_identity_parts(&self) -> Option<RelationalBridgeRecordIdentityParts> {
        self.record.relational()
    }

    #[cfg(test)]
    pub(crate) fn native_target_basis(&self) -> &str {
        &self.native_target_basis
    }

    #[cfg(test)]
    pub(crate) fn from_continuity_parts(
        record: BridgeRecordIdentity,
        aspect_locator: AspectLocator,
        field_locator: Option<AspectFieldLocator>,
        projection_mask: AspectMask<ProjectionMask>,
        snapshot_read_contract: SnapshotReadContract,
        surface_kind: TruthDeltaSurfaceKind,
        slice_kind: SubscriptionSliceKind,
        match_status: FineGrainedMatchStatus,
    ) -> Self {
        assert_subscription_slice_target_shape(
            field_locator.as_ref(),
            &projection_mask,
            surface_kind,
        );
        let committed_patch_target = subscription_committed_patch_target(
            &aspect_locator,
            field_locator.as_ref(),
            &projection_mask,
            surface_kind,
        );
        let native_target_basis = committed_patch_target.canonical_basis();
        let slice_target_identity = subscription_slice_target_identity(
            record.reporting_label().as_ref(),
            &committed_patch_target,
            &slice_kind,
        );
        let canonical_basis = subscription_slice_canonical_basis(
            slice_target_identity.as_str(),
            snapshot_read_contract.canonical_basis(),
            match_status,
        );
        Self {
            record,
            aspect_locator,
            field_locator,
            projection_mask,
            slice_target_identity,
            snapshot_read_contract,
            native_target_basis: Arc::from(native_target_basis),
            surface_kind,
            slice_kind,
            match_status,
            canonical_basis: canonical_basis.into(),
        }
    }

    pub fn aspect_key(&self) -> &AspectKey {
        self.aspect_locator.aspect_key()
    }

    pub fn aspect_locator(&self) -> &AspectLocator {
        &self.aspect_locator
    }

    pub fn field_locator(&self) -> Option<&AspectFieldLocator> {
        self.field_locator.as_ref()
    }

    pub fn projection_mask(&self) -> &AspectMask<ProjectionMask> {
        &self.projection_mask
    }

    #[cfg(test)]
    pub(crate) fn slice_target_identity(&self) -> &BridgeSubscriptionSliceTargetIdentity {
        &self.slice_target_identity
    }

    pub fn snapshot_read_contract(&self) -> &SnapshotReadContract {
        &self.snapshot_read_contract
    }

    pub fn surface_kind(&self) -> TruthDeltaSurfaceKind {
        self.surface_kind
    }

    pub fn slice_kind(&self) -> &SubscriptionSliceKind {
        &self.slice_kind
    }

    pub fn match_status(&self) -> FineGrainedMatchStatus {
        self.match_status
    }

    pub(crate) fn canonical_basis(&self) -> &str {
        self.canonical_basis.as_ref()
    }
}

impl PartialOrd for BridgeSubscriptionSlice {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for BridgeSubscriptionSlice {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.canonical_basis.cmp(&other.canonical_basis)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalSubscriptionSlices {
    slices: Arc<[BridgeSubscriptionSlice]>,
}

impl CanonicalSubscriptionSlices {
    pub(crate) fn new(slices: Vec<BridgeSubscriptionSlice>) -> Self {
        Self {
            slices: Arc::from(slices),
        }
    }

    pub fn slices(&self) -> &[BridgeSubscriptionSlice] {
        &self.slices
    }

    pub(crate) fn shared(&self) -> &Arc<[BridgeSubscriptionSlice]> {
        &self.slices
    }

    pub fn len(&self) -> usize {
        self.slices.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slices.is_empty()
    }
}
