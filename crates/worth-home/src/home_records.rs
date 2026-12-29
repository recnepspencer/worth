//! The home's global records read from one root without a transaction: a
//! read of home records needs no actor and moves nothing, so it takes the
//! pinned-snapshot door, not the write door.

use std::sync::Arc;

use worth_id::{BranchId, EntityId};
use worth_value::{Timestamp, Value};

use super::Home;
use crate::Error;
use worth_relational::{
    admit, cell_expiry, decode_expiry_target, expiry_of_key, program_nonce_key,
    record_expiry_range, record_key, DbRoot, ExpectedHeadToken, Holder, LoggedWrite, PinSnapshotOp,
    Role, RootDelta, RowKey, Scope, SnapshotPin, SystemCluster, WriteRecordsOp,
};

/// A typed keyed home record scannable via [`HomeRecords::scan_prefix`].
// v2-guard: law-trait
pub trait HomeRecord: Sized {
    /// The record space name (used to derive its `record_type_tag`).
    const SPACE: &'static str;
    /// Decodes one record from its exact user key bytes and stored fields.
    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error>;
}

/// Ordered cursor key identifying one keyed record in [`HomeRecords::scan_prefix`].
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct RecordKey {
    row_key: RowKey,
    user_key: Box<[u8]>,
}

impl RecordKey {
    pub fn from_row(row_key: RowKey, user_key: &[u8]) -> Self {
        Self {
            row_key,
            user_key: user_key.into(),
        }
    }

    pub fn row_key(&self) -> RowKey {
        self.row_key
    }

    /// The exact user key bytes stored with this record.
    pub fn as_bytes(&self) -> &[u8] {
        &self.user_key
    }
}

/// One bounded page returned by [`HomeRecords::scan_prefix`].
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecordPage<R> {
    pub items: Vec<(RecordKey, R)>,
    pub next: Option<RecordKey>,
}

/// Every global record as of one published root.
pub struct HomeRecords {
    pub(super) root: Arc<DbRoot>,
    shared: Arc<crate::Shared>,
    _held: Holder,
    _pin: Arc<SnapshotPin>,
}

/// One root's source reference and candidate lines with the futures they represent.
/// The source is present even when no redo is available.
// v2-guard: plain-data
pub struct RedoFutures {
    pub from: ExpectedHeadToken,
    pub candidates: Vec<(ExpectedHeadToken, worth_id::CommitId)>,
}

impl HomeRecords {
    /// Current line first. Fork points describe creation, never the
    /// direction of a later move.
    pub fn redo_futures(&self, current: BranchId) -> Result<RedoFutures, Error> {
        let from = self.root.reference(current)?.token(self.root.home);
        let head = from.head();
        let candidates: std::collections::BTreeSet<_> = self
            .history_lines()?
            .iter()
            .flat_map(|line| [line.line(), line.parent()])
            .collect();
        let mut futures = Vec::new();
        for branch in
            std::iter::once(current).chain(candidates.into_iter().filter(|id| *id != current))
        {
            let Some(line) = self.root.branches.get(&branch) else {
                continue;
            };
            let future = if line.head() == head {
                line.redo_tip()
            } else {
                Some(line.head())
            };
            if let Some(to) = future
                && self.root.graph.advance(head, to)?.0 == worth_merge::MergeAdvance::FastForward
            {
                futures.push((line.token(self.root.home), to));
            }
        }
        Ok(RedoFutures {
            from,
            candidates: futures,
        })
    }

    /// Branches on this same snapshot, for joining host names to live references.
    pub fn branches(&self) -> impl Iterator<Item = BranchId> + '_ {
        self.root.branches.keys().copied()
    }

    /// The fields of global record `record`, if this root holds it.
    pub fn get(&self, record: EntityId) -> Result<Option<Vec<Value>>, Error> {
        self.root
            .home_rows
            .get(&record_key(record))?
            .map(|row| row.cell().fields().map(<[Value]>::to_vec))
            .transpose()
    }

    /// Scans up to `limit` live keyed records of type `R` whose user key starts
    /// with `prefix`, strictly after `after`, in `worth-ptree` key order.
    pub fn scan_prefix<R: HomeRecord>(
        &self,
        prefix: &[u8],
        after: Option<&RecordKey>,
        limit: usize,
    ) -> Result<RecordPage<R>, Error> {
        let now = || Ok(self.shared.clock.sample()?.timestamp());
        let (rows, next_row) = self.root.home_rows.scan_keyed_records(
            R::SPACE,
            prefix,
            after.map(RecordKey::row_key),
            limit,
            Some(&now),
        )?;
        let mut items = Vec::with_capacity(rows.len());
        for (row_key, user_key, fields) in rows {
            let decoded = R::decode(user_key.as_bytes(), &fields)?;
            items.push((RecordKey::from_row(row_key, user_key.as_bytes()), decoded));
        }
        let next = next_row.and_then(|_| items.last().map(|(k, _)| k.clone()));
        Ok(RecordPage { items, next })
    }

    /// Raw prefix scan of keyed record `space` (for typed host decoders).
    pub fn scan_space(
        &self,
        space: &str,
        prefix: &[u8],
        after: Option<&RecordKey>,
        limit: usize,
    ) -> Result<(Vec<(RecordKey, Vec<Value>)>, Option<RecordKey>), Error> {
        let now = || Ok(self.shared.clock.sample()?.timestamp());
        let (rows, next_row) = self.root.home_rows.scan_keyed_records(
            space,
            prefix,
            after.map(RecordKey::row_key),
            limit,
            Some(&now),
        )?;
        let items: Vec<_> = rows
            .into_iter()
            .map(|(row_key, user_key, fields)| {
                (RecordKey::from_row(row_key, user_key.as_bytes()), fields)
            })
            .collect();
        let next = next_row.and_then(|_| items.last().map(|(k, _)| k.clone()));
        Ok((items, next))
    }

    /// Whether `digest` is spent in program nonce `space` at this root.
    pub fn program_nonce_spent(&self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        let key = program_nonce_key(space, digest);
        Ok(self.root.home_rows.get(&key)?.is_some())
    }
}

