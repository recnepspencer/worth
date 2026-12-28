//! Paged postings live in the home row tree. Installing, replacing or
//! retiring a memo projects the same edit on replay, without opening blobs.
use super::{
    cell, key_entities, memo_inputs, MemoInput, RowChange, RowKey, RowSpace, StoredCell,
    SystemCluster, AUTHORED,
};
use crate::Error;
use std::collections::BTreeSet;
use worth_id::{BranchId, CommitId, Derivation, Domain, EntityId};
use worth_value::Value;

type Audience = (BranchId, [u8; 32]);
type Output = (EntityId, usize);

/// Causal coordinates to resolve in a single audience's posting tree.
pub enum MemoQuery {
    Explain(EntityId, usize),
    Impact(BTreeSet<(EntityId, worth_id::SchemaAspectId)>),
}

impl MemoQuery {
    fn start(self) -> (bool, Vec<MemoInput>) {
        match self {
            Self::Explain(id, field) => (true, vec![MemoInput::Child(id, field)]),
            Self::Impact(sources) => (
                false,
                sources
                    .into_iter()
                    .flat_map(|(id, a)| [MemoInput::Row(id), MemoInput::Aspect(id, a)])
                    .collect(),
            ),
        }
    }
}

fn subject(row: &StoredCell) -> Option<(Audience, Output)> {
    let at = 5 + memo_inputs::offset(row)?;
    let Value::UInt(branch) = row.field(1)? else {
        return None;
    };
    let Value::Bytes(bound) = row.field(at)? else {
        return None;
    };
    let Value::Entity(id) = row.field(at + 1)? else {
        return None;
    };
    let Value::UInt(index) = row.field(at + 2)? else {
        return None;
    };
    let audience = (BranchId::new(*branch), bound.as_bytes().try_into().ok()?);
    Some((audience, (*id, usize::try_from(*index).ok()?)))
}

fn posting((branch, bound): Audience, output: bool, input: MemoInput) -> EntityId {
    let (tag, id, n) = match input {
        MemoInput::Row(id) => (0, id, 0),
        MemoInput::Aspect(id, a) => (1, id, u64::from(a.get())),
        MemoInput::Child(id, i) => (2, id, worth_id::usize_to_u64(i)),
    };
    let key = Derivation::new(Domain::Memo)
        .framed(b"posting")
        .u64(branch.get())
        .fixed(&bound)
        .u64(u64::from(output))
        .u64(tag)
        .fixed(&id.to_le_bytes())
        .u64(n);
    key_entities(key.finish()).0
}

fn postings(row: &StoredCell) -> BTreeSet<EntityId> {
    let Some((audience, (id, i))) = subject(row) else {
        return BTreeSet::new();
    };
    let Some((inputs, _)) = memo_inputs::unpack(|i| row.field(5 + i)) else {
        return BTreeSet::new();
    };
    let output = posting(audience, true, MemoInput::Child(id, i));
    inputs
        .into_iter()
        .map(|input| posting(audience, false, input))
        .chain([output])
        .collect()
}

impl RowSpace {
    pub(super) fn project_memos(changes: &mut Vec<RowChange>) {
        let mut extra = Vec::new();
        for change in changes
            .iter()
            .filter(|c| c.key.cluster() == SystemCluster::Memo.id())
        {
            let old = change
                .before
                .as_ref()
                .map(|r| postings(r.cell()))
                .unwrap_or_default();
            let new = change.after.as_ref().map(postings).unwrap_or_default();
            for &prefix in old.symmetric_difference(&new) {
                let key = RowKey::system(SystemCluster::MemoPostings, prefix, change.key.aspect())
                    .with_item(change.key.entity());
                extra.push(RowChange {
                    key,
                    before: None,
                    after: new.contains(&prefix).then(|| cell(Vec::new())),
                    phase: AUTHORED,
                });
            }
        }
        changes.extend(extra);
    }

    /// Follow output slots for explanations, or input slots for impact.
    /// A child edge points to a published value, distinct from a stored
    /// field read at the very same coordinate.
    pub fn visit_memos<E: From<Error>>(
        &self,
        snapshot: bool,
        audience: Audience,
        query: MemoQuery,
        select: impl Fn(&StoredCell) -> Option<CommitId>,
        mut visit: impl FnMut(Output, CommitId, &[Value]) -> Result<Option<BTreeSet<MemoInput>>, E>,
    ) -> Result<usize, E> {
        let (backwards, mut pending) = query.start();
        let mut seen = BTreeSet::new();
        let mut visited = BTreeSet::new();
        while let Some(input) = pending.pop() {
            if !seen.insert(input) {
                continue;
            }
            let prefix = posting(audience, backwards, input);
            for slot in self.posted_slots(prefix, &mut visited)? {
                let Some((out, at, tail)) = self.posted_memo(slot, audience, snapshot, &select)?
                else {
                    continue;
                };
                let Some(inputs) = visit(out, at, &tail)? else {
                    continue;
                };
                if backwards {
                    pending.extend(
                        inputs
                            .into_iter()
                            .filter(|v| matches!(v, MemoInput::Child(..))),
                    );
                } else {
                    pending.push(MemoInput::Child(out.0, out.1));
                }
            }
        }
        Ok(visited.len())
    }

    fn posted_memo(
        &self,
        slot: RowKey,
        audience: Audience,
        snapshot: bool,
        select: &dyn Fn(&StoredCell) -> Option<CommitId>,
    ) -> Result<Option<(Output, CommitId, Vec<Value>)>, Error> {
        let Some(row) = self.get(&slot)? else {
            return Ok(None);
        };
        let cell = row.cell();
        let Some((bound, out)) = subject(cell) else {
            return Ok(None);
        };
        if bound != audience {
            return Ok(None);
        }
        let Some(at) = select(cell) else {
            return Ok(None);
        };
        Ok(self
            .memo_metadata(cell, snapshot)?
            .map(|tail| (out, at, tail)))
    }

    fn posted_slots(
        &self,
        prefix: EntityId,
        visited: &mut BTreeSet<RowKey>,
    ) -> Result<Vec<RowKey>, Error> {
        let range =
            RowKey::entity_range(super::Scope::Home, SystemCluster::MemoPostings.id(), prefix);
        let mut slots = Vec::new();
        self.scan(&range, |key, _| {
            let slot = RowKey::system(SystemCluster::Memo, key.item(), key.aspect());
            if visited.insert(slot) {
                slots.push(slot);
            }
        })?;
        Ok(slots)
    }

    fn memo_metadata(
        &self,
        cell: &StoredCell,
        snapshot: bool,
    ) -> Result<Option<Vec<Value>>, Error> {
        let mut tail = Vec::new();
        // The first four slots are the header, slot four is the cached result.
        for i in 5..cell.len() {
            let Some(slot) = cell.slot(i) else {
                return Ok(None);
            };
            match slot.materialize(self.pages()) {
                Ok(value) => tail.push(value),
                Err(Error::Store(worth_store::Error::BlobMissing { .. })) => return Ok(None),
                Err(Error::Store(_)) if snapshot => return Ok(None),
                Err(error) => return Err(error),
            }
        }
        Ok(Some(tail))
    }
}
