//! A commit's reversible replacements. Only the new records travel in
//! the journal. Staging pairs them with the receiving head's records,
//! so replay and a rebased writer retain the same undo evidence.
use super::heads::BranchDerived;
use super::parts::ColdParts;
use super::persist::{Read, Settled};
use super::state::{DerivedState, Target};
use super::subset::output;
use crate::pages::{Incoming, Outgoing, PageCodec, Pages};
use crate::rows::{
    aspect_key, directory_key, phase_stamp, DirectoryRow, LoggedWrite, RowKey, RowSpace, AUTHORED,
    OUTPUTS,
};
use crate::schema::{DerivedOutput, Schema};
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_id::{CommitId, Stamp};
use worth_value::{ColumnReader, ColumnWriter, Error as ValueError};

pub(super) type Entry = (RowKey, Settled);
pub(super) type Replacement = (Target, (Option<Entry>, Option<Entry>));
type Updates = Vec<(Target, Option<Entry>)>;

#[derive(Clone, Default, Debug, Eq, PartialEq)]
pub struct DerivedDelta {
    pub(super) changes: Arc<Vec<Replacement>>,
    // Only the original head has proved the compact encoding lossless.
    compact: bool,
}

impl PageCodec for DerivedDelta {
    type Wire = Vec<Replacement>;
    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((*self.changes).clone())
    }
    fn unwire(wire: Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        if !ordered(&wire) {
            return Err(Error::Corrupt("derived history order"));
        }
        Ok(Self::new(wire))
    }
}
fn ordered<T>(entries: &[(Target, T)]) -> bool {
    !entries.is_empty()
        && entries
            .windows(2)
            .all(|pair| matches!(pair, [a, b] if a.0 < b.0))
}

