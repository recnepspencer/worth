//! Checkpoint body of one owned-child point and its present or absent child.
use super::encoding::{json, json_length, FactBytes};
use crate::domain_computation::primary_graph::application_attempt::fact::owned_child::{
    OwnedChildObservation, OwnedChildPoint,
};
use worth_foundational::facade::AspectValue;
use worth_relational::facade::indexes::DerivedIndexId;

use super::{
    next_locator, put_entity, put_locator, put_u32, put_u64, CheckpointCursor, Fact, KindId,
};

const MAXIMUM_KEY_BYTES: usize = 65_536;

pub fn encode(bytes: &mut impl FactBytes, observation: &OwnedChildObservation) -> Option<()> {
    let point = observation.point();
    let length = json_length(&point.key, MAXIMUM_KEY_BYTES)?;
    put_u64(bytes, point.index.0);
    put_u64(bytes, point.key_index.0);
    put_u32(bytes, point.relation_kind.as_u32());
    put_u32(bytes, point.child_kind.as_u32());
    put_locator(bytes, &point.locator)?;
    put_entity(bytes, point.owner);
    put_u32(bytes, u32::try_from(length).ok()?);
    json(bytes, &point.key, MAXIMUM_KEY_BYTES)?;
    match observation.child() {
        Some(child) => {
            bytes.push(1);
            put_entity(bytes, child);
        }
        None => bytes.push(0),
    }
    Some(())
}

pub fn decode(cursor: &mut CheckpointCursor<'_>) -> Result<Fact, String> {
    let index = DerivedIndexId(cursor.next_u64()?);
    let key_index = DerivedIndexId(cursor.next_u64()?);
    let relation_kind = KindId(cursor.next_u32()?);
    let child_kind = KindId(cursor.next_u32()?);
    let locator = next_locator(cursor)?;
    let owner = cursor.next_entity()?;
    let length = usize::try_from(cursor.next_u32()?)
        .map_err(|_| "checkpoint owned key length exceeds host".to_owned())?;
    if length == 0 || length > MAXIMUM_KEY_BYTES {
        return Err("checkpoint owned key length is invalid".to_owned());
    }
    let key: AspectValue = serde_json::from_slice(cursor.next_bytes(length)?)
        .map_err(|_| "checkpoint owned key is invalid".to_owned())?;
    let child = match cursor.next_byte()? {
        0 => None,
        1 => Some(cursor.next_entity()?),
        _ => return Err("checkpoint owned child tag is invalid".to_owned()),
    };
    Ok(OwnedChildObservation::fact(
        OwnedChildPoint {
            index,
            key_index,
            relation_kind,
            child_kind,
            locator,
            owner,
            key,
        },
        child,
    ))
}
