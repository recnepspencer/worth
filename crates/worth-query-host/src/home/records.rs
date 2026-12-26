//! Program records and home entities use keyed global rows, read through
//! one view's own root ([`worth_relational::ReadView::keyed_record`]).

use worth_id::EntityId;
use worth_query_decl::RowScope;
use worth_relational::Tx;
use worth_value::Value;

use super::Core;
use crate::schema::HomeLayout;
use crate::Error;

/// A record that does not decode.
pub(crate) fn corrupt(what: &'static str) -> Error {
    worth_relational::Error::Corrupt(what).into()
}

/// The space program keyed records of `home` live in.
pub(crate) fn program_space(home: &HomeLayout) -> String {
    format!("worth.record.{}", home.name)
}

/// The layout of record `name`, refused when its rows are volatile.
pub(super) fn durable<'c>(core: &'c Core, name: &'static str) -> Result<&'c HomeLayout, Error> {
    let home = core.lowered.home(name)?;
    if home.scope != RowScope::Home {
        return Err(Error::unsupported(name, "a volatile row is never governed"));
    }
    Ok(home)
}

/// The home row keyed record `key` of `name` is stored under.
pub(crate) fn record_of(core: &Core, name: &'static str, key: &[Value]) -> Result<EntityId, Error> {
    let home = durable(core, name)?;
    let key = home.key_bytes(key)?;
    Ok(worth_relational::record_id(&program_space(home), &key))
}

/// Keyed record `key` of `home` as `tx` leaves it; the read joins its
/// read set.
pub(crate) fn read_keyed(
    tx: &mut Tx,
    home: &HomeLayout,
    key: &[Value],
) -> Result<Option<Vec<Value>>, Error> {
    let key = home.key_bytes(key)?;
    let id = worth_relational::record_id(&program_space(home), &key);
    Ok(worth_relational::keyed_fields(tx.record(id)?, &key)?)
}

/// Writes keyed record `key` of `home` in `tx`, or deletes it on `None`.
pub(crate) fn write_keyed(
    tx: &mut Tx,
    home: &HomeLayout,
    key: &[Value],
    fields: Option<Vec<Value>>,
) -> Result<(), Error> {
    let key = home.key_bytes(key)?;
    Ok(tx.write_program_record(&program_space(home), &key, fields)?)
}

impl<P> super::GovernanceTx<'_, P, false> {
    /// The id at `ordinal` in the effects of the commit that last wrote
    /// this record. Use only with a position saved by that same write.
    pub fn record_effect_id<R: worth_query_decl::WorthRecord>(
        &self,
        key: &[Value],
        ordinal: u64,
    ) -> Result<u64, Error>
    where
        P: worth_query_decl::Declares<worth_query_decl::Record, R>,
    {
        let home = self.durable(R::ROW_NAME)?;
        let record = worth_relational::record_id(&program_space(&home), &home.key_bytes(key)?);
        let ordinal = u16::try_from(ordinal).map_err(|_| corrupt("effect ordinal"))?;
        Ok(self.tx.record_effect_id(record, ordinal)?)
    }

    /// A dispatch on a still-present origin, in this governance snapshot.
    pub fn origin_effect(
        &mut self,
        effect: u64,
        origin: worth_id::BranchId,
    ) -> Result<crate::EffectStanding, Error> {
        Ok(self.tx.origin_effect(effect, origin)?)
    }
}

impl<P> super::GovernanceTx<'_, P> {
    /// Release a finished upload when retiring its owning record.
    /// Already spent or collected tickets have no custody to release.
    pub fn release_finished_upload(
        &mut self,
        owner: crate::PrincipalId,
        id: crate::StagedBlobId,
    ) -> Result<(), Error> {
        Ok(self.tx.release_finished_upload(owner, id)?)
    }
}
