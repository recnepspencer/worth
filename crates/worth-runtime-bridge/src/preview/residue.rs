//! Compare the two validated reads of one preview inspection packet.
use crate::error::BridgeSnapshotDeliveryStage;
use crate::facade::{
    BridgeDeliveryError, BridgeSnapshotReadErrorKind, BridgeTruthViewEvaluation,
    ValidatedSnapshotReadPacketResult, ValidatedSnapshotReadRecord,
};
use worth_execution::ExecutionRequest;

/// The two selected snapshots and their differing reads, in packet order.
pub struct BridgePreviewResidueReport {
    main: BridgeTruthViewEvaluation,
    preview: BridgeTruthViewEvaluation,
    main_read: ValidatedSnapshotReadPacketResult,
    preview_read: ValidatedSnapshotReadPacketResult,
}

impl BridgePreviewResidueReport {
    pub(super) fn compare(
        main: BridgeTruthViewEvaluation,
        preview: BridgeTruthViewEvaluation,
        execution: ExecutionRequest<'_, '_>,
    ) -> Result<Self, BridgeDeliveryError> {
        let main_read = read(&main, execution)?;
        let preview_read = read(&preview, execution)?;
        Ok(Self {
            main,
            preview,
            main_read,
            preview_read,
        })
    }

    pub const fn main(&self) -> &BridgeTruthViewEvaluation {
        &self.main
    }

    pub const fn preview(&self) -> &BridgeTruthViewEvaluation {
        &self.preview
    }

    /// Each pair carries its request correlation and both value postures.
    /// A present value on only one side is a difference.
    pub fn differences(
        &self,
    ) -> impl Iterator<Item = (&ValidatedSnapshotReadRecord, &ValidatedSnapshotReadRecord)> {
        // Packet validation puts both results in the original request order.
        self.main_read
            .records()
            .iter()
            .zip(self.preview_read.records())
            .filter(|(main, preview)| main != preview)
    }
}

fn read(
    evaluation: &BridgeTruthViewEvaluation,
    execution: ExecutionRequest<'_, '_>,
) -> Result<ValidatedSnapshotReadPacketResult, BridgeDeliveryError> {
    evaluation
        .observation()
        .read_planned_packet(execution)
        .map_err(|cause| {
            use BridgeSnapshotDeliveryStage as Stage;
            use BridgeSnapshotReadErrorKind as Kind;
            let stage = match cause.kind() {
                Kind::SnapshotIdentityMismatch => {
                    return BridgeDeliveryError::new(
                        crate::facade::BridgeDeliveryErrorKind::SnapshotIdentityMismatch,
                        cause.to_string(),
                    )
                }
                Kind::DuplicateRecord
                | Kind::RecordCountMismatch
                | Kind::MissingRecord
                | Kind::ExtraRecord
                | Kind::ProjectionMaskRejected
                | Kind::AspectContractValidationDenied => Stage::ContractValidation,
                Kind::ExecutionDenied(_)
                | Kind::ObservationRead(_)
                | Kind::ExternalSnapshotReadFailure => Stage::Read,
            };
            BridgeDeliveryError::new(cause.delivery_kind(stage), cause.to_string())
        })
}
