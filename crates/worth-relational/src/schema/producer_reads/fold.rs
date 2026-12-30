//! The only tracked cross-row read for a released fold. Its constructor
//! owns the callback. Ordinary producers never receive these operands.
use super::{DerivedReads, ProducerStop};
use crate::rows::{aspect_key, named, out_range};
use crate::schema::{DerivedDecl, DerivedOutput, EdgeDirection, Observed, Reach, RelationDecl};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

/// One node as the platform read it. Protected values stay on the trusted
/// side of the fold driver, which decides what an answer may use.
// v2-guard: plain-data
pub struct FoldNode<N, E> {
    pub readable: bool,
    pub row: N,
    pub lines: Vec<FoldLine<E>>,
}

/// An identified line has its own ID. A plain line orders by target.
// v2-guard: plain-data
pub struct FoldLine<E> {
    pub id: Option<EntityId>,
    pub target: EntityId,
    /// `None` when no placement stands at the target. That is a fault, and
    /// is never confused with a hidden part.
    pub visible: Option<bool>,
    pub readable: bool,
    pub row: E,
}

impl DerivedDecl {
    /// Settles `output` up `kind` from its own value at each target. Only
    /// the declared fields and that output are materialized, never an
    /// arbitrary remote row.
    pub(crate) fn folded(
        output: SchemaAspectId,
        kind: u32,
        (node, edge): (Vec<SchemaAspectId>, Vec<SchemaAspectId>),
        apply: impl Fn(
                &RelationDecl,
                EntityId,
                FoldNode<Vec<Value>, (Vec<Value>, Value)>,
            ) -> Result<Value, crate::Error>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        let observed = node.iter().chain(&edge).copied().collect::<Vec<_>>();
        let mut declaration = Self::tracked(output, move |reads, subject| {
            let schema = reads.schema;
            let relation = (schema.relation(kind)).map_err(|_| reads.undisclosed_link())?;
            let inputs = reads.fold_inputs(relation, &node, &edge)?;
            let answer = apply(relation, subject, inputs).map_err(|_| reads.undisclosed_link())?;
            Ok(DerivedOutput::Inline(vec![answer]))
        })
        .observes(
            Observed::Edges {
                relation: kind,
                direction: EdgeDirection::Out,
            },
            Reach::Settled,
        );
        declaration.folds = Some(kind);
        for aspect in observed {
            declaration = declaration.observes(Observed::Aspect(aspect), Reach::Settled);
        }
        declaration
    }
}

impl DerivedReads<'_, '_> {
    fn fold_inputs(
        &mut self,
        relation: &RelationDecl,
        node: &[SchemaAspectId],
        edge: &[SchemaAspectId],
    ) -> Result<FoldNode<Vec<Value>, (Vec<Value>, Value)>, ProducerStop> {
        let subject = self.subject;
        self.step()?;
        self.check_link_order(relation.kind(), EdgeDirection::Out, Some(subject))?;
        let row = self.fold_fields(subject, node)?;
        let mut adjacent = Vec::new();
        self.scan_keys(&out_range(subject, relation.kind()), |key, cell| {
            adjacent.push((key.item(), named(cell)))
        })?;
        let mut lines = Vec::with_capacity(adjacent.len());
        for (target, id) in adjacent {
            self.step()?;
            let Some(at) = self.placement(target)? else {
                return Err(self.undisclosed_link());
            };
            let child = self.produced_at(aspect_key(at, target, self.output))?;
            let Some([answer]) = child.as_deref() else {
                return Err(self.undisclosed_link());
            };
            let fields = match id {
                Some(line) => self.fold_fields(line, edge)?,
                None => Vec::new(),
            };
            lines.push(FoldLine {
                id,
                target,
                visible: Some(true),
                readable: true,
                row: (fields, answer.clone()),
            });
        }
        Ok(FoldNode {
            readable: true,
            row,
            lines,
        })
    }

    fn fold_fields(
        &mut self,
        id: EntityId,
        fields: &[SchemaAspectId],
    ) -> Result<Vec<Value>, ProducerStop> {
        let Some(at) = self.placement(id)? else {
            return Err(self.undisclosed_link());
        };
        let mut projected = Vec::with_capacity(fields.len());
        for &aspect in fields {
            let declared = self.schema.aspect(aspect).is_ok_and(|field| {
                field.table() == id.table()
                    && !field.policies().contains(&worth_authz::FieldPolicy::Secret)
            });
            if !declared {
                return Err(self.undisclosed_link());
            }
            let Some(cell) = self.tracked(&aspect_key(at, id, aspect))? else {
                return Err(self.undisclosed_link());
            };
            let values = self.values(&cell)?;
            let [value] = values.as_ref() else {
                return Err(self.undisclosed_link());
            };
            projected.push(value.clone());
        }
        Ok(projected)
    }
}
