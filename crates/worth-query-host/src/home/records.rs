//! Program records and home entities use keyed global rows, read through
//! one view's own root ([`worth_relational::ReadView::keyed_record`]) or
//! scanned in key order through `KeyedRecords`.

use worth_home::{keyed_record_write, PublicationWrite, RecordKey, RecordPage};
use worth_query_decl::{Permanent, RowScope, WorthRecord};
use worth_relational::{keyed_record_key, RowKey, Tx};
use worth_value::{Timestamp, Value};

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

/// Where keyed record `key` of `name` is stored.
pub(crate) fn record_of(core: &Core, name: &'static str, key: &[Value]) -> Result<RowKey, Error> {
    let home = durable(core, name)?;
    let key = home.key_bytes(key)?;
    Ok(keyed_record_key(&program_space(home), &key))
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
    scan_keyed_filtered(tx, home, prefix, after, limit, now, |_, _| Ok(true))
}

/// Scans up to `limit` live keyed records of `R` matching `prefix` after
/// `after` at expiry cutoff `now`, invoking `allow` on each row's decoded key
/// values before releasing it or advancing the returned page cursor.
pub(crate) fn scan_keyed_filtered<R: WorthRecord>(
    tx: &mut Tx,
    home: &HomeLayout,
    prefix: &[u8],
    after: Option<&RecordKey>,
    limit: usize,
    now: Timestamp,
    mut allow: impl FnMut(&mut Tx, &[Value]) -> Result<bool, Error>,
) -> Result<RecordPage<R>, Error> {
    if limit == 0 {
        return Ok(RecordPage {
            items: Vec::new(),
            next: None,
        });
    }
    let space = program_space(home);
    let mut cursor = after.map(RecordKey::row_key);
    let mut items = Vec::with_capacity(limit.min(256));
    let mut has_more = false;
    let batch = limit.saturating_add(1).min(256);
    loop {
        let (rows, next_row) = tx.scan_program_records(&space, prefix, cursor, batch, Some(now))?;
        for (row_key, user_key, fields) in rows {
            let slots = home.decode(&fields);
            let key_vals = home.key_of(&slots)?;
            if !allow(tx, &key_vals)? {
                continue;
            }
            if items.len() == limit {
                has_more = true;
                break;
            }
            let decoded = R::from_slots(&slots)?;
            items.push((RecordKey::from_row(row_key, user_key.as_bytes()), decoded));
        }
        if has_more || next_row.is_none() {
            break;
        }
        cursor = next_row;
    }
    let next = has_more
        .then(|| items.last().map(|(k, _)| k.clone()))
        .flatten();
    Ok(RecordPage { items, next })
}

/// Builds an atomic [`PublicationWrite`] for permanent keyed record `R` under `key`.
pub(crate) fn governance_record_write<R: WorthRecord<Expiry = Permanent>>(
    home: HomeLayout,
    key: &[Value],
    update: impl Fn(Option<R>, worth_id::CommitId) -> Result<Option<R>, Error> + Send + Sync + 'static,
) -> Result<PublicationWrite, Error> {
    let space = program_space(&home);
    let key_bytes = home.key_bytes(key)?;
    let expected_key = key_bytes.clone();
    Ok(keyed_record_write(
        space,
        key_bytes,
        move |before, commit| {
            let current = before
                .map(|row| R::from_slots(&home.decode(&row)))
                .transpose()
                .map_err(|_| worth_relational::Error::Corrupt("governance record"))?;
            let next = update(current, commit)
                .map_err(|_| worth_relational::Error::Schema("governance record update failed"))?;
            match next {
                Some(record) => {
                    let slots = record
                        .into_slots()
                        .map_err(|_| worth_relational::Error::Corrupt("governance record slots"))?;
                    let actual_key = home
                        .key_of(&slots)
                        .and_then(|vals| home.key_bytes(&vals))
                        .map_err(|_| worth_relational::Error::Corrupt("governance record key"))?;
                    if actual_key != expected_key {
                        return Err(worth_relational::Error::Schema(
                            "governance record key mismatch",
                        ));
                    }
                    let fields = home.encode(slots).map_err(|_| {
                        worth_relational::Error::Corrupt("governance record encode")
                    })?;
                    Ok(Some(fields))
                }
                None => Ok(None),
            }
        },
    ))
}

impl<P, const WRITE: bool> super::GovernanceTx<'_, P, WRITE> {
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
