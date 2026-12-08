//! Keep review frontier custody bound to this Home's retention owner.
use std::sync::Arc;
use worth_runtime_world::facade::{LeaseState, PinId, RetentionPortDenial};
use worth_store_application::{ReviewFrontierRetention, VolatileHomeRetention};

use super::HomeBranchCustody;
use crate::application_home::{HomeForkCatalog, HomeForkDenial, HomeForkRetention};

pub(super) enum ReviewFrontierOwner {
    Directory(Arc<HomeForkCatalog>),
    Memory(VolatileHomeRetention),
}

impl ReviewFrontierOwner {
    fn retention(&self) -> Result<HomeForkRetention, HomeForkDenial> {
        match self {
            Self::Directory(catalog) => catalog.retention(),
            Self::Memory(owner) => Ok(HomeForkRetention::Memory(owner.clone())),
        }
    }
}

impl HomeForkRetention {
    fn review_scope(&self) -> ReviewFrontierRetention<'_> {
        match self {
            Self::Directory(owner) => ReviewFrontierRetention::Directory(owner),
            Self::Memory(owner) => ReviewFrontierRetention::Memory(owner),
        }
    }
}

impl HomeBranchCustody {
    pub(crate) fn capture_review_frontier(&self) -> Result<PinId, HomeForkDenial> {
        Ok(self
            .review_frontiers
            .retention()?
            .review_scope()
            .capture()?)
    }

    pub(crate) fn installed_review_frontiers(&self) -> Result<Vec<PinId>, HomeForkDenial> {
        Ok(self
            .review_frontiers
            .retention()?
            .review_scope()
            .installed()?)
    }

    pub(crate) fn validate_review_frontier(&self, pin: PinId) -> Result<(), HomeForkDenial> {
        let retention = self.review_frontiers.retention()?;
        if retention.state(pin) != LeaseState::Active {
            return Err(RetentionPortDenial::LeaseExpired.into());
        }
        retention.frontier(pin)?;
        Ok(())
    }

    pub(crate) fn expire_review_frontier(&self, pin: PinId) -> Result<LeaseState, HomeForkDenial> {
        Ok(self
            .review_frontiers
            .retention()?
            .review_scope()
            .expire(pin)?)
    }
}
