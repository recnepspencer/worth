//! Direct causal edges travel with the memo. Reuse still checks the full
//! transitive dependency set, even if a child has since been evicted.
use super::{dependencies, Confined, Error, MemoDisclosure, Pinned, Reading};
use crate::memo::stored;
use crate::read::causal::value_aspect;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{Derivation, Domain, EntityId, SchemaAspectId};
use worth_query_decl::{EntityRef, FieldRef, FieldType, WorthEntity};
use worth_relational::{MemoStanding, ReadView};
use worth_value::Value;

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
        self.call
            .evidence
            .borrow_mut()
            .inputs
            .extend(fields.into_iter().map(|i| (id, i)));
    }

    pub(super) fn record_row(&self, id: EntityId) {
        if let Ok(layout) = self.snapshot.pinned().core.lowered.layout(id.table()) {
            self.record(id, 0..layout.fields.len());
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
) -> Result<BTreeMap<Cell, BTreeSet<Cell>>, Error> {
    let disclosure = MemoDisclosure::capture(pinned)?;
    let core = &pinned.core;
    let program = &core.program;
    let bound = audience(&disclosure);
    let standing = stored::standing_under(program);
    let mut candidates = Vec::new();
    core.rel.visit_memos(
        |row| {
            let out = stored::subject(row, pinned.branch(), &bound)?;
            let MemoStanding::Computed { .. } = standing(row) else {
                return None;
            };
            let Value::Bytes(key) = row.field(0)? else {
                return None;
            };
            Some((
                out,
                stored::MemoBinding::new(key.as_bytes().try_into().ok()?),
            ))
        },
        |(out, key), row| {
            if let Some(cached) = stored::decode(program, key, row) {
                candidates.push((out, cached));
            }
        },
    )?;
    let mut edges = BTreeMap::<Cell, BTreeSet<Cell>>::new();
    let cell =
        |(id, index): (EntityId, usize)| Some((id, value_aspect(core, id.table(), index).ok()?));
    for (out, cached) in candidates {
        let Some(out) = cell(out) else { continue };
        if !dependencies::valid(pinned, &disclosure, &cached, None)? {
            continue;
        }
        let Some(witnesses) = super::evidence::witnesses(&cached) else {
            continue;
        };
        if view.rely_on_witnesses(witnesses)? {
            edges
                .entry(out)
                .or_default()
                .extend(cached.inputs.into_iter().filter_map(cell));
        }
    }
    Ok(edges)
}
