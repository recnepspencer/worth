//! Bound the detached records and temporary lookup tables before projecting them.
use std::mem::size_of;

use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_foundational::facade::{AspectKey, AspectValue, FieldKey, InternedString};

use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyFieldsPort as _;
use worth_relational_contracts::internal_port::publication::patch::data::published_authoritative_patch::PublishedAuthoritativePatchOwnerPort as _;

use super::{
    CanonicalCommitEnvelope, EntityId, Operation, RecordRef, RelationalAuthoredAspect,
    RelationalAuthoredChangeRefusal as Refusal, RelationalAuthoredRecord,
    RelationalExecutionDenialCause as Cause, Texts, Value,
};

type Quote = Result<usize, Refusal>;

pub(super) fn lookup_backing(
    execution: &ExecutionRequest<'_, '_>,
    envelope: &CanonicalCommitEnvelope,
) -> Result<Option<ExecutionMemoryReservation>, Refusal> {
    let touches = envelope
        .descriptive_touches()
        .exact_touches()
        .ok_or(Refusal::NotAuthored)?
        .len();
    let texts = envelope.owner_symbol_texts().entries.len();
    let derived = envelope.output_origins().try_fold(0, |count, origin| {
        add(add(count, origin.members.len())?, origin.relations.len())
    })?;
    // Ordered maps hold kind, membership and text lookups. Charge keys,
    // values, doubling row storage and tree slots even for one-entry maps.
    let touch = size_of::<(RecordRef, Vec<(EntityId, EntityId)>)>()
        + size_of::<(RecordRef, u32)>()
        + size_of::<(EntityId, EntityId)>();
    let text = size_of::<(u32, &str)>();
    let rows = add(mul(touches, touch)?, mul(texts, text)?)?;
    let rows = add(rows, mul(derived, size_of::<RecordRef>())?)?;
    reserve(execution, mul(rows, 4)?)
}

pub(super) fn projection_backing(
    execution: &ExecutionRequest<'_, '_>,
    envelope: &CanonicalCommitEnvelope,
    texts: &Texts<'_>,
) -> Result<Option<ExecutionMemoryReservation>, Refusal> {
    let patches = &envelope.patch.authoritative_record_patches;
    let base = mul(patches.len(), size_of::<RelationalAuthoredRecord>())?;
    let backing = patches.iter().try_fold(base, |total, patch| {
        crate::execution::request_custody::check_request(execution).map_err(Refusal::Request)?;
        let operations = patch.authoritative_patch.full_grammar_operations();
        let slots = mul(
            operations.len(),
            size_of::<(AspectKey, RelationalAuthoredAspect)>(),
        )?;
        operations
            .iter()
            .try_fold(add(total, slots)?, |sum, operation| {
                let aspect = operation.aspect_key().owned_allocation_capacity_bytes();
                add(add(sum, aspect)?, operation_backing(texts, operation)?)
            })
    })?;
    let endpoints = envelope
        .descriptive_touches()
        .exact_touches()
        .ok_or(Refusal::NotAuthored)?
        .len();
    let backing = add(backing, mul(endpoints, size_of::<(EntityId, EntityId)>())?)?;
    // Projection grows collections geometrically and clones the resolved
    // values out of the readmitted body. Its reservation follows the result.
    reserve(execution, mul(backing, 2)?)
}

fn operation_backing(texts: &Texts<'_>, operation: &Operation) -> Quote {
    match operation {
        Operation::WholeAspectSet {
            value: Value::Struct(value),
            ..
        } => value.fields().try_fold(0, |bytes, (key, value)| {
            add(bytes, set_backing(texts, key, value)?)
        }),
        Operation::FieldLevelPatch {
            field_sets,
            field_clears,
            ..
        } => {
            let clears = field_clears.iter().try_fold(0, |bytes, key| {
                add(
                    bytes,
                    add(size_of::<FieldKey>(), key.owned_allocation_capacity_bytes())?,
                )
            })?;
            field_sets.iter().try_fold(clears, |bytes, set| {
                add(bytes, set_backing(texts, &set.field, &set.value)?)
            })
        }
        _ => Ok(0),
    }
}

fn set_backing(texts: &Texts<'_>, key: &FieldKey, value: &AspectValue) -> Quote {
    let heap = match value {
        AspectValue::String(InternedString::Symbol(symbol)) => {
            texts.0.get(&symbol.0).ok_or(Refusal::SymbolMissing)?.len()
        }
        _ => value
            .clone_allocation_bytes()
            .ok_or(Refusal::Request(Cause::MemoryOverflow))?,
    };
    add(
        add(
            size_of::<(FieldKey, AspectValue)>(),
            key.owned_allocation_capacity_bytes(),
        )?,
        heap,
    )
}

fn reserve(
    execution: &ExecutionRequest<'_, '_>,
    bytes: usize,
) -> Result<Option<ExecutionMemoryReservation>, Refusal> {
    execution
        .reserve_retained_memory(bytes as u64)
        .map_err(|cause| Refusal::Request(cause.into()))
}

fn add(one: usize, other: usize) -> Quote {
    one.checked_add(other)
        .ok_or(Refusal::Request(Cause::MemoryOverflow))
}

fn mul(one: usize, other: usize) -> Quote {
    one.checked_mul(other)
        .ok_or(Refusal::Request(Cause::MemoryOverflow))
}
