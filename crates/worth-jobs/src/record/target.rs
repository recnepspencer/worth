use super::{EntityId, Error, GrantTarget, ScopeKey};
use worth_query_host::BranchId;
pub(super) fn entity(bytes: &[u8]) -> Result<EntityId, Error> {
    let bytes: [u8; EntityId::WIRE_BYTES] = bytes.try_into().map_err(|_| Error::UnknownJob)?;
    Ok(EntityId::from_le_bytes(bytes))
}

pub(crate) fn encode_target(target: GrantTarget) -> Vec<u8> {
    let (tag, body) = match target {
        GrantTarget::Entity(entity) => (0, entity.to_le_bytes()),
        GrantTarget::Scope(scope) => (1, word(scope.get())),
        GrantTarget::Branch(branch) => (2, word(branch.get())),
    };
    [&[tag][..], &body].concat()
}

fn word(value: u64) -> [u8; 16] {
    let mut bytes = [0; 16];
    for (slot, byte) in bytes.iter_mut().zip(value.to_le_bytes()) {
        *slot = byte;
    }
    bytes
}

pub(crate) fn decode_target(bytes: &[u8]) -> Result<GrantTarget, Error> {
    let Some((&tag, body)) = bytes.split_first() else {
        return Err(Error::UnknownJob);
    };
    let low = || -> Result<u64, Error> {
        let low: [u8; 8] = body
            .get(..8)
            .and_then(|b| b.try_into().ok())
            .ok_or(Error::UnknownJob)?;
        Ok(u64::from_le_bytes(low))
    };
    Ok(match tag {
        0 => GrantTarget::Entity(entity(body)?),
        1 => GrantTarget::Scope(ScopeKey::__from_raw_storage(low()?)),
        2 => GrantTarget::Branch(BranchId::new(low()?)),
        _ => return Err(Error::UnknownJob),
    })
}
