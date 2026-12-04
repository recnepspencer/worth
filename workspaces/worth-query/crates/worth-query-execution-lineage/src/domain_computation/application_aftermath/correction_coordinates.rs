//! Transportable source coordinates are resolved against actual completed native evidence.
use super::WorthQueryRecordedCorrectionSource;
use worth_foundational::facade::WorldOwnerCoordinate;
use worth_query_execution_contracts::facade::WorthQueryCorrectionSourceCoordinates;
use worth_query_execution_contracts::facade::WorthQueryCorrectionSourceMember;
use worth_relational::facade::history::RelationalCommitReceipt;

impl WorthQueryRecordedCorrectionSource {
    pub fn world_owner_coordinate(&self) -> WorldOwnerCoordinate {
        match self.world().owner_identity().durable() {
            Some(owner) => WorldOwnerCoordinate::Home { owner },
            None => WorldOwnerCoordinate::MemoryOnly {
                observation: self.world().owner_identity().get(),
            },
        }
    }
    pub fn coordinates(&self) -> WorthQueryCorrectionSourceCoordinates {
        WorthQueryCorrectionSourceCoordinates::new(
            self.world_owner_coordinate(),
            self.world().ordinal(),
            self.relational().clone(),
            self.member(),
        )
    }
}
