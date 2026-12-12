//! Effect intents embedded in root deltas and commit records.
use super::bad;
use crate::effects::{EffectIntent, EffectPayload};
use worth_id::u32_to_usize;
use worth_value::{ColumnReader, ColumnWriter, Error, Value};

pub(super) fn put_effects(out: &mut ColumnWriter, effects: &[EffectIntent]) -> Result<(), Error> {
    let count = u32::try_from(effects.len()).map_err(|_| bad("effect count"))?;
    out.write(&count)?;
    for effect in effects {
        out.write(&effect.destination)?;
        out.write(&effect.operation)?;
        out.write(&match &effect.payload {
            EffectPayload::Inline(bytes) => Value::Bytes(bytes.clone()),
            EffectPayload::Blob(blob) => Value::blob(*blob),
        })?;
    }
    Ok(())
}

pub(super) fn get_effects(input: &mut ColumnReader<'_>) -> Result<Vec<EffectIntent>, Error> {
    let count: u32 = input.read()?;
    let mut effects = Vec::with_capacity(u32_to_usize(count).min(64));
    for _ in 0..count {
        let destination = input.read()?;
        let operation = input.read()?;
        let payload = match input.read::<Value>()? {
            Value::Bytes(bytes) => EffectPayload::Inline(bytes),
            Value::Blob(blob) => EffectPayload::Blob(*blob),
            Value::Bool(_)
            | Value::Int(_)
            | Value::UInt(_)
            | Value::Float(_)
            | Value::Decimal(_)
            | Value::BigInt(_)
            | Value::Text(_)
            | Value::Date(_)
            | Value::Timestamp(_)
            | Value::Entity(_)
            | Value::Name(_)
            | Value::Secret(_)
            | Value::Stamp(_) => return Err(bad("effect payload")),
        };
        effects.push(EffectIntent {
            destination,
            operation,
            payload,
        });
    }
    Ok(effects)
}
