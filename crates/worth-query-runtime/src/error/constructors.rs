//! Public constructors on opaque [`Error`].

use worth_id::{CommitId, EntityId};

use super::{Error, ErrorInner, Violation};

impl Error {
    /// Construct a `NotFound` refusal for `entity`.
    pub fn not_found_entity(entity: EntityId) -> Self {
        Self::from_inner(ErrorInner::NotFound(entity))
    }

    /// Construct a declared invariant refusal for `rule` and `message`.
    pub fn invariant_violation(rule: &'static str, message: impl Into<Box<str>>) -> Self {
        Self::from_inner(ErrorInner::Invariant(Violation::new(rule, message.into())))
    }

    /// Construct a `ReleaseUnavailable` refusal.
    pub fn release_unavailable() -> Self {
        Self::from_inner(ErrorInner::ReleaseUnavailable)
    }

    /// Construct a `SnapshotStale` refusal.
    pub fn snapshot_stale(commit: CommitId) -> Self {
        Self::from_inner(ErrorInner::SnapshotStale { commit })
    }

    /// Construct a `Contended` refusal.
    pub fn contended(attempts: u8) -> Self {
        Self::from_inner(ErrorInner::Contended { attempts })
    }

    /// Construct a `LeaseChanged` refusal.
    pub fn lease_changed() -> Self {
        Self::from_inner(ErrorInner::LeaseChanged)
    }

    /// Construct a `ForeignView` refusal.
    pub fn foreign_view() -> Self {
        Self::from_inner(ErrorInner::ForeignView)
    }

    /// Construct a `LiveClosed` refusal.
    pub fn live_closed() -> Self {
        Self::from_inner(ErrorInner::LiveClosed)
    }

    /// Construct an `EffectHandler` refusal.
    pub fn effect_handler(reason: impl Into<Box<str>>) -> Self {
        Self::from_inner(ErrorInner::EffectHandler {
            reason: reason.into(),
        })
    }

    /// Construct an `ObservationUnavailable` refusal.
    pub fn observation_unavailable() -> Self {
        Self::from_inner(ErrorInner::ObservationUnavailable)
    }

    /// Construct an `InvalidReport` refusal.
    pub fn invalid_report() -> Self {
        Self::from_inner(ErrorInner::InvalidReport)
    }

    /// Construct an `ObservationCapacity` refusal.
    pub fn observation_capacity() -> Self {
        Self::from_inner(ErrorInner::ObservationCapacity)
    }

    /// Construct an `Undeclared` refusal.
    pub fn undeclared(name: &'static str) -> Self {
        Self::from_inner(ErrorInner::Undeclared { name })
    }

    /// Construct an `Unsupported` refusal.
    pub fn unsupported(item: &'static str, why: &'static str) -> Self {
        Self::from_inner(ErrorInner::Unsupported { item, why })
    }
}