impl DerivedDelta {
    pub(super) fn new(changes: Vec<Replacement>) -> Self {
        Self {
            changes: Arc::new(changes),
            compact: false,
        }
    }
    pub(crate) fn explicit(&self) -> bool {
        !self.compact && self.has_changes()
    }
    pub(crate) fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }
    /// The content of each blob the producers this delta settled attached,
    /// while the commit carrying it holds it: none once read back.
    pub(crate) fn staged_blobs(&self) -> crate::schema::Staged {
        let sets = self.changes.iter().filter_map(|(_, (_, new))| new.as_ref());
        sets.filter_map(|(_, settled)| settled.value.as_ref().ok())
            .flat_map(|(_, emissions)| emissions.blobs.held())
            .map(|(blob, content)| (*blob, content.clone()))
            .collect()
    }
    pub(crate) fn missing_prior(&self, parent: &RowSpace) -> Result<bool, Error> {
        for (target, (before, _)) in self.changes.iter() {
            if before.is_none() && parent.get(&directory_key(target.1))?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(crate) fn write(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        let updates: Updates = self
            .changes
            .iter()
            .map(|(t, (_, new))| (*t, new.clone()))
            .collect();
        out.write(&updates)
    }
    pub(crate) fn read(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        let entries: Updates = input.read()?;
        if !ordered(&entries) {
            return Err(ValueError::OutOfRange {
                what: "derived replacements",
            });
        }
        Ok(Self::new(
            entries
                .into_iter()
                .map(|(t, after)| (t, (None, after)))
                .collect(),
        ))
    }

    pub(crate) fn capture(
        state: Option<&mut DerivedState>,
        base: Option<&BranchDerived>,
        schema: &Schema,
        rows: (&RowSpace, &RowSpace),
        writes: &[LoggedWrite],
        clock: u64,
    ) -> Result<Self, Error> {
        let Some(state) = state else {
            return Ok(Self::default());
        };
        let targets = std::mem::take(&mut state.changed_targets);
        let mut after = state.records(&targets)?;
        let mut before = records(base, schema, rows.0, &targets)?;
        let mut changes = Vec::new();
        for target in targets {
            let pair = (before.remove(&target), after.remove(&target));
            if pair.0 != pair.1 {
                changes.push((target, pair));
            }
        }
        // Compact only on equality with the decoder, including every
        // read stamp and the order and multiplicity of edges. Check the
        // read-shape match first so implicit never re-reads a dropped key.
        let row_key = |r: &Read| match r {
            Read::Row { key, .. } => Some(*key),
            Read::Output { .. } | Read::Range { .. } => None,
        };
        let compact = changes.iter().all(|(_, (old, new))| {
            let Some((k, new)) = new else {
                return false;
            };
            if !new.watches.is_empty() || !new.reads.iter().all(|r| matches!(r, Read::Row { .. })) {
                return false;
            }
            match old {
                Some((_, prev)) => prev
                    .reads
                    .iter()
                    .filter_map(row_key)
                    .eq(new.reads.iter().filter_map(row_key)),
                None => schema.measured(k.aspect()),
            }
        }) && changes == implicit(base, schema, rows, writes, clock)?;
        Ok(Self {
            changes: Arc::new(changes),
            compact,
        })
    }

    pub(crate) fn receiving(
        &self,
        base: Option<&BranchDerived>,
        schema: &Schema,
        rows: (&RowSpace, &RowSpace),
        writes: &[LoggedWrite],
        clock: u64,
    ) -> Result<Self, Error> {
        if !self.has_changes() {
            return Ok(Self::new(implicit(base, schema, rows, writes, clock)?));
        }
        let targets = self.changes.iter().map(|(target, _)| *target).collect();
        let mut old = records(base, schema, rows.0, &targets)?;
        let mut changes = Vec::new();
        for (target, (_, after)) in self.changes.iter() {
            if let Some((key, _)) = after
                && output(schema, rows.1, *target)? != *key
            {
                return Err(Error::Corrupt("derived replacement key"));
            }
            changes.push((*target, (old.remove(target), after.clone())));
        }
        Ok(Self::new(changes))
    }

    pub(crate) fn apply(
        &self,
        parts: &mut ColdParts,
        forward: bool,
        revision: Stamp,
    ) -> Result<(), Error> {
        parts.apply(&self.changes, forward, revision)
    }
    pub(crate) fn rebase(&mut self, from: u64, to: u64) {
        self.compact = false;
        let shift = |s: &mut Stamp| {
            if s.seq().get() >> 16 == from {
                *s = phase_stamp(
                    to,
                    u16::try_from(s.seq().get() & u64::from(u16::MAX)).unwrap_or_default(),
                );
            }
        };
        for (_, (_, new)) in Arc::make_mut(&mut self.changes) {
            if let Some((_, s)) = new {
                shift(&mut s.changed);
                shift(&mut s.tolerant);
                for read in &mut s.reads {
                    match read {
                        Read::Row { seen, .. } | Read::Range { newest: seen, .. } => {
                            if let Some(stamp) = seen {
                                shift(stamp);
                            }
                        }
                        Read::Output { seen, .. } => shift(seen),
                    }
                }
            }
        }
    }
}

impl DerivedState {
    fn records(&self, targets: &BTreeSet<Target>) -> Result<BTreeMap<Target, Entry>, Error> {
        let nodes = targets.iter().filter_map(|t| self.node_of(*t));
        let mut settled = self.settled_of(nodes.clone());
        nodes
            .map(|n| {
                let missing = Error::Corrupt("missing derived output");
                Ok((
                    self.target_of(n).ok_or(missing)?,
                    (
                        self.output_of(n)
                            .ok_or(Error::Corrupt("missing output key"))?,
                        settled
                            .remove(&n)
                            .ok_or(Error::Corrupt("unsettled derived target"))?,
                    ),
                ))
            })
            .collect()
    }
}

impl ColdParts {
    pub(super) fn record(
        &self,
        schema: &Schema,
        rows: &RowSpace,
        t: Target,
    ) -> Result<Option<Entry>, Error> {
        let Some(part) = self.tree.get(&t)? else {
            return Ok(None);
        };
        Ok(Some((
            output(schema, rows, t)?,
            part.clone()
                .ok_or(Error::Corrupt("unsettled derived target"))?,
        )))
    }
}

fn records(
    base: Option<&BranchDerived>,
    schema: &Schema,
    rows: &RowSpace,
    targets: &BTreeSet<Target>,
) -> Result<BTreeMap<Target, Entry>, Error> {
    match base {
        Some(BranchDerived::Live { state, .. }) => state.records(targets),
        Some(BranchDerived::Cold { parts, .. }) => {
            let mut found = BTreeMap::new();
            for &t in targets {
                if let Some(entry) = parts.record(schema, rows, t)? {
                    found.insert(t, entry);
                }
            }
            Ok(found)
        }
        None => Ok(BTreeMap::new()),
    }
}

// A scalar output written in the first materialization phase can
// reuse its old point-read shape. A measured projection's shape is
// completely specified even at birth. Neither calls the producer.
fn implicit(
    base: Option<&BranchDerived>,
    schema: &Schema,
    rows: (&RowSpace, &RowSpace),
    writes: &[LoggedWrite],
    clock: u64,
) -> Result<Vec<Replacement>, Error> {
    let mut targets = BTreeMap::new();
    for w in writes
        .iter()
        .filter(|w| w.phase == OUTPUTS && w.key.bundled())
    {
        if let Some((id, _)) = schema.producer(w.key.aspect()) {
            targets.insert((id, w.key.entity()), w);
        }
    }
    let mut prior = records(base, schema, rows.0, &targets.keys().copied().collect())?;
    let mut changes = Vec::new();
    for (t, w) in targets {
        let old = prior.remove(&t);
        let keys = if let Some((_, s)) = &old {
            s.reads
                .iter()
                .filter_map(|read| {
                    if let Read::Row { key, .. } = read {
                        Some(*key)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        } else if schema.measured(w.key.aspect()) {
            let directory = directory_key(t.1);
            let placement = rows
                .1
                .get(&directory)?
                .ok_or(Error::Corrupt("missing measured subject"))?;
            let place = DirectoryRow::decode(placement.cell())?;
            let sources = schema.aspect(w.key.aspect())?.index_sources();
            std::iter::once(directory)
                .chain(sources.iter().map(|a| aspect_key(place, t.1, *a)))
                .collect()
        } else {
            continue;
        };
        let mut reads = Vec::new();
        for key in keys {
            reads.push(Read::Row {
                key,
                seen: rows.1.get(&key)?.map(|a| a.stamp()),
            });
        }
        let value = w
            .after
            .as_ref()
            .map_or(DerivedOutput::Absent, |v| DerivedOutput::Inline(v.to_vec()));
        let changed = phase_stamp(clock, AUTHORED);
        let settled = Settled {
            value: Ok((value, Default::default())),
            changed,
            tolerant: changed,
            anchor: None,
            reads,
            watches: Vec::new(),
        };
        changes.push((t, (old, Some((w.key, settled)))));
    }
    Ok(changes)
}

impl BranchDerived {
    pub(crate) fn cold(
        base: Option<&Self>,
        schema: &Schema,
        rows: &RowSpace,
        pages: &Pages,
    ) -> Result<ColdParts, Error> {
        match base {
            Some(Self::Cold { parts, .. }) => {
                let mut parts = parts.clone();
                parts.postings = Some(parts.indexed(schema, rows, pages)?);
                Ok(parts)
            }
            Some(Self::Live { state, .. }) => state.persisted(pages),
            None => Ok(ColdParts::empty(pages)),
        }
    }
    pub(crate) fn advanced(
        base: Option<&Self>,
        schema: &Schema,
        rows: &RowSpace,
        pages: &Pages,
        delta: &DerivedDelta,
        at: (CommitId, Stamp),
    ) -> Result<Self, Error> {
        let mut parts = if !delta.has_changes()
            && let Some(Self::Cold { parts, .. }) = base
        {
            parts.clone()
        } else {
            Self::cold(base, schema, rows, pages)?
        };
        delta.apply(&mut parts, true, at.1)?;
        Ok(Self::Cold { head: at.0, parts })
    }
}
