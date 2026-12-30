//! Both taking a claim and reading it compare the full address after
//! selecting a scoped digest bucket. A malformed candidate fails closed.
use super::Error;
use worth_id::{EntityId, TableId};
use worth_value::InlineBytes;

pub(super) fn retain(
    holders: &mut Vec<EntityId>,
    table: TableId,
    owner: EntityId,
    key: &InlineBytes,
    mut address: impl FnMut(EntityId) -> Result<(EntityId, InlineBytes), Error>,
) -> Result<(), Error> {
    let mut count = 0;
    for pos in 0..holders.len() {
        let holder = holders
            .get(pos)
            .copied()
            .ok_or(Error::Corrupt("missing claim candidate"))?;
        if holder.table() != table {
            return Err(Error::Corrupt("wrong emitted claim table"));
        }
        let (actual, framed) = address(holder)?;
        if actual == owner && &framed == key {
            holders.swap(count, pos);
            count += 1;
        }
    }
    holders.truncate(count);
    Ok(())
}
