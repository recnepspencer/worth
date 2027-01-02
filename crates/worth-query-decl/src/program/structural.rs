//! Assembly is the first point where all downstream members are visible.
//! Walk the declaration graph once, retaining a predecessor per visited
//! declaration for a complete diagnostic without copying every path.

use super::{assemble::Catalog, assembled::Expressions};
use crate::{
    decl::FormulaRead, decl::IndexDecl, decl::IndexKind, decl::ProducerDecl, decl::RecordPlacement,
    row::FieldDecl, row::FieldId, row::Posture, Error,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use worth_value::{RankedFootprint, References, WorthBinaryValue};

type Name = &'static str;

#[derive(Default)]
struct Closure {
    edges: BTreeMap<Name, BTreeSet<Name>>,
    refused: BTreeMap<Name, Name>,
}

impl Closure {
    fn include(&mut self, source: Name, member: Name) {
        self.edges.entry(source).or_default().insert(member);
    }

    fn join(&mut self, a: Name, b: Name) {
        self.include(a, b);
        self.include(b, a);
    }

    fn fields(&mut self, row: Name, fields: &[FieldDecl]) {
        if let Some(field) = fields
            .iter()
            .find(|f| !f.structural || matches!(f.posture, Posture::Weak(_)))
        {
            self.refused.insert(row, field.name());
        }
    }

    fn visit(&self, roots: impl Iterator<Item = Name>) -> Result<(), Error> {
        let mut pending = VecDeque::new();
        let mut visited = BTreeMap::new();
        for root in roots {
            pending.push_back(root);
            visited.insert(root, None);
        }
        while let Some(node) = pending.pop_front() {
            if let Some(reason) = self.refused.get(node) {
                let mut path = vec![node];
                let mut root = node;
                while let Some(&Some(parent)) = visited.get(root) {
                    path.push(parent);
                    root = parent;
                }
                path.reverse();
                return Err(Error::invalid(
                    root,
                    format!(
                        "structural class {}: non-structural {reason}",
                        path.join(" -> ")
                    ),
                ));
            }
            for &next in self.edges.get(node).into_iter().flatten() {
                if let std::collections::btree_map::Entry::Vacant(entry) = visited.entry(next) {
                    entry.insert(Some(node));
                    pending.push_back(next);
                }
            }
        }
        Ok(())
    }
}

pub(super) fn check(
    catalog: &Catalog<'_>,
    expressions: &Expressions,
    indexes: &[IndexDecl],
) -> Result<(), Error> {
    let parts = catalog.parts;
    for p in parts.producers {
        labels(catalog, p)?;
    }
    for pair in parts.pair_producers {
        let reads = pair
            .reads
            .iter()
            .chain(pair.detail_reads)
            .copied()
            .chain(pair.linked.iter().map(|i| i.field()));
        explicit_labels(
            catalog,
            pair.name(),
            pair.labels,
            reads,
            &[pair.left, pair.right],
        )?;
    }
    for path in parts.path_producers {
        let reads = path
            .reads
            .iter()
            .copied()
            .chain(path.linked.iter().map(|i| i.field()));
        explicit_labels(catalog, path.name(), path.labels, reads, &[path.steps])?;
    }
    if !parts.entities.iter().any(|e| e.is_structural()) {
        return Ok(());
    }
    let mut graph = Closure::default();
    for entity in parts.entities {
        if let Some(class) = entity.disclosure_owner() {
            let owner = catalog.entity(entity.name(), class.owner())?;
            if entity.is_structural() && !owner.is_structural() {
                return Err(Error::invalid(
                    entity.name(),
                    format!(
                        "structural child {} must inherit its owner {} profile",
                        entity.name(),
                        owner.name()
                    ),
                ));
            }
            graph.join(class.owner(), entity.name());
        }
        if !entity.is_structural() {
            graph.refused.insert(entity.name(), "entity");
        }
    }
    for record in parts.records {
        if let RecordPlacement::Aspect { of } = record.placement() {
            graph.join(of, record.name());
        }
    }
    // An edge carries its source's profile only as far as the payload.
    // The target keeps its own disclosure class.
    for relation in parts.relations {
        if !relation.field_decls().is_empty() {
            graph.include(relation.from(), relation.name());
        }
    }
    for (&name, fields) in &catalog.rows {
        graph.fields(name, fields);
    }
    for row in parts.settled {
        let fields = row.layout().field_decls();
        graph.fields(row.name(), fields);
        // Only the engine binds references, when it fills the path or pair key.
        if let Some((_, field)) = fields.iter().enumerate().find(|(at, f)| {
            f.references() != References::None
                && u16::try_from(*at)
                    .ok()
                    .and_then(|at| row.side(at))
                    .is_none()
        }) {
            graph.refused.insert(row.name(), field.name());
        }
    }
    for p in parts.producers {
        let schedules = p.output() == RankedFootprint::FINGERPRINT
            && parts
                .producers
                .iter()
                .any(|q| q.footprint_source() == Some(p.name()));
        if !p.structural_output && !schedules {
            graph.refused.insert(p.name(), "producer output");
        }
        let inputs = p.inputs();
        for name in inputs
            .rows
            .iter()
            .copied()
            .chain(
                p.memo_footprint()
                    .into_iter()
                    .flat_map(|memo| memo.fields().iter().map(|field| field.row())),
            )
            .chain(p.emitted())
            .chain(inputs.upstream.iter().chain(&inputs.earlier).copied())
            .chain(p.footprint_source())
            .chain(inputs.linked.iter().map(|i| i.end()))
            .chain(inputs.reductions.iter().map(|d| d.row.name()))
        {
            graph.join(p.name(), name);
        }
    }
    for pair in parts.pair_producers {
        for name in [pair.left.on(), pair.right.on(), pair.row.name()]
            .into_iter()
            .chain(pair.linked.iter().map(|i| i.end()))
        {
            graph.join(pair.name(), name);
        }
    }
    for path in parts.path_producers {
        for name in [
            path.root.row(),
            path.steps.on(),
            path.inward.to(),
            path.row.name(),
        ]
        .into_iter()
        .chain(path.linked.iter().map(|i| i.end()))
        {
            graph.join(path.name(), name);
        }
    }
    // Formula::admit binds only own and owner fields. Local operands
    // and every projected index key are included in the row walk above.
    for (&(row, _), formula) in &expressions.formulas {
        if formula
            .reads()
            .iter()
            .any(|r| matches!(r, FormulaRead::Owner(_)))
            && let Some(owner) = catalog.entity(row, row)?.disclosure_owner()
        {
            graph.join(row, owner.owner());
        }
    }
    for index in indexes {
        graph.join(index.on(), index.name());
        if matches!(
            index.kind(),
            IndexKind::Postings { .. }
                | IndexKind::Bm25 {
                    extractor: Some(_),
                    ..
                }
        ) {
            graph.refused.insert(index.name(), "custom index extractor");
        }
    }
    graph.visit(
        parts
            .entities
            .iter()
            .filter(|e| e.is_structural() && e.disclosure_owner().is_none())
            .map(|e| e.name()),
    )
}

fn fields(catalog: &Catalog<'_>, row: Name) -> &'static [FieldDecl] {
    catalog
        .rows
        .get(row)
        .copied()
        .or_else(|| {
            catalog
                .parts
                .settled
                .iter()
                .find(|r| r.name() == row)
                .map(|r| r.layout().field_decls())
        })
        .unwrap_or_default()
}

fn is_label(catalog: &Catalog<'_>, id: FieldId) -> bool {
    fields(catalog, id.row())
        .get(id.index())
        .is_some_and(FieldDecl::contains_label)
}

/// Pair and path reads are closed field lists. Joining on a label would
/// give display text authority over which settled rows exist.
fn explicit_labels(
    catalog: &Catalog<'_>,
    name: Name,
    labels: &[FieldId],
    mut reads: impl Iterator<Item = FieldId> + Clone,
    indexes: &[IndexDecl],
) -> Result<(), Error> {
    if indexes
        .iter()
        .any(|i| !i.labels_declared(fields(catalog, i.on()), &[]))
    {
        return Err(Error::invalid(
            name,
            "a display label cannot address a join or path",
        ));
    }
    if labels
        .iter()
        .any(|&id| !reads.clone().any(|read| read == id))
        || reads.any(|id| is_label(catalog, id) != labels.contains(&id))
    {
        return Err(Error::invalid(
            name,
            "declare labels for exactly the Label inputs",
        ));
    }
    Ok(())
}

/// Memo reads without a field footprint include the complete declared row.
/// Required producers declare individual fields, including named read sets.
fn labels(catalog: &Catalog<'_>, p: &ProducerDecl) -> Result<(), Error> {
    if !p.label_fields().is_empty() && !p.target_set().is_empty() {
        return Err(Error::invalid(
            p.name(),
            "a labels reader cannot declare targets",
        ));
    }
    let inputs = p.inputs();
    for &id in p.label_fields() {
        if !is_label(catalog, id)
            || !(p.is_asked()
                || inputs.rows.contains(&id.row())
                || p.emitted().any(|n| n == id.row())
                || inputs.linked.iter().any(|i| i.field() == id))
        {
            return Err(Error::invalid(
                p.name(),
                "labels requires a Label field of a declared input or emission",
            ));
        }
    }
    if !p.label_fields().is_empty()
        && p.emitted().any(|n| {
            catalog
                .entities
                .get(n)
                .is_some_and(|e| matches!(e.emission_key(), Some((_, true))))
        })
    {
        return Err(Error::invalid(
            p.name(),
            "a labels reader cannot emit an emitted_key row",
        ));
    }
    let check = |id: FieldId| {
        if is_label(catalog, id) && !p.label_fields().contains(&id) {
            return Err(Error::invalid(
                p.name(),
                format!("declare labels for {} field {}", id.row(), id.index()),
            ));
        }
        Ok(())
    };
    for linked in inputs.linked {
        check(linked.field())?;
    }
    if p.is_required() {
        use crate::decl::Read;
        for input in inputs.manifest {
            if let Read::Field(id) | Read::Earlier(id) | Read::Departing(id) | Read::Evaluates(id) =
                input
            {
                check(id)?;
            }
        }
        for name in inputs.upstream.into_iter().chain(inputs.earlier) {
            if let Some(source) = catalog.parts.producers.iter().find(|q| q.name() == name) {
                for &id in source.label_fields() {
                    check(id)?;
                }
            }
        }
    }
    if let Some(memo) = p.memo_footprint() {
        for &id in memo.fields() {
            check(id)?;
        }
    } else if !p.is_required() {
        for row in inputs.rows {
            for (i, field) in fields(catalog, row).iter().enumerate() {
                if field.contains_label() {
                    let index = u16::try_from(i)
                        .map_err(|_| Error::invalid(row, "field position overflow"))?;
                    check(FieldId::new(row, index))?;
                }
            }
        }
    }
    Ok(())
}
