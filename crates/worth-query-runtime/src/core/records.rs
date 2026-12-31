//! Program records and home entities use keyed global rows, read through
//! one view's own root ([`worth_relational::ReadView::keyed_record`]) or
//! scanned in key order through `KeyedRecords`.

use worth_home::{keyed_record_write, PublicationWrite, RecordKey, RecordPage};
use worth_query_decl::lowering::{
    GovernanceWritten, Permanent, RecordWriter, RowScope, WorthRecord,
};
use worth_relational::{keyed_record_key, RowKey, Tx};
use worth_value::{Timestamp, Value};

use super::Core;
use crate::Error;
use worth_query_settle::HomeLayout;

/// A record that does not decode.
pub fn corrupt(what: &'static str) -> Error {
    worth_relational::Error::Corrupt(what).into()
}

/// The space program keyed records of `home` live in.
pub fn program_space(home: &HomeLayout) -> String {
    format!("worth.record.{}", home.name())
}

/// The layout of record `name`, refused when its rows are volatile.
pub fn durable_layout<'c>(core: &'c Core, name: &'static str) -> Result<&'c HomeLayout, Error> {
    let home = core.lowered.home(name)?;
    if home.scope() != RowScope::Home {
        return Err(Error::unsupported(name, "a volatile row is never governed"));
    }
    Ok(home)
}

/// Where keyed record `key` of `name` is stored.
pub fn record_of(core: &Core, name: &'static str, key: &[Value]) -> Result<RowKey, Error> {
    let home = durable_layout(core, name)?;
    let key = home.key_bytes(key)?;
    Ok(keyed_record_key(&program_space(home), &key))
}

/// Keyed record `key` of `home` as `tx` leaves it at `now`; the read joins its
/// read set and treats expired rows as absent.
pub fn read_keyed(
    tx: &mut Tx,
    home: &HomeLayout,
    key: &[Value],
    now: Timestamp,
) -> Result<Option<Vec<Value>>, Error> {
    let key = home.key_bytes(key)?;
    Ok(tx.keyed_record(&program_space(home), &key, Some(now))?)
}

/// Writes permanent keyed record `key` of `home` in `tx`, or deletes it on `None`.
pub fn write_keyed(
    tx: &mut Tx,
    home: &HomeLayout,
    key: &[Value],
    fields: Option<Vec<Value>>,
) -> Result<(), Error> {
    let key = home.key_bytes(key)?;
    Ok(tx.write_program_record(&program_space(home), &key, fields)?)
}

/// Writes expiring keyed record `key` of `home` in `tx` expiring at `expires_at`.
pub fn write_expiring_keyed(
    tx: &mut Tx,
    home: &HomeLayout,
    key: &[Value],
    fields: Vec<Value>,
    expires_at: Timestamp,
) -> Result<(), Error> {
    let key = home.key_bytes(key)?;
    Ok(tx.write_expiring_program_record(&program_space(home), &key, fields, expires_at)?)
}

/// Parameters for [`scan_keyed_filtered`].
// v2-guard: plain-data
pub struct KeyedScan<'a> {
    pub prefix: &'a [u8],
    pub after: Option<&'a RecordKey>,
    pub limit: usize,
    pub now: Timestamp,
}

/// Scans up to `limit` live keyed records of `R` matching `prefix` after
/// `after` through `tx`, joining the transaction's read set.
pub fn scan_keyed<R: WorthRecord>(
    tx: &mut Tx,
    home: &HomeLayout,
    prefix: &[u8],
    after: Option<&RecordKey>,
    limit: usize,
    now: Timestamp,
) -> Result<RecordPage<R>, Error> {
    scan_keyed_filtered(
        tx,
        home,
        KeyedScan {
            prefix,
            after,
            limit,
            now,
        },
        |_, _| Ok(true),
    )
}

/// Scans up to `scan.limit` live keyed records of `R` matching `scan.prefix`
/// after `scan.after` at expiry cutoff `scan.now`, invoking `allow` on each
/// row's decoded key values before releasing it or advancing the page cursor.
pub fn scan_keyed_filtered<R: WorthRecord>(
    tx: &mut Tx,
    home: &HomeLayout,
    scan: KeyedScan<'_>,
    mut allow: impl FnMut(&mut Tx, &[Value]) -> Result<bool, Error>,
) -> Result<RecordPage<R>, Error> {
    let KeyedScan {
        prefix,
        after,
        limit,
        now,
    } = scan;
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

/// Builds an atomic [`PublicationWrite`] for permanent governed keyed record `R` under `key`.
pub fn governance_record_write<R: WorthRecord<Expiry = Permanent, Writer = GovernanceWritten>>(
    home: HomeLayout,
    key: &[Value],
    update: impl Fn(Option<R>, worth_id::CommitId) -> Result<Option<R>, Error> + Send + Sync + 'static,
) -> Result<PublicationWrite, Error> {
    if !crate::kernel::admit_record_writer(true, R::RECORD.writer() == RecordWriter::Governance) {
        return Err(Error::unsupported(
            R::ROW_NAME,
            "action-written records cannot be written via governance",
        ));
    }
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
            let Some(record) = next else {
                return Ok(None);
            };
            let (actual_key, fields) = record
                .into_slots()
                .map_err(Error::from)
                .and_then(|slots| home.keyed(slots).map_err(Error::from))
                .and_then(|(key, fields)| Ok((home.key_bytes(&key)?, fields)))
                .map_err(|_| worth_relational::Error::Corrupt("governance record encode"))?;
            if actual_key != expected_key {
                return Err(worth_relational::Error::Schema(
                    "governance record key mismatch",
                ));
            }
            Ok(Some(fields))
        },
    ))
}

/// Home-owner authority for one installed platform ledger. An independently
/// opened copy with the same durable ID cannot reuse the original grant.
pub struct PlatformRecordGrant<P> {
    issuer: std::sync::Weak<Core>,
    home: worth_id::HomeId,
    table: worth_id::TableId,
    program: std::marker::PhantomData<fn(P) -> P>,
}

impl<P> PlatformRecordGrant<P> {
    pub fn issue<R: worth_query_decl::lowering::PlatformRecord>(
        core: &std::sync::Arc<Core>,
    ) -> Result<Self, Error>
    where
        P: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Record, R>,
    {
        let layout = core.lowered.home(R::ROW_NAME)?;
        if !layout.platform() || layout.table() != R::RECORD.table() {
            return Err(crate::error::error_from_inner(
                crate::error::ErrorInner::AccessDenied {
                    record: R::ROW_NAME,
                },
            ));
        }
        Ok(Self {
            issuer: std::sync::Arc::downgrade(core),
            home: core.rel.home_id(),
            table: layout.table(),
            program: std::marker::PhantomData,
        })
    }

    pub fn require<R: worth_query_decl::lowering::PlatformRecord>(
        &self,
        core: &std::sync::Arc<Core>,
    ) -> Result<(), Error> {
        let layout = core.lowered.home(R::ROW_NAME)?;
        if crate::kernel::admit_platform_record_write(
            layout.platform(),
            u128::from_le_bytes(self.home.to_bytes()),
            u128::from_le_bytes(core.rel.home_id().to_bytes()),
            self.table.get(),
            layout.table().get(),
        ) && self.issuer.ptr_eq(&std::sync::Arc::downgrade(core))
        {
            return Ok(());
        }
        Err(crate::error::error_from_inner(
            crate::error::ErrorInner::AccessDenied {
                record: R::ROW_NAME,
            },
        ))
    }
}
