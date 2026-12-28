//! Cross-class producer inputs, admitted once as the schema is built. A
//! path leaves the subject by its sole target and may select one keyed
//! child or turn back to a sole source. The projected row owns the field
//! and, on a path that turns back, the second edge, so its projection
//! releases all the producer learns: that the row is there and one value.
//!
//! A projected row may itself be emitted. Its reader then settles after
//! every producer that can still write the row, so it never decides over a
//! set about to be replaced; a chain of such readers must end.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{Derivation, SchemaAspectId, TableId};

use super::{Catalog, DerivedDecl, Order, Schema};
use crate::Error;

/// How the subject's sole link selects the row releasing its field.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LinkedTarget {
    Direct,
    Back(u32),
    /// One authored child keyed under the link target as its disclosure owner.
    KeyedChild,
}

/// One declared cross-class input.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct LinkedInput {
    pub relation: u32,
    pub target: LinkedTarget,
    pub field: SchemaAspectId,
}

impl LinkedInput {
    /// Bind retained reads to the exact selection, disclosure edge and released field.
    pub fn bind(
        &self,
        schema: &Schema,
        ordinal: u32,
        mut hash: Derivation,
    ) -> Result<Derivation, Error> {
        let field = self.field;
        let relation = schema.relation(self.relation)?;
        hash = hash
            .fixed(b"linked-input")
            .fixed(&ordinal.to_le_bytes())
            .fixed(&self.relation.to_le_bytes())
            .fixed(&field.get().to_le_bytes())
            .fixed(&relation.from().get().to_le_bytes())
            .fixed(&relation.to().get().to_le_bytes());
        match self.target {
            LinkedTarget::Direct => {}
            LinkedTarget::KeyedChild => {
                let table = schema.aspect(field)?.table();
                let class = schema
                    .classes()
                    .child(table)
                    .ok_or(Error::Schema("missing projection owner"))?;
                hash = hash
                    .fixed(b"linked-keyed-child")
                    .fixed(&table.get().to_le_bytes())
                    .fixed(&class.via.to_le_bytes());
            }
            LinkedTarget::Back(back) => {
                let relation = schema.relation(back)?;
                hash = hash
                    .fixed(b"linked-back")
                    .fixed(&back.to_le_bytes())
                    .fixed(&relation.from().get().to_le_bytes())
                    .fixed(&relation.to().get().to_le_bytes());
            }
        }
        hash = match schema.aspect(field)?.projection_identity() {
            Some(identity) => hash.fixed(&[1]).u64(identity),
            None => hash.fixed(&[0]),
        };
        Ok(hash)
    }
}

impl DerivedDecl {
    #[must_use]
    pub fn linked_input(mut self, input: LinkedInput) -> Self {
        self.linked_inputs.push(input);
        self
    }

    pub fn linked_inputs(&self) -> &[LinkedInput] {
        &self.linked_inputs
    }

    /// Whether an input of this producer is a row another one emits.
    pub(crate) fn follows_emissions(&self) -> bool {
        !self.awaits.is_empty()
    }

    /// The keyed outputs that settle before this producer may run.
    pub(crate) fn awaits(&self) -> &BTreeSet<SchemaAspectId> {
        &self.awaits
    }
}

impl Schema {
    pub(crate) fn declares_input(&self, output: SchemaAspectId, input: LinkedInput) -> bool {
        self.producer(output)
            .is_some_and(|(_, decl)| decl.linked_inputs.contains(&input))
    }
}

