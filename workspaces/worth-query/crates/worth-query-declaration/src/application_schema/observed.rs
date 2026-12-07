//! Typed application declarations for bounded process-local observations.

use std::num::{NonZeroU64, NonZeroUsize};
use std::time::Duration;

use super::fragment::RecordSelection;
use super::{ApplicationAbilityRef, ApplicationBindingContext, ApplicationSchema};

/// The capacity refusal policy when publishing a key without an entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservedCapacityPolicy {
    /// Keep every existing entry and refuse the new key.
    RejectNew,
}

/// The retention policy for publications on one key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservedCoalesce {
    /// Keep one sample per key. Equal payloads renew freshness.
    LatestPerKey,
}

/// One observed channel and the schema ability required for each publication.
///
/// Select a key field on the scope entity. Authorization is evaluated on the
/// entity identified by the published key under the current branch policy.
pub trait WorthObservedChannel<Schema: ApplicationSchema>: 'static {
    type Key: Clone + Ord + Send + Sync + 'static;
    type Value: Copy + Eq + Send + Sync + 'static;
    type KeyField: RecordSelection<Value = Self::Key>;
    type Context: ApplicationBindingContext<Schema>;
    type PublishAbility: 'static;

    const WIRE_ID: &'static str;
    const MAX_ENTRIES: NonZeroUsize;
    const STALE_AFTER: Duration;
    const CAPACITY_POLICY: ObservedCapacityPolicy;
    const COALESCE: ObservedCoalesce;

    fn context() -> Self::Context;
    fn key_field() -> Self::KeyField;
    fn publish_ability() -> ApplicationAbilityRef<
        Schema,
        Self::PublishAbility,
        <Self::KeyField as RecordSelection>::Entity,
    >;
}

/// The sample authored for one key in a channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObservedPublication<Key, Value> {
    pub key: Key,
    pub value: Value,
}

/// A live observation relative to the Home's monotonic clock origin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservedValue<T> {
    Fresh { value: T, observed_at: Duration },
    Stale { last_value: T, expired_at: Duration },
    Absent,
}

/// Declaration errors refused before a live channel can be installed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservedDeclarationDenial {
    InvalidWireId,
    InvalidStaleAfter,
}

/// The admitted wire identity and retention configuration of a channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObservedChannelSpec {
    wire_id: &'static str,
    max_entries: NonZeroUsize,
    stale_after_millis: NonZeroU64,
    capacity: ObservedCapacityPolicy,
    coalesce: ObservedCoalesce,
}

impl ObservedChannelSpec {
    pub fn of<Schema: ApplicationSchema, Channel: WorthObservedChannel<Schema>>(
    ) -> Result<Self, ObservedDeclarationDenial> {
        if !worth_foundational_identities::facade::is_valid_simple_identifier(Channel::WIRE_ID) {
            return Err(ObservedDeclarationDenial::InvalidWireId);
        }
        let stale_after_millis = u64::try_from(Channel::STALE_AFTER.as_millis())
            .ok()
            .and_then(NonZeroU64::new)
            .filter(|millis| Duration::from_millis(millis.get()) == Channel::STALE_AFTER)
            .ok_or(ObservedDeclarationDenial::InvalidStaleAfter)?;
        Ok(Self {
            wire_id: Channel::WIRE_ID,
            max_entries: Channel::MAX_ENTRIES,
            stale_after_millis,
            capacity: Channel::CAPACITY_POLICY,
            coalesce: Channel::COALESCE,
        })
    }

    pub const fn wire_id(self) -> &'static str {
        self.wire_id
    }

    pub const fn max_entries(self) -> NonZeroUsize {
        self.max_entries
    }

    pub const fn stale_after_millis(self) -> NonZeroU64 {
        self.stale_after_millis
    }

    pub const fn capacity_policy(self) -> ObservedCapacityPolicy {
        self.capacity
    }

    pub const fn coalesce(self) -> ObservedCoalesce {
        self.coalesce
    }
}
