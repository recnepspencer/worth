use std::marker::PhantomData;

use serde::Serialize;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::{
    application_operation::{application_value_identity, ApplicationValueIdentityDomain},
    application_schema::{
        ApplicationIdentityScalarValueBinding, ApplicationScalarValueBinding,
        ApplicationValueEncodeDenial, U64ApplicationValueBinding,
    },
};

use super::WorthQueryClockCoordinate;

type TemporalIntentMarker<Clock, Input> = fn(Input) -> Clock;

pub const MAX_TEMPORAL_INTENT_RECONSTRUCTION_ROWS: usize = 100_000;
pub const MAX_TEMPORAL_INTENT_QUERY_WORK: usize = 10_000_000;
pub const MAX_TEMPORAL_DUE_WAKES_PER_OBSERVATION: usize = 10_000;

/// Explicit work limits for reconstruction and ordinary due-wake fan-out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryTemporalIntentBounds {
    maximum_reconstruction_rows: usize,
    maximum_query_work: usize,
    maximum_due_wakes_per_observation: usize,
}

impl WorthQueryTemporalIntentBounds {
    pub fn new(
        maximum_reconstruction_rows: usize,
        maximum_query_work: usize,
        maximum_due_wakes_per_observation: usize,
    ) -> Result<Self, &'static str> {
        let bounds = Self {
            maximum_reconstruction_rows,
            maximum_query_work,
            maximum_due_wakes_per_observation,
        };
        bounds.validate()?;
        Ok(bounds)
    }

    pub fn maximum_reconstruction_rows(self) -> usize {
        self.maximum_reconstruction_rows
    }

    pub fn maximum_query_work(self) -> usize {
        self.maximum_query_work
    }

    pub fn maximum_due_wakes_per_observation(self) -> usize {
        self.maximum_due_wakes_per_observation
    }

    fn validate(self) -> Result<(), &'static str> {
        if self.maximum_reconstruction_rows == 0
            || self.maximum_reconstruction_rows > MAX_TEMPORAL_INTENT_RECONSTRUCTION_ROWS
            || self.maximum_query_work == 0
            || self.maximum_query_work > MAX_TEMPORAL_INTENT_QUERY_WORK
            || self.maximum_due_wakes_per_observation == 0
            || self.maximum_due_wakes_per_observation > MAX_TEMPORAL_DUE_WAKES_PER_OBSERVATION
        {
            Err("invalid-temporal-intent-bounds")
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct WorthQueryTemporalIntentIdentity(String);

impl WorthQueryTemporalIntentIdentity {
    pub fn declare(identity: impl Into<String>) -> Result<Self, &'static str> {
        validated_intent_identity(identity).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct WorthQueryTemporalIntentIdempotencyRelation(String);

impl WorthQueryTemporalIntentIdempotencyRelation {
    /// Derives the relation from everything that makes one wake's intent the
    /// same intent: pass every part, such as the intent identity, its revision,
    /// and its input, as one serializable value.
    ///
    /// The canonical encoding is prefix-free, so text that only moves a
    /// delimiter between parts is a different relation, and a part left out of
    /// `parts` is the only way a change goes unnoticed. A value that cannot
    /// serialize is refused.
    pub fn declare<Parts: Serialize + ?Sized>(
        parts: &Parts,
    ) -> Result<Self, ApplicationValueEncodeDenial> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let digest = application_value_identity(
            ApplicationValueIdentityDomain::TemporalIntentRelation,
            "",
            parts,
        )?
        .identity();
        let mut text = String::with_capacity(digest.len() * 2);
        for byte in digest {
            text.push(char::from(HEX[usize::from(byte >> 4)]));
            text.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
        Ok(Self(text))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct WorthQueryTemporalOperationInputIdentity(String);

impl WorthQueryTemporalOperationInputIdentity {
    pub fn declare(identity: impl Into<String>) -> Result<Self, &'static str> {
        validated_intent_identity(identity).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryTemporalIntentLifecycle {
    Active,
    Cancelled,
    Completed,
}

/// Typed durable-intent meaning reconstructed from one installed query row.
pub struct WorthQueryTemporalIntentCandidate<Clock, Input> {
    identity: WorthQueryTemporalIntentIdentity,
    record_identity: AspectValue,
    revision: u64,
    due: WorthQueryClockCoordinate<Clock>,
    condition: Option<super::TemporalConditionSpec>,
    input: Input,
    input_identity: WorthQueryTemporalOperationInputIdentity,
    idempotency: WorthQueryTemporalIntentIdempotencyRelation,
    lifecycle: WorthQueryTemporalIntentLifecycle,
    marker: PhantomData<TemporalIntentMarker<Clock, Input>>,
}

impl<Clock, Input> WorthQueryTemporalIntentCandidate<Clock, Input> {
    pub fn active<RecordIdentityBinding: ApplicationIdentityScalarValueBinding>(
        identity: WorthQueryTemporalIntentIdentity,
        record_identity: RecordIdentityBinding::Value,
        revision: u64,
        due: WorthQueryClockCoordinate<Clock>,
        input: Input,
        input_identity: WorthQueryTemporalOperationInputIdentity,
        idempotency: WorthQueryTemporalIntentIdempotencyRelation,
    ) -> Result<Self, ApplicationValueEncodeDenial> {
        Ok(Self {
            identity,
            record_identity: RecordIdentityBinding::encode(&record_identity)?,
            revision,
            due,
            condition: None,
            input,
            input_identity,
            idempotency,
            lifecycle: WorthQueryTemporalIntentLifecycle::Active,
            marker: PhantomData,
        })
    }

    pub fn cancelled<RecordIdentityBinding: ApplicationIdentityScalarValueBinding>(
        identity: WorthQueryTemporalIntentIdentity,
        record_identity: RecordIdentityBinding::Value,
        revision: u64,
        due: WorthQueryClockCoordinate<Clock>,
        input: Input,
        input_identity: WorthQueryTemporalOperationInputIdentity,
        idempotency: WorthQueryTemporalIntentIdempotencyRelation,
    ) -> Result<Self, ApplicationValueEncodeDenial> {
        Ok(Self {
            identity,
            record_identity: RecordIdentityBinding::encode(&record_identity)?,
            revision,
            due,
            condition: None,
            input,
            input_identity,
            idempotency,
            lifecycle: WorthQueryTemporalIntentLifecycle::Cancelled,
            marker: PhantomData,
        })
    }

    pub fn completed<RecordIdentityBinding: ApplicationIdentityScalarValueBinding>(
        identity: WorthQueryTemporalIntentIdentity,
        record_identity: RecordIdentityBinding::Value,
        revision: u64,
        due: WorthQueryClockCoordinate<Clock>,
        input: Input,
        input_identity: WorthQueryTemporalOperationInputIdentity,
        idempotency: WorthQueryTemporalIntentIdempotencyRelation,
    ) -> Result<Self, ApplicationValueEncodeDenial> {
        Ok(Self {
            identity,
            record_identity: RecordIdentityBinding::encode(&record_identity)?,
            revision,
            due,
            condition: None,
            input,
            input_identity,
            idempotency,
            lifecycle: WorthQueryTemporalIntentLifecycle::Completed,
            marker: PhantomData,
        })
    }

    pub fn identity(&self) -> &WorthQueryTemporalIntentIdentity {
        &self.identity
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn record_identity(&self) -> &AspectValue {
        &self.record_identity
    }

    pub fn due(&self) -> WorthQueryClockCoordinate<Clock> {
        WorthQueryClockCoordinate::from_nanoseconds(self.due.nanoseconds())
    }

    /// Carries cadence or delay meaning supplied by this authoritative row.
    /// The due field is the resolved coordinate of its current occurrence.
    pub fn with_temporal_condition(mut self, condition: super::TemporalConditionSpec) -> Self {
        self.condition = Some(condition);
        self
    }

    pub fn temporal_condition(&self) -> Option<super::TemporalConditionSpec> {
        self.condition
    }

    pub fn input(&self) -> &Input {
        &self.input
    }

    pub fn input_identity(&self) -> &WorthQueryTemporalOperationInputIdentity {
        &self.input_identity
    }

    pub fn idempotency(&self) -> &WorthQueryTemporalIntentIdempotencyRelation {
        &self.idempotency
    }

    pub fn lifecycle(&self) -> WorthQueryTemporalIntentLifecycle {
        self.lifecycle
    }

    pub fn into_input(self) -> Input {
        self.input
    }

    /// Builds the active successor candidate after a recurring occurrence
    /// atomically commits its next revision and due coordinate.
    pub fn rescheduled_successor(
        &self,
        next_revision: u64,
        next_due: WorthQueryClockCoordinate<Clock>,
        next_input: Input,
        next_input_identity: WorthQueryTemporalOperationInputIdentity,
        next_idempotency: WorthQueryTemporalIntentIdempotencyRelation,
    ) -> Self {
        Self {
            identity: self.identity.clone(),
            record_identity: self.record_identity.clone(),
            revision: next_revision,
            due: next_due,
            condition: self.condition,
            input: next_input,
            input_identity: next_input_identity,
            idempotency: next_idempotency,
            lifecycle: WorthQueryTemporalIntentLifecycle::Active,
            marker: PhantomData,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryTemporalIntentProjectionFailureKind {
    MissingRequiredValue,
    InvalidIdentity,
    InvalidDueBasis,
    InvalidOperationInput,
    UnsupportedLifecycle,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryTemporalIntentProjectionFailure {
    kind: WorthQueryTemporalIntentProjectionFailureKind,
    detail: String,
}

impl WorthQueryTemporalIntentProjectionFailure {
    pub fn new(
        kind: WorthQueryTemporalIntentProjectionFailureKind,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }

    pub fn kind(&self) -> WorthQueryTemporalIntentProjectionFailureKind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

/// Host mapper from the exact installed Relational query result into durable
/// temporal-intent meaning. It does not decide eligibility or schedule work.
pub trait WorthQueryTemporalIntentProjector<Node, Clock, QueryResult, Input>:
    Send + Sync + 'static
{
    const SEMANTIC_IDENTITY: &'static str;

    fn project(
        &self,
        row: &QueryResult,
    ) -> Result<
        WorthQueryTemporalIntentCandidate<Clock, Input>,
        WorthQueryTemporalIntentProjectionFailure,
    >;
}

/// Application scalar conversion for the authoritative intent revision field.
/// This is value meaning only and grants no mutation authority.
pub trait WorthQueryTemporalIntentRevisionValue: ApplicationScalarValueBinding {
    fn from_revision(revision: u64) -> Option<Self::Value>;
}

impl WorthQueryTemporalIntentRevisionValue for U64ApplicationValueBinding {
    fn from_revision(revision: u64) -> Option<Self::Value> {
        Some(revision)
    }
}

/// Application scalar conversion for the authoritative intent due-coordinate
/// field when a recurring temporal intent reschedules its next occurrence.
/// This is value meaning only and grants no mutation authority.
pub trait WorthQueryTemporalIntentDueValue: ApplicationScalarValueBinding {
    fn from_due_nanoseconds(nanoseconds: u64) -> Option<Self::Value>;
}

impl WorthQueryTemporalIntentDueValue for U64ApplicationValueBinding {
    fn from_due_nanoseconds(nanoseconds: u64) -> Option<Self::Value> {
        Some(nanoseconds)
    }
}

impl WorthQueryTemporalIntentDueValue
    for worth_query_declaration::facade::application_schema::I64ApplicationValueBinding
{
    fn from_due_nanoseconds(nanoseconds: u64) -> Option<Self::Value> {
        i64::try_from(nanoseconds).ok()
    }
}

fn validated_intent_identity(identity: impl Into<String>) -> Result<String, &'static str> {
    let identity = identity.into();
    if identity.is_empty()
        || identity.len() > 256
        || identity.trim() != identity
        || identity.chars().any(char::is_whitespace)
    {
        Err("invalid-temporal-intent-identity")
    } else {
        Ok(identity)
    }
}
