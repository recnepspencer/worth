use worth_store_buffer_pool::PhysicalFrameLease;
use worth_store_physical_format::PhysicalRootRoutingBlock;
use worth_store_physical_integrity::{
    validate_root_routing_block, validate_segment_membership_block,
    IntegrityValidatedRootRoutingBlock, IntegrityValidatedSegmentMembershipBlock,
    PhysicalArtifactScope, RootRoutingBlockIntegrityValidation,
    SegmentMembershipBlockIntegrityValidation, UntrustedPhysicalArtifact,
};

use super::{
    denial::ResidentIntegrityAdmissionDenial, load::ResidentAdmissionContext,
    record_binding::ResidentIntegrityRecordBinding,
};

pub(in crate::physical_runtime) struct IntegrityAdmittedResidentRootRoutingBlock<'frame> {
    source: ResidentIntegrityRecordBinding<'frame>,
    decoded: Option<PhysicalRootRoutingBlock>,
}

pub(in crate::physical_runtime) struct IntegrityAdmittedResidentSegmentMembershipBlock<'frame> {
    source: ResidentIntegrityRecordBinding<'frame>,
}

pub(in crate::physical_runtime) struct IntegrityAdmittedResidentRootRoutingView<'frame> {
    lease: &'frame PhysicalFrameLease,
    scope: PhysicalArtifactScope,
    decoded: Option<PhysicalRootRoutingBlock>,
}

pub(in crate::physical_runtime) struct IntegrityAdmittedResidentSegmentMembershipView<'frame> {
    lease: &'frame PhysicalFrameLease,
    scope: PhysicalArtifactScope,
}

pub(in crate::physical_runtime) fn admit_resident_root_routing_block<'frame>(
    lease: &'frame PhysicalFrameLease,
    scope: PhysicalArtifactScope,
    context: ResidentAdmissionContext<'_>,
) -> Result<IntegrityAdmittedResidentRootRoutingBlock<'frame>, ResidentIntegrityAdmissionDenial> {
    if let Some(source) = context.reuse(lease, scope)? {
        return Ok(IntegrityAdmittedResidentRootRoutingBlock {
            source,
            decoded: None,
        });
    }
    let input = context.exact_input(lease, scope)?;
    context.observe_fresh_validation();
    match validate_root_routing_block(input, scope).0 {
        RootRoutingBlockIntegrityValidation::Intact(validated) => {
            bind_root_routing(lease, input, validated, context)
        }
        RootRoutingBlockIntegrityValidation::Rejected(rejection) => {
            context.validation_rejected(rejection)
        }
    }
}

pub(in crate::physical_runtime) fn admit_resident_segment_membership_block<'frame>(
    lease: &'frame PhysicalFrameLease,
    scope: PhysicalArtifactScope,
    context: ResidentAdmissionContext<'_>,
) -> Result<IntegrityAdmittedResidentSegmentMembershipBlock<'frame>, ResidentIntegrityAdmissionDenial>
{
    if let Some(source) = context.reuse(lease, scope)? {
        return Ok(IntegrityAdmittedResidentSegmentMembershipBlock { source });
    }
    let input = context.exact_input(lease, scope)?;
    context.observe_fresh_validation();
    match validate_segment_membership_block(input, scope).0 {
        SegmentMembershipBlockIntegrityValidation::Intact(validated) => {
            bind_segment_membership(lease, input, validated, context)
        }
        SegmentMembershipBlockIntegrityValidation::Rejected(rejection) => {
            context.validation_rejected(rejection)
        }
    }
}

fn bind_root_routing<'frame>(
    lease: &'frame PhysicalFrameLease,
    input: UntrustedPhysicalArtifact<'frame>,
    validated: IntegrityValidatedRootRoutingBlock<'frame>,
    context: ResidentAdmissionContext<'_>,
) -> Result<IntegrityAdmittedResidentRootRoutingBlock<'frame>, ResidentIntegrityAdmissionDenial> {
    if !validated.matches_input(input) {
        return context.deny(ResidentIntegrityAdmissionDenial::SourceIncarnationMismatch);
    }
    let scope = validated.scope();
    let (record, decoded) = validated.into_parts();
    let source = context.bind_validated(lease, scope, record)?;
    Ok(IntegrityAdmittedResidentRootRoutingBlock {
        source,
        decoded: Some(decoded),
    })
}

