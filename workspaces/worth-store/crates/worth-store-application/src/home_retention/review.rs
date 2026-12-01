//! Whole-frontier pins owned by the Home's branch review ledger.
use worth_runtime_world::facade::{
    LeaseState, NestedDropPolicy, PinId, PinScope, PinSpec, RetentionPortDenial,
};

use crate::{
    HomeBranchCustody, HomeForkCatalog, HomeForkDenial, HomeForkRetention, VolatileHomeRetention,
};
use std::sync::Arc;

pub(crate) enum ReviewFrontierOwner {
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

const SCOPE: PinScope = PinScope::new(0x7265_7669_6577);

pub(super) fn require_caller_scope(scope: PinScope) -> Result<(), RetentionPortDenial> {
    if scope == SCOPE {
        return Err(RetentionPortDenial::CatalogOwnedPin);
    }
    Ok(())
}

impl HomeBranchCustody {
    pub(crate) fn capture_review_frontier(&self) -> Result<PinId, HomeForkDenial> {
        let spec = PinSpec {
            scope: SCOPE,
            parent_pin: None,
            nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
        };
        let lease = match self.review_frontiers.retention()? {
            HomeForkRetention::Directory(owner) => owner.capture_owned_frontier(spec),
            HomeForkRetention::Memory(owner) => owner.capture_owned_frontier(spec),
        }?;
        Ok(lease.into_catalog_pin().0)
    }

    pub(crate) fn installed_review_frontiers(&self) -> Result<Vec<PinId>, HomeForkDenial> {
        self.review_frontiers.retention()?.pins_in_scope(SCOPE)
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
        let retention = self.review_frontiers.retention()?;
        let scope = match &retention {
            HomeForkRetention::Directory(owner) => owner.scope_of(pin)?,
            HomeForkRetention::Memory(owner) => owner.scope_of(pin),
        };
        if scope != Some(SCOPE) {
            return if retention.state(pin) == LeaseState::Expired {
                Ok(LeaseState::Expired)
            } else {
                Err(RetentionPortDenial::CatalogOwnedPin.into())
            };
        }
        let transition = match retention {
            HomeForkRetention::Directory(owner) => owner.expire_owned_frontier(pin),
            HomeForkRetention::Memory(owner) => owner.expire_owned_frontier(pin),
        }?;
        Ok(transition.state())
    }
}
