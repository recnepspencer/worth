//! Install actual operation/recovery and original input tickets before any step.
use super::{owner::HomeCheckpointAttempt, ApplicationHomeCheckpointDenial as Denial};
use std::sync::Arc;
use worth_store::physical_runtime::*;

pub(super) fn start(
    serving: &ServingPhysicalRuntime,
    attempt: &Arc<HomeCheckpointAttempt>,
    prepared: super::preparation::PreparedHomeInput,
    context: &mut worth_execution::MapKernelContext<'_, '_>,
    lease: Option<&worth_execution::ExecutionResourceLease<'_>>,
) -> Result<(), Denial> {
    let super::preparation::PreparedHomeInput {
        mut staging,
        payload,
        members,
        member_memory,
        transport_memory,
        generation,
        identity,
    } = prepared;
    let crate::frame_encoding::EncodedHomeFrame { bytes, memory } = payload;
    let admitted = (|| {
        attempt
            .native()
            .expect("unsubmitted attempt owns its capture")
            .validate_publication()
            .map_err(Denial::Native)?;
        attempt
            .world()
            .ok_or_else(|| Denial::RecoveryRequired(attempt.observation()))?
            .validate_publication()
            .map_err(Denial::World)?;
        attempt.bind_manifest(identity)?;
        *attempt
            .input_memory
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(Arc::new(
            super::input_memory::CheckpointInputMemory::new(
                memory,
                member_memory,
                transport_memory,
            ),
        ));
        let view = context
            .retain_interruption_view(lease)
            .map_err(Denial::InterruptionView)?;
        let records = serving.anchored_records().map_err(Denial::Unavailable)?;
        Ok((view, records))
    })();
    // Every refusal before the publication starts releases the staged chunks.
    let (view, records) = match admitted {
        Ok(admitted) => admitted,
        Err(refusal) => return Err(super::chunk_staging::release_from(serving, staging, refusal)),
    };
    let publication = AnchoredRecordPublication::new(
        super::chunk_staging::anchor(),
        generation,
        bytes,
        crate::open::physical_admission::placement(),
        super::chunk_staging::deadline(),
    )
    .with_members(members);
    // Finalizing adopts every chunk the capture staged; the anchor advance
    // that selects the manifest is still the single commit point.
    match staging.start_finalize(&records, publication, view) {
        AnchoredRecordPublicationStart::Ready {
            operation,
            recovery,
        } => {
            attempt
                .physical
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .install(operation, recovery);
            Ok(())
        }
        AnchoredRecordPublicationStart::AlreadyPublished(receipt) => {
            let (AnchoredRecordPublished::Published(membership)
            | AnchoredRecordPublished::AlreadyPublished(membership)) = receipt;
            attempt.selected(membership);
            Ok(())
        }
        AnchoredRecordPublicationStart::Refused(cause) => Err(super::chunk_staging::release(
            staging,
            &records,
            Denial::PhysicalPublication(cause),
        )),
    }
}