fn bind_segment_membership<'frame>(
    lease: &'frame PhysicalFrameLease,
    input: UntrustedPhysicalArtifact<'frame>,
    validated: IntegrityValidatedSegmentMembershipBlock<'frame>,
    context: ResidentAdmissionContext<'_>,
) -> Result<IntegrityAdmittedResidentSegmentMembershipBlock<'frame>, ResidentIntegrityAdmissionDenial>
{
    if !validated.matches_input(input) {
        return context.deny(ResidentIntegrityAdmissionDenial::SourceIncarnationMismatch);
    }
    let scope = validated.scope();
    let source = context.bind_validated(lease, scope, validated.into_validation_record())?;
    Ok(IntegrityAdmittedResidentSegmentMembershipBlock { source })
}

impl<'frame> IntegrityAdmittedResidentRootRoutingBlock<'frame> {
    pub(in crate::physical_runtime) fn with_owner_decoder<T>(
        self,
        context: ResidentAdmissionContext<'_>,
        decoder: impl for<'view> FnOnce(IntegrityAdmittedResidentRootRoutingView<'view>) -> T,
    ) -> Result<T, ResidentIntegrityAdmissionDenial> {
        context.with_owner_decoder(self.source, |lease, scope| {
            decoder(IntegrityAdmittedResidentRootRoutingView {
                lease,
                scope,
                decoded: self.decoded,
            })
        })
    }
}

impl<'frame> IntegrityAdmittedResidentSegmentMembershipBlock<'frame> {
    pub(in crate::physical_runtime) fn with_owner_decoder<T>(
        self,
        context: ResidentAdmissionContext<'_>,
        decoder: impl for<'view> FnOnce(IntegrityAdmittedResidentSegmentMembershipView<'view>) -> T,
    ) -> Result<T, ResidentIntegrityAdmissionDenial> {
        context.with_owner_decoder(self.source, |lease, scope| {
            decoder(IntegrityAdmittedResidentSegmentMembershipView { lease, scope })
        })
    }
}

impl IntegrityAdmittedResidentRootRoutingView<'_> {
    pub(in crate::physical_runtime) fn project_block(
        self,
        capacity: u16,
    ) -> Result<
        worth_store_physical_format::PhysicalRootRoutingBlock,
        worth_store_physical_format::BoundedRootRoutingBlockDecodeDenial,
    > {
        use worth_store_physical_format::{
            RootRoutingBlockDecodeLimits, RootRoutingBlockDenial, DURABLE_FRAME_HEADER_BYTES,
        };
        if let Some(decoded) = self.decoded {
            // Integrity checked the format maximum. The referencing root can
            // declare a narrower capacity, which still limits this projection.
            let count = match &decoded {
                PhysicalRootRoutingBlock::Leaf { entries, .. } => entries.len(),
                PhysicalRootRoutingBlock::Branch { children, .. } => children.len(),
            };
            if count > usize::from(capacity) {
                return Err(RootRoutingBlockDenial::IdentityOrCapacity.into());
            }
            return Ok(decoded);
        }
        let identity = self
            .scope
            .root_routing_block_identity()
            .expect("admitted family scope");
        PhysicalRootRoutingBlock::project_payload(
            &self.lease[DURABLE_FRAME_HEADER_BYTES..],
            identity.reference().block(),
            capacity,
            RootRoutingBlockDecodeLimits {
                leaf_entries: u64::from(capacity),
                branch_children: u64::from(capacity),
            },
            self.lease[9],
        )
    }
}

impl IntegrityAdmittedResidentSegmentMembershipView<'_> {
    pub(in crate::physical_runtime) fn project_block(
        &self,
        capacity: u16,
    ) -> Result<
        worth_store_physical_format::PhysicalSegmentMembershipBlock,
        worth_store_physical_format::BoundedSegmentMembershipBlockDecodeDenial,
    > {
        use worth_store_physical_format::{
            PhysicalSegmentMembershipBlock, SegmentMembershipBlockDecodeLimits,
            DURABLE_FRAME_HEADER_BYTES,
        };
        let identity = self
            .scope
            .segment_membership_block_identity()
            .expect("admitted family scope");
        PhysicalSegmentMembershipBlock::project_payload(
            &self.lease[DURABLE_FRAME_HEADER_BYTES..],
            identity.reference().block(),
            capacity,
            SegmentMembershipBlockDecodeLimits {
                leaf_entries: u64::from(capacity),
                branch_children: u64::from(capacity),
            },
        )
    }
}
