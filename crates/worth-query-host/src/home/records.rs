//! Program records and home entities use keyed global rows, read through
//! one view's own root ([`worth_relational::ReadView::keyed_record`]) or
//! scanned in key order through `KeyedRecords`.

use worth_home::{RecordKey, RecordPage};
use worth_query_decl::WorthRecord;
use worth_relational::Tx;
use worth_value::{Timestamp, Value};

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

/// Keyed record `key` of `home` as `tx` leaves it at `now`; the read joins its
/// read set and treats expired rows as absent.
pub(crate) fn read_keyed(
    tx: &mut Tx,
    home: &HomeLayout,
    key: &[Value],
    now: Timestamp,
) -> Result<Option<Vec<Value>>, Error> {
    let key = home.key_bytes(key)?;
    Ok(tx.keyed_record(&program_space(home), &key, Some(now))?)
}

/// Writes permanent keyed record `key` of `home` in `tx`, or deletes it on `None`.
pub(crate) fn write_keyed(
    tx: &mut Tx,
    home: &HomeLayout,
    key: &[Value],
    fields: Option<Vec<Value>>,
) -> Result<(), Error> {
    let key = home.key_bytes(key)?;
    Ok(tx.write_program_record(&program_space(home), &key, fields)?)
}

/// Writes expiring keyed record `key` of `home` in `tx` expiring at `expires_at`.
pub(crate) fn write_expiring_keyed(
    tx: &mut Tx,
    home: &HomeLayout,
    key: &[Value],
    fields: Vec<Value>,
    expires_at: Timestamp,
) -> Result<(), Error> {
    let key = home.key_bytes(key)?;
    Ok(tx.write_expiring_program_record(&program_space(home), &key, fields, expires_at)?)
}

/// Scans up to `limit` live keyed records of `R` matching `prefix` after
/// `after` through `tx`, joining the transaction's read set.
pub(crate) fn scan_keyed<R: WorthRecord>(
    tx: &mut Tx,
    home: &HomeLayout,
    prefix: &[u8],
    after: Option<&RecordKey>,
    limit: usize,
    now: Timestamp,
) -> Result<RecordPage<R>, Error> {
    let (rows, next_row) = tx.scan_program_records(
        &program_space(home),
        prefix,
        after.map(RecordKey::row_key),
        limit,
        Some(now),
    )?;
    let mut items = Vec::with_capacity(rows.len());
    for (row_key, user_key, fields) in rows {
        let decoded = R::from_slots(&home.decode(&fields))?;
        items.push((RecordKey::from_row(row_key, user_key.as_bytes()), decoded));
    }
    let next = next_row.and_then(|_| items.last().map(|(k, _)| k.clone()));
    Ok(RecordPage { items, next })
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
        let ordinal = u16::try_from(ordinal).map_err(|_| corrupt("effect ordinal"))?;
        Ok(self
            .tx
            .keyed_record_effect_id(&program_space(&home), &home.key_bytes(key)?, ordinal)?)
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
