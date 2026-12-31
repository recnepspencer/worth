//! Direct causal edges travel with the memo. An answer claims them only while
//! its own reads and every answer it was given still stand here, as the saved
//! rows alone tell: inspection runs no recipe.
use super::dependencies::{self, Compared};
use super::persisted::{binding, Slot};
use super::{Error, MemoDisclosure, Pinned};
use crate::read::causal::value_aspect;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use worth_id::{EntityId, SchemaAspectId};
use worth_query_runtime::StoredDemand as Demand;
use worth_query_runtime::StoredInput as Input;
use worth_relational::{MemoStanding, ReadView, RecordedRead, RecordedReads};

impl super::ConfinedCore<'_> {
    pub(super) fn record(&self, id: EntityId, fields: impl IntoIterator<Item = usize>) {
        if self.call.traced {
            for i in fields {
                if let Ok(aspect) = value_aspect(&self.snapshot.pinned.core, id.table(), i) {
                    self.record_aspect(id, aspect);
                }
            }
        }
    }

    pub(super) fn record_aspect(&self, id: EntityId, aspect: SchemaAspectId) {
        if self.call.traced {
            (self.call.evidence.borrow_mut())
                .input(&self.snapshot.pinned, Input::Aspect(id, aspect));
        }
    }

    pub(super) fn record_row(&self, id: EntityId) {
        if self.call.traced {
            (self.call.evidence.borrow_mut()).input(&self.snapshot.pinned, Input::Row(id));
        }
    }
}

type Cell = (EntityId, SchemaAspectId);
pub(in crate::read) fn read(
    pinned: &Pinned,
    view: &ReadView,
    query: worth_relational::MemoQuery,
) -> Result<BTreeMap<Cell, BTreeSet<(Cell, bool)>>, Error> {
    let disclosure = MemoDisclosure::capture(pinned)?;
    let core = &pinned.core;
    let program = &core.program;
    // Published rows include the direct footprint. Its validation enforces
    // epoch equality wherever a disclosed diff is needed.
    let bound = disclosure.posture.bytes();
    let standing =
        worth_query_runtime::stored_standing_under(program, core.query_policy().default_page_size);
    let mut edges = BTreeMap::<Cell, BTreeSet<(Cell, bool)>>::new();
    let visited = core.rel.visit_memos(
        (pinned.branch(), bound),
        query,
        |row| {
            let MemoStanding::Computed { at, .. } = standing(row) else {
                return None;
            };
            Some(at)
        },
        |(id, index), from, tail| -> Result<_, Error> {
            let Some(metadata) = worth_query_runtime::stored_metadata(program, tail, None)? else {
                return Ok(None);
            };
            if dependencies::unmoved(pinned, &disclosure, from, &metadata.reads)? == Compared::Moved
            {
                return Ok(None);
            }
            let Some(witnesses) = super::disclosure::witnesses(&metadata.witnesses) else {
                return Ok(None);
            };
            if !view.rely_on_witnesses(witnesses)? {
                return Ok(None);
            }
            let mut inputs = metadata.inputs;
            if !given(pinned, &disclosure, &Arc::new(metadata.reads), &mut inputs)? {
                return Ok(None);
            }
            let out = (id, value_aspect(core, id.table(), index)?);
            let reads = edges.entry(out).or_default();
            for &input in &inputs {
                match input {
                    Input::Aspect(id, a) => {
                        reads.insert(((id, a), false));
                    }
                    Input::Child(id, i) => {
                        reads.insert(((id, value_aspect(core, id.table(), i)?), true));
                    }
                    Input::Row(id) => {
                        for i in 0..core.lowered.layout(id.table())?.fields().len() {
                            reads.insert(((id, value_aspect(core, id.table(), i)?), false));
                        }
                    }
                }
            }
            Ok(Some(inputs))
        },
    )?;
    core.readings.lock()?.causal_memos += worth_id::usize_to_u64(visited);
    Ok(edges)
}

/// Whether every answer behind `reads` is saved as it was given and stands
/// here. One without a field of its own adds what it read to `inputs`.
fn given(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    reads: &Arc<RecordedReads>,
    inputs: &mut BTreeSet<Input>,
) -> Result<bool, Error> {
    let core = &pinned.core;
    let mut seen = BTreeSet::new();
    // With whether what lies there is still read by the answer inspected,
    // rather than by a field on the way.
    let mut next = vec![(reads.clone(), true)];
    while let Some((reads, direct)) = next.pop() {
        for read in reads.reads() {
            let RecordedRead::Asked {
                recipe,
                question,
                answer_digest,
            } = read
            else {
                continue;
            };
            let identity = recipe.question_key(question);
            if !seen.insert((identity, *answer_digest, direct)) {
                continue;
            }
            let Ok(installed) = core.installed.recipes.get(recipe) else {
                return Ok(false);
            };
            let demand = Demand {
                identity,
                binding: binding(&core.program, &identity, disclosure.posture),
                producer: installed.decl.name(),
                output: installed.output(question.as_bytes())?,
            };
            let slot = Slot::of(demand, disclosure.clone());
            let Some((child, _)) = slot.lookup(pinned, installed.decl)? else {
                return Ok(false);
            };
            if child.digest() != *answer_digest {
                return Ok(false);
            }
            let direct = direct && demand.output.is_none();
            if direct {
                inputs.extend(child.inputs.iter().copied());
            }
            next.push((child.reads, direct));
        }
    }
    Ok(true)
}
