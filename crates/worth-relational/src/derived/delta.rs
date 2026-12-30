//! A commit's reversible replacements. Only the new records travel in
//! the journal. Staging pairs them with the receiving head's records,
//! so replay and a rebased writer retain the same undo evidence.
use super::advance::output;
use super::heads::BranchDerived;
use super::parts::{get_settled, put_settled};
use super::persist::{Settled, Settlement};
use super::read_wire::{Decoded, Literals};
use super::recorded::Read;
use super::state::{DerivedState, Target};
use crate::pages::{Incoming, Outgoing, PageCodec, Pages};
use crate::rows::{
    aspect_key, directory_key, phase_stamp, DirectoryRow, LoggedWrite, RowKey, RowSpace, AUTHORED,
    OUTPUTS,
};
use crate::schema::{Schema, StoredDerivedOutput};
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_id::{CommitId, Stamp};
use worth_value::{ColumnReader, ColumnWriter, Error as ValueError};

pub(super) type Entry = (RowKey, Settled);
pub(super) type Replacement = (Target, (Option<Entry>, Option<Entry>));

#[derive(Clone, Default, Debug, Eq, PartialEq)]
pub struct DerivedDelta {
    pub(super) changes: Arc<Vec<Replacement>>,
    // Only the original head has proved the compact encoding lossless.
    journal: Journal,
}

#[derive(Clone, Default, Debug, Eq, PartialEq)]
enum Journal {
    #[default]
    Explicit,
    Implicit,
    Reuse(Arc<BTreeSet<Target>>),
}