/// Refuses every input that is no public projection of a sole row, and
/// binds each reader of emitted rows to the producers it settles after.
pub(super) fn bind(catalog: &mut Catalog) -> Result<(), Error> {
    let mut feeds = BTreeMap::new();
    let mut readers = Vec::new();
    for (at, decl) in catalog.derived.iter().enumerate() {
        let table = aspect_table(catalog, decl.output)?;
        let mut direct: BTreeSet<_> = (catalog.emitted.get(&table).into_iter().copied()).collect();
        let mut emitted = BTreeSet::new();
        if let Some(pairs) = decl.pair_inputs() {
            pairs.admit(catalog)?;
            let tables = pairs.tables(catalog)?;
            emitted.extend(tables.iter().filter_map(|at| catalog.emitted.get(at)));
        }
        for input in &decl.linked_inputs {
            let source = if let Some(path) = decl.path_inputs() {
                aspect_table(catalog, path.members)?
            } else if decl.pairs.is_some() {
                // A pair follows links of any of its witnesses.
                let relation = catalog.relations.get(&input.relation);
                relation
                    .ok_or(Error::UnknownRelation(input.relation))?
                    .from()
            } else {
                table
            };
            emitted.extend(admit(catalog, source, input)?);
        }
        if !emitted.is_empty() {
            if decl.terminal.is_some() || !matches!(decl.order, Order::Unranked) {
                return Err(Error::Schema(
                    "a linked reader of emitted rows is neither ranked nor terminal",
                ));
            }
            direct.append(&mut emitted);
            readers.push((at, decl.output));
        }
        feeds.insert(decl.output, direct);
    }
    for (at, output) in readers {
        let mut awaits = BTreeSet::new();
        let mut pending = vec![output];
        while let Some(next) = pending.pop() {
            for &writer in feeds.get(&next).into_iter().flatten() {
                if awaits.insert(writer) {
                    pending.push(writer);
                }
            }
        }
        if awaits.contains(&output) {
            return Err(Error::ProducerStageCycle);
        }
        let decl = (catalog.derived.get_mut(at)).ok_or(Error::Schema("missing producer"))?;
        decl.awaits = awaits;
    }
    Ok(())
}

/// The writers of the rows and edges `input` reads, once every edge of it
/// is sole and its field is an authored or emitted public projection.
fn admit(
    catalog: &Catalog,
    subject: TableId,
    input: &LinkedInput,
) -> Result<BTreeSet<SchemaAspectId>, Error> {
    let relation = |kind| (catalog.relations.get(&kind)).ok_or(Error::UnknownRelation(kind));
    let field = (catalog.aspects.get(&input.field)).ok_or(Error::UnknownAspect(input.field))?;
    let out = relation(input.relation)?;
    let mut sole = out.from() == subject
        && out.max_out() == Some(1)
        && out.disclosed_with_source(&catalog.aspects);
    let (end, back) = match input.target {
        LinkedTarget::Direct => (out.to(), None),
        LinkedTarget::Back(kind) => {
            let back = relation(kind)?;
            sole &= back.to() == out.to()
                && back.max_in() == Some(1)
                && back.disclosed_with_source(&catalog.aspects);
            (back.from(), Some(kind))
        }
        LinkedTarget::KeyedChild => {
            sole &= catalog
                .classes
                .child(field.table())
                .is_some_and(|class| class.owner == out.to())
                && !catalog.emitted.contains_key(&field.table());
            (field.table(), None)
        }
    };
    if !sole || end != field.table() {
        return Err(Error::Schema(
            "a linked input follows single, directed links from its subject to the field's row",
        ));
    }
    if field.projection_identity().is_none()
        || catalog.derived.iter().any(|d| d.output == input.field)
    {
        return Err(Error::Schema(
            "a linked input must be a public projection of a stored field",
        ));
    }
    let links = std::iter::once(input.relation).chain(back);
    Ok((catalog.emitted.get(&end).copied().into_iter())
        .chain(links.filter_map(|kind| catalog.emitted_links.get(&kind).copied()))
        .collect())
}

fn aspect_table(catalog: &Catalog, id: SchemaAspectId) -> Result<TableId, Error> {
    Ok(catalog
        .aspects
        .get(&id)
        .ok_or(Error::UnknownAspect(id))?
        .table())
}

impl super::Catalog {
    pub(super) fn bind_relations(&mut self) {
        for relation in self.relations.values() {
            if let Some(aspect) = relation.identified() {
                self.identified_by_aspect.insert(aspect, relation.kind());
            }
            if let Some((field, optional)) = relation.linked_field() {
                self.links.entry(relation.from()).or_default().push((
                    relation.kind(),
                    field,
                    optional,
                ));
            }
        }
    }
}
