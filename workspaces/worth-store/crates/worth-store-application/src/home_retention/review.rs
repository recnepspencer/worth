//! Whole-frontier pins owned by the Home's branch review ledger.
use worth_runtime_world::facade::{
    LeaseState, NestedDropPolicy, PinId, PinScope, PinSpec, RetentionPortDenial,
    RuntimeWorldRetentionPort,
};

use super::{volatile::VolatileHomeRetention, DurableHomeRetention};

/// The review catalog's reserved retention scope.
pub enum ReviewFrontierRetention<'a> {
    Directory(&'a DurableHomeRetention),
    Memory(&'a VolatileHomeRetention),
}

const SCOPE: PinScope = PinScope::new(0x7265_7669_6577);

pub(super) fn require_caller_scope(scope: PinScope) -> Result<(), RetentionPortDenial> {
    if scope == SCOPE {
        return Err(RetentionPortDenial::CatalogOwnedPin);
    }
    Ok(())
}

impl ReviewFrontierRetention<'_> {
    pub fn capture(self) -> Result<PinId, RetentionPortDenial> {
        let spec = PinSpec {
            scope: SCOPE,
            parent_pin: None,
            nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
        };
        let lease = match self {
            Self::Directory(owner) => owner.capture_owned_frontier(spec),
            Self::Memory(owner) => owner.capture_owned_frontier(spec),
        }?;
        Ok(lease.into_catalog_pin().0)
    }

    pub fn installed(self) -> Result<Vec<PinId>, RetentionPortDenial> {
        match self {
            Self::Directory(owner) => owner.pins_in_scope(SCOPE),
            Self::Memory(_) => Ok(Vec::new()),
        }
    }

    pub fn expire(self, pin: PinId) -> Result<LeaseState, RetentionPortDenial> {
        let scope = match &self {
            Self::Directory(owner) => owner.scope_of(pin)?,
            Self::Memory(owner) => owner.scope_of(pin),
        };
        if scope != Some(SCOPE) {
            let state = match &self {
                Self::Directory(owner) => owner.lease_state(pin),
                Self::Memory(owner) => owner.lease_state(pin),
            };
            return if state.unwrap_or(LeaseState::Expired) == LeaseState::Expired {
                Ok(LeaseState::Expired)
            } else {
                Err(RetentionPortDenial::CatalogOwnedPin)
            };
        }
        let transition = match self {
            Self::Directory(owner) => owner.expire_owned_frontier(pin),
            Self::Memory(owner) => owner.expire_owned_frontier(pin),
        }?;
        Ok(transition.state())
    }
}