impl Journal {
    fn reuses(&self, target: &Target) -> bool {
        match self {
            Self::Explicit => false,
            Self::Implicit => true,
            Self::Reuse(targets) => targets.contains(target),
        }
    }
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
            journal: Journal::Explicit,
        }
    }
    /// After a history move lost the cached graph, a changed request still
    /// travels in the journal. Never publish a partial graph as a full head.
    pub(crate) fn emissions(&self, target: Target) -> Option<crate::schema::Emissions> {
        let index = self
            .changes
            .binary_search_by_key(&target, |(t, _)| *t)
            .ok()?;
        let (_, (_, after)) = self.changes.get(index)?;
        let (_, settled) = after.as_ref()?;
        settled.value.as_ref().ok().map(|(_, rows)| rows.clone())
    }

    pub(crate) fn explicit(&self) -> bool {
        self.journal != Journal::Implicit && self.has_changes()
    }
    pub(crate) fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }
    /// Whether this commit settled a target `parent` already held without
    /// recording what it had been. A keyed child without a prior record was
    /// born here, on a subject whose own record `derived` still holds.
    pub(crate) fn missing_prior(
        &self,
        parent: &RowSpace,
        derived: &BranchDerived,
    ) -> Result<bool, Error> {
        for (target, (before, _)) in self.changes.iter() {
            let root = Target::root(target.0, target.1);
            if before.is_none()
                && parent.get(&directory_key(target.1))?.is_some()
                && !(target.is_child() && derived.tree.get(&root)?.is_some())
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(crate) fn write(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        // Admit the ordered targets as one budgeted list. Their bodies
        // follow in the same order and share one dictionary for this commit.
        out.write_list(&self.changes, |(target, _)| *target)?;
        let mut literals = Literals::default();
        for (target, (_, after)) in self.changes.iter() {
            if self.journal.reuses(target) {
                out.write_tag_u8(2);
            } else if let Some((key, settled)) = after {
                out.write_tag_u8(1);
                out.write(key)?;
                put_settled(out, settled, &mut literals)?;
            } else {
                out.write_tag_u8(0);
            }
        }
        Ok(())
    }

    pub(crate) fn read(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        let mut changes = input.read_list(
            |items: Vec<Replacement>| items,
            |items, t| items.push((t, (None, None))),
        )?;
        let invalid = ValueError::OutOfRange {
            what: "derived replacements",
        };
        if !ordered(&changes) {
            return Err(invalid);
        }
        let mut decoded = Decoded::default();
        let mut reuse = BTreeSet::new();
        for (target, (_, after)) in &mut changes {
            match input.read_tag_u8()? {
                0 => {}
                1 => *after = Some((input.read()?, get_settled(input, &mut decoded)?)),
                2 if !target.is_child() => {
                    reuse.insert(*target);
                }
                _ => return Err(invalid),
            }
        }
        let mut delta = Self::new(changes);
        if !reuse.is_empty() {
            delta.journal = Journal::Reuse(Arc::new(reuse));
        }
        Ok(delta)
    }

    pub(super) fn logged(&self, target: &Target) -> bool {
        !self.journal.reuses(target)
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
        let targets = std::mem::take(&mut state.changed_targets).iter().collect();
        let mut after = state.records(&targets)?;
        let mut before = records(base, schema, rows.0, &targets)?;
        let mut changes = Vec::new();
        for target in targets {
            let pair = (before.remove(&target), after.remove(&target));
            if pair.0 != pair.1 {
                changes.push((target, pair));
            }
        }
        changes.shrink_to_fit();
        let journal = if base.is_some_and(|head| !head.replayable) {
            Journal::Explicit
        } else {
            journal(&changes, schema, rows.1, writes, clock)?
        };
        Ok(Self {
            changes: Arc::new(changes),
            journal,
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
        let outputs = matches!(self.journal, Journal::Reuse(_)).then(|| outputs(schema, writes));
        let mut changes = Vec::new();
        for (target, (_, after)) in self.changes.iter() {
            let prior = old.remove(target);
            let after = if self.journal.reuses(target) && after.is_none() {
                let invalid = Error::Corrupt("missing implicit derived replacement");
                let write = outputs
                    .as_ref()
                    .and_then(|outputs| outputs.get(target))
                    .ok_or(invalid)?;
                Some(
                    infer(*target, write, prior.as_ref(), schema, rows.1, clock)?
                        .ok_or(Error::Corrupt("unknown implicit derived replacement"))?,
                )
            } else {
                after.clone()
            };
            if let Some((key, _)) = &after
                && output(schema, rows.1, *target)? != *key
            {
                return Err(Error::Corrupt("derived replacement key"));
            }
            changes.push((*target, (prior, after)));
        }
        Ok(Self::new(changes))
    }

    pub(crate) fn apply(
        &self,
        derived: &mut BranchDerived,
        forward: bool,
        revision: Stamp,
    ) -> Result<(), Error> {
        derived.apply_replacements(&self.changes, forward, revision)
    }
    pub(crate) fn rebase(&mut self, from: u64, to: u64) {
        self.journal = Journal::Explicit;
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
                let s = Arc::make_mut(&mut s.0);
                shift(&mut s.changed);
                shift(&mut s.observed);
                for read in &mut s.reads {
                    match read {
                        Read::Row { seen, .. } => seen.iter_mut().for_each(&shift),
                        Read::Range(scan) => scan.newest.iter_mut().for_each(&shift),
                        Read::Output { seen, .. } => shift(seen),
                        Read::Region { .. } => {}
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

impl BranchDerived {
    pub(super) fn record(
        &self,
        schema: &Schema,
        rows: &RowSpace,
        t: Target,
    ) -> Result<Option<Entry>, Error> {
        let Some(part) = self.tree.get(&t)? else {
            return Ok(None);
        };
        Ok(Some((output(schema, rows, t)?, part.load()?)))
    }
}

fn records(
    base: Option<&BranchDerived>,
    schema: &Schema,
    rows: &RowSpace,
    targets: &BTreeSet<Target>,
) -> Result<BTreeMap<Target, Entry>, Error> {
    let Some(base) = base else {
        return Ok(BTreeMap::new());
    };
    let mut found = BTreeMap::new();
    for &t in targets {
        if let Some(entry) = base.record(schema, rows, t)? {
            found.insert(t, entry);
        }
    }
    Ok(found)
}

fn outputs<'a>(schema: &Schema, writes: &'a [LoggedWrite]) -> BTreeMap<Target, &'a LoggedWrite> {
    let mut targets = BTreeMap::new();
    for w in writes
        .iter()
        .filter(|w| w.phase == OUTPUTS && w.key.bundled())
    {
        if let Some((id, _)) = schema.producer(w.key.aspect()) {
            targets.insert(Target::root(id, w.key.entity()), w);
        }
    }
    targets
}

// Reuse only records proved identical to replay. Check the read shape
// before probing any rows so dropped inputs never need to be read again.
fn journal(
    changes: &[Replacement],
    schema: &Schema,
    rows: &RowSpace,
    writes: &[LoggedWrite],
    clock: u64,
) -> Result<Journal, Error> {
    let outputs = outputs(schema, writes);
    let mut reuse = BTreeSet::new();
    for (t, (old, new)) in changes {
        let (Some(w), Some((_, settled))) = (outputs.get(t), new) else {
            continue;
        };
        if !settled.reads.iter().all(|r| matches!(r, Read::Row { .. })) {
            continue;
        }
        if let Some((_, prev)) = old
            && !prev
                .reads
                .iter()
                .filter_map(point)
                .eq(settled.reads.iter().filter_map(point))
        {
            continue;
        }
        if infer(*t, w, old.as_ref(), schema, rows, clock)?.as_ref() == new.as_ref() {
            reuse.insert(*t);
        }
    }
    Ok(if reuse.is_empty() {
        Journal::Explicit
    } else if reuse.len() == changes.len() && reuse.len() == outputs.len() {
        Journal::Implicit
    } else {
        Journal::Reuse(Arc::new(reuse))
    })
}

fn point(read: &Read) -> Option<RowKey> {
    match read {
        Read::Row { key, .. } => Some(*key),
        Read::Output { .. } | Read::Range(_) | Read::Region { .. } => None,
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
    let targets = outputs(schema, writes);
    let mut prior = records(base, schema, rows.0, &targets.keys().copied().collect())?;
    let mut changes = Vec::new();
    for (t, w) in targets {
        let old = prior.remove(&t);
        if let Some(new) = infer(t, w, old.as_ref(), schema, rows.1, clock)? {
            changes.push((t, (old, Some(new))));
        }
    }
    Ok(changes)
}

fn infer(
    t: Target,
    w: &LoggedWrite,
    old: Option<&Entry>,
    schema: &Schema,
    rows: &RowSpace,
    clock: u64,
) -> Result<Option<Entry>, Error> {
    let keys = if let Some((_, s)) = old {
        s.reads.iter().filter_map(point).collect::<Vec<_>>()
    } else if schema.measured(w.key.aspect()) {
        let directory = directory_key(t.1);
        let placement = rows
            .get(&directory)?
            .ok_or(Error::Corrupt("missing measured subject"))?;
        let place = DirectoryRow::decode(placement.cell())?;
        let sources = schema.aspect(w.key.aspect())?.index_sources();
        std::iter::once(directory)
            .chain(sources.iter().map(|a| aspect_key(place, t.1, *a)))
            .collect()
    } else {
        return Ok(None);
    };
    let mut reads = Vec::new();
    for key in keys {
        reads.push(Read::Row {
            key,
            seen: rows.get(&key)?.map(|a| a.stamp()),
        });
    }
    let value = (w.after.clone()).map_or(StoredDerivedOutput::Absent, StoredDerivedOutput::Inline);
    let changed = phase_stamp(clock, AUTHORED);
    let settled = Settled(Arc::new(Settlement {
        value: Ok((value, Default::default())),
        changed,
        observed: changed,
        reads,
        child: None,
    }));
    Ok(Some((w.key, settled)))
}

impl BranchDerived {
    pub(crate) fn advanced(
        base: Option<&Self>,
        pages: &Pages,
        delta: &DerivedDelta,
        at: (CommitId, Stamp),
    ) -> Result<Self, Error> {
        let mut derived = match base {
            Some(base) => base.clone(),
            None => Self::empty(at.0, pages),
        };
        derived.head = at.0;
        delta.apply(&mut derived, true, at.1)?;
        Ok(derived)
    }
}
