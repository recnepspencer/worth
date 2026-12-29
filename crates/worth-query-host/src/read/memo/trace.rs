//! Direct causal edges travel with the memo. Reuse still checks the full
//! transitive dependency set, even if a child has since been evicted.
use super::{dependencies, Confined, Error, MemoDisclosure, Pinned, Reading};
use crate::memo::stored;
use crate::read::causal::value_aspect;
use std::collections::{BTreeMap, BTreeSet};
use stored::Input;
use worth_id::{EntityId, SchemaAspectId};
use worth_query_decl::{EntityRef, FieldRef, FieldType, WorthEntity};
use worth_relational::{MemoStanding, ReadView};

impl Reading<'_> {
    /// Name the existing field represented by this producer result for
    /// causal inspection. This does not write the field. Use a distinct
    /// coordinate for each independent output.
    #[must_use]
    pub fn publishes<E: WorthEntity, T: FieldType, const I: u16>(
        mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
    ) -> Self {
        self.output = Some((id.id(), field.index()));
        self
    }
}

impl<P> Confined<'_, P> {
    pub(super) fn record(&self, id: EntityId, fields: impl IntoIterator<Item = usize>) {
        if self.call.inherited.trace {
            for i in fields {
                if let Ok(aspect) = value_aspect(&self.snapshot.pinned.core, id.table(), i) {
                    self.record_aspect(id, aspect);
                }
            }
        }
    }

    pub(super) fn record_aspect(&self, id: EntityId, aspect: SchemaAspectId) {
        if self.call.inherited.trace {
            (self.call.evidence.borrow_mut())
                .input(&self.snapshot.pinned, Input::Aspect(id, aspect));
        }
    }

    pub(super) fn record_row(&self, id: EntityId) {
        if self.call.inherited.trace {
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
    let standing = stored::standing_under(program, core.config.query.default_page_size);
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
            let Some(metadata) = stored::metadata(program, tail, None)? else {
                return Ok(None);
            };
            if !dependencies::unmoved(pinned, &disclosure, from, &metadata.reads)? {
                return Ok(None);
            }
            let read = metadata
                .witnesses
                .iter()
                .map(|w| (w.entity, w.scope, (w.needed.0, &w.needed.1[..])));
            let Some(witnesses) = super::evidence::witnesses(read) else {
                return Ok(None);
            };
            if !view.rely_on_witnesses(witnesses)? {
                return Ok(None);
            }
            let out = (id, value_aspect(core, id.table(), index)?);
            let reads = edges.entry(out).or_default();
            for &input in &metadata.inputs {
                match input {
                    Input::Aspect(id, a) => {
                        reads.insert(((id, a), false));
                    }
                    Input::Child(id, i) => {
                        reads.insert(((id, value_aspect(core, id.table(), i)?), true));
                    }
                    Input::Row(id) => {
                        for i in 0..core.lowered.layout(id.table())?.fields.len() {
                            reads.insert(((id, value_aspect(core, id.table(), i)?), false));
                        }
                    }
                }
            }
            Ok(Some(metadata.inputs))
        },
    )?;
    core.readings.lock()?.causal_memos += worth_id::usize_to_u64(visited);
    Ok(edges)
}
