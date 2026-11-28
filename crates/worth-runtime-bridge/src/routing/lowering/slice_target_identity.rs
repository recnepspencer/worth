use crate::canonical_digest::canonical_digest;
use crate::identity::{BridgeIdentity, SubscriptionSliceTargetIdentityTag};
use crate::input::envelope::BridgeCommittedPatchTarget;
use crate::mapping::SubscriptionSliceKind;

pub(super) type BridgeSubscriptionSliceTargetIdentity =
    BridgeIdentity<SubscriptionSliceTargetIdentityTag>;
enum SubscriptionTargetMaskIdentityTag {}
type BridgeSubscriptionTargetMaskIdentity = BridgeIdentity<SubscriptionTargetMaskIdentityTag>;

pub(super) fn subscription_slice_target_identity(
    entity_identity: &str,
    committed_patch_target: &BridgeCommittedPatchTarget,
    slice_kind: &SubscriptionSliceKind,
) -> BridgeSubscriptionSliceTargetIdentity {
    let target_mask_identity = subscription_target_mask_identity(committed_patch_target);
    let basis = subscription_slice_target_identity_basis(
        entity_identity,
        &target_mask_identity,
        slice_kind,
    );
    let digest = canonical_digest(&basis).for_domain("subscription-slice-target");
    BridgeSubscriptionSliceTargetIdentity::admit_bridge_owned(digest)
}

fn subscription_target_mask_identity(
    committed_patch_target: &BridgeCommittedPatchTarget,
) -> BridgeSubscriptionTargetMaskIdentity {
    let basis = format!(
        "subscription-target-mask|target={}",
        committed_patch_target.canonical_basis()
    );
    let digest = canonical_digest(&basis).for_domain("subscription-target-mask");
    BridgeSubscriptionTargetMaskIdentity::admit_bridge_owned(digest)
}

fn subscription_slice_target_identity_basis(
    entity_identity: &str,
    target_mask_identity: &BridgeSubscriptionTargetMaskIdentity,
    slice_kind: &SubscriptionSliceKind,
) -> String {
    format!(
        "subscription-slice-target|entity={}|target-proof={}|slice-kind={}",
        entity_identity,
        target_mask_identity.as_str(),
        subscription_slice_kind_label(slice_kind),
    )
}

fn subscription_slice_kind_label(slice_kind: &SubscriptionSliceKind) -> &'static str {
    match slice_kind {
        SubscriptionSliceKind::SignalAspect => "signal-aspect",
        SubscriptionSliceKind::SignalField => "signal-field",
        SubscriptionSliceKind::SignalLens => "signal-lens",
        SubscriptionSliceKind::SignalRegion => "signal-region",
        SubscriptionSliceKind::SignalPartition => "signal-partition",
        SubscriptionSliceKind::SignalFacet => "signal-facet",
        SubscriptionSliceKind::SignalLifecycle => "signal-lifecycle",
        SubscriptionSliceKind::RegisteredCoarseWidening => "registered-coarse-widening",
    }
}