impl Home {
    /// The home's global records as of its latest root; every read through
    /// one snapshot comes from that root, so an index and the entries it
    /// lists never tear.
    pub fn home_records(&self) -> Result<HomeRecords, Error> {
        let pass = admit::<PinSnapshotOp>(&self.shared.admission)?;
        let held = self.hold(&pass, Role::PinnedSnapshot)?;
        let root = self.shared.published.read().map_err(|_| Error::Poisoned)?;
        Ok(HomeRecords {
            root: root.clone(),
            shared: Arc::clone(&self.shared),
            _pin: self.shared.pins.retain(None, Some(root.clone()))?,
            _held: held,
        })
    }

    /// Earliest expiry timestamp in [`SystemCluster::RecordExpiries`], if any.
    pub fn next_record_expiry(&self) -> Result<Option<Timestamp>, Error> {
        let root = self.root()?;
        let mut first = None;
        root.home_rows.tree().visit_while(
            RowKey::cluster_range(Scope::Home, SystemCluster::RecordExpiries.id()),
            false,
            |key, _| {
                first = Some(expiry_of_key(key));
                false
            },
        )?;
        Ok(first)
    }

    /// Sweeps up to `limit` expired keyed home records whose expiry timestamp
    /// is at or before the home's clock, returning `(retired, more_remaining)`.
    pub fn retire_expired_records(&self, limit: usize) -> Result<(usize, bool), Error> {
        if limit == 0 {
            return Ok((0, false));
        }
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        let mut retired = 0usize;
        let mut more = false;
        let outcome = self.publish_home(&pass, super::lanes::LaneSet::none(), |root, _| {
            let now = self.now()?;
            let mut writes = Vec::new();
            more = false;
            root.home_rows
                .scan_while(&record_expiry_range(now), |_, atom| {
                    let target = decode_expiry_target(atom.cell())?;
                    if let Some(row) = root.home_rows.get(&target)?
                        && cell_expiry(row.cell())?.is_some_and(|at| at <= now)
                    {
                        if writes.len() == limit {
                            more = true;
                            return Ok(false);
                        }
                        writes.push(LoggedWrite::authored(target, None));
                    }
                    Ok(true)
                })?;
            retired = writes.len();
            if writes.is_empty() {
                return Ok::<_, Error>(None);
            }
            writes.sort_by_key(|w| w.key);
            Ok(Some((RootDelta::transaction(Vec::new(), writes), None)))
        })?;
        outcome.into_result()?;
        Ok((retired, more))
    }
}

/// Builds a [`crate::PublicationWrite`] that atomically reads, transforms, and
/// updates one permanent keyed home record inside the same WAL frame as a ref
/// publication or branch deletion.
pub fn keyed_record_write(
    space: String,
    key: Vec<u8>,
    transform: impl Fn(Option<Vec<Value>>, worth_id::CommitId) -> Result<Option<Vec<Value>>, Error>
        + Send
        + Sync
        + 'static,
) -> crate::proposal::PublicationWrite {
    Arc::new(move |root, commit| {
        let address = worth_relational::keyed_record_key(&space, &key);
        let before = root
            .home_rows
            .get(&address)?
            .map(|row| row.cell().fields().map(<[Value]>::to_vec))
            .transpose()?;
        let current = worth_relational::keyed_fields(before, &key)?;
        let Some(next) = transform(current, commit)? else {
            return Ok(Vec::new());
        };
        let encoded = worth_relational::cell(worth_relational::keyed_row(&key, None, next)?);
        Ok(vec![LoggedWrite::authored(address, Some(encoded))])
    })
}
