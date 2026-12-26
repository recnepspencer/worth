//! Direct causal edges travel with the memo. Reuse still checks the full
//! transitive dependency set, even if a child has since been evicted.
use super::{dependencies, Confined, Error, MemoDisclosure, MemoField, Pinned, Reading};
use crate::memo::stored;
use crate::read::causal::value_aspect;
use std::collections::{BTreeMap, BTreeSet};
use stored::Input;
use worth_id::{Derivation, Domain, EntityId, SchemaAspectId};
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
                if let Ok(aspect) = value_aspect(&self.snapshot.pinned().core, id.table(), i) {
                    self.record_aspect(id, aspect);
                }
            }
        }
    }

    pub(super) fn record_aspect(&self, id: EntityId, aspect: SchemaAspectId) {
        if self.call.inherited.trace {
            let pinned = self.snapshot.pinned();
            (self.call.evidence.borrow_mut()).input(pinned, Input::Aspect(id, aspect));
        }
    }

    pub(super) fn record_row(&self, id: EntityId) {
        if self.call.inherited.trace {
            let pinned = self.snapshot.pinned();
            (self.call.evidence.borrow_mut()).input(pinned, Input::Row(id));
        }
    }
}

pub(super) fn audience(disclosure: &MemoDisclosure) -> [u8; 32] {
    Derivation::new(Domain::Memo)
        .fixed(&disclosure.posture.bytes())
        .fixed(&disclosure.view.relation_epoch().to_bytes())
        .finish()
}

type Cell = (EntityId, SchemaAspectId);
pub(in crate::read) fn read(
    pinned: &Pinned,
    view: &ReadView,
) -> Result<BTreeMap<Cell, BTreeSet<(Cell, bool)>>, Error> {
    let disclosure = MemoDisclosure::capture(pinned)?;
    let core = &pinned.core;
    let program = &core.program;
    let bound = audience(&disclosure);
    let standing = stored::standing_under(program);
    let mut edges = BTreeMap::<Cell, BTreeSet<(Cell, bool)>>::new();
    core.rel.visit_memos(
        |row| {
            let out = stored::subject(row, pinned.branch(), &bound)?;
            let MemoStanding::Computed { at, .. } = standing(row) else {
                return None;
            };
            Some((out, at))
        },
        |((id, index), from), tail| -> Result<(), Error> {
            let Some((inputs, fields)) = stored::metadata(program, tail) else {
                return Ok(());
            };
            if !dependencies::unmoved(pinned, &disclosure, from, &fields)? {
                return Ok(());
            }
            let read = fields.iter().filter_map(|field| {
                let MemoField::Witness {
                    entity,
                    scope,
                    needed: (builtin, domain),
                } = field
                else {
                    return None;
                };
                Some((*entity, *scope, (*builtin, &domain[..])))
            });
            let Some(witnesses) = super::evidence::witnesses(read) else {
                return Ok(());
            };
            if !view.rely_on_witnesses(witnesses)? {
                return Ok(());
            }
            let out = (id, value_aspect(core, id.table(), index)?);
            let reads = edges.entry(out).or_default();
            for input in inputs {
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
            Ok(())
        },
    )?;
    Ok(edges)
}
