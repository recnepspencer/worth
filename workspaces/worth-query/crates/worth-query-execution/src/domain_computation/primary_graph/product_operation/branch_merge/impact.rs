//! Which declared reads a merge can change, and the disclosed changes that do.
//!
//! The answer is a function of the preview's changes and of installed
//! declarations alone. A preview of a scope shows nothing outside it, so neither
//! does what is derived from it.
use worth_merge_algebra::causal_recompute::selected_in_order;
use worth_query_declaration::facade::{
    application_query::ApplicationQueryBinding,
    application_schema::ApplicationStructuredValueBinding,
};
use worth_query_installation::facade::{ApplicationSchema, WorthQueryInstalledGraphReadContract};

use super::change::WorthQuerySemanticChange;
use super::outcome::WorthQueryMergePreview;
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::facade::primary_graph::WorthQueryApplicationProjection;

/// One installed query: a declared query, or the source of an output family.
#[derive(Clone, Debug)]
pub struct WorthQueryImpactReads {
    name: String,
    scope: String,
    reads: WorthQueryInstalledGraphReadContract,
    projects_names: bool,
    /// The entity the reads are the source of, for an output family.
    output: Option<String>,
}

impl WorthQueryImpactReads {
    /// The installed reads of the query `Binding` declares.
    pub fn query<Schema: ApplicationSchema, Binding: ApplicationQueryBinding<Schema>>(
        application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    ) -> Result<Self, Denial>
    where
        <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<Schema, Binding::Query>,
    {
        let installed = application.installed_schema();
        let binding = installed
            .installed_query_binding::<Binding>()
            .map_err(|_| Denial::ScopeNotInstalled {
                name: std::any::type_name::<Binding>().to_owned(),
            })?;
        let query = binding.query();
        Ok(Self {
            name: query.name().to_owned(),
            scope: query.scope_entity().to_owned(),
            reads: query.read_graph().clone(),
            projects_names: <<Binding::ResultBinding as ApplicationStructuredValueBinding>::Value
                as WorthQueryApplicationProjection<Schema, Binding::Query>>::NAME_REQUIREMENT.reads_names(),
            output: None,
        })
    }

    /// The same reads, as the source of the family `family` that outputs `entity`.
    pub fn producing(mut self, family: &str, entity: &str) -> Self {
        self.name = family.to_owned();
        self.output = Some(entity.to_owned());
        self
    }

    /// Whether these reads can see `change`. Reads that reach past their
    /// declared graph see every record.
    fn see(&self, change: &WorthQuerySemanticChange) -> bool {
        let reads = &self.reads;
        let entity = |kind: &str| {
            [self.scope.as_str(), reads.root_entity()]
                .into_iter()
                .chain(reads.projections().iter().map(|read| read.entity()))
                .chain(
                    reads
                        .relations()
                        .iter()
                        .flat_map(|read| [read.from(), read.to()]),
                )
                .any(|read| read == kind)
        };
        let column = |kind: &str, aspect: &str, field: &str| {
            let at = |read: (&str, &str, &str)| read == (kind, aspect, field);
            reads
                .projections()
                .iter()
                .any(|read| at((read.entity(), read.aspect(), read.field())))
                || reads.predicates().iter().any(|read| at(read.field()))
                || reads.ordering().iter().any(|read| at(read.field()))
        };
        ImpactReadScope {
            extended: reads.has_extended_read_scope(),
            projects_names: self.projects_names,
            produces: self.output.is_some(),
        }
        .sees(change, entity, column, |kind| {
            reads.relations().iter().any(|read| read.relation() == kind)
        })
    }

    /// Whether these reads see what `output` is the source of.
    fn consume(&self, output: &Self) -> bool {
        let Some(produced) = output.output.as_deref() else {
            return false;
        };
        let reads = &self.reads;
        reads.has_extended_read_scope()
            || [self.scope.as_str(), reads.root_entity()]
                .into_iter()
                .chain(reads.projections().iter().map(|read| read.entity()))
                .chain(
                    reads
                        .relations()
                        .iter()
                        .flat_map(|read| [read.from(), read.to()]),
                )
                .any(|read| read == produced)
    }
}

struct ImpactReadScope {
    extended: bool,
    projects_names: bool,
    produces: bool,
}

impl ImpactReadScope {
    fn sees(
        &self,
        change: &WorthQuerySemanticChange,
        entity: impl Fn(&str) -> bool,
        column: impl Fn(&str, &str, &str) -> bool,
        relation: impl Fn(&str) -> bool,
    ) -> bool {
        use WorthQuerySemanticChange as Change;
        if self.extended {
            return true;
        }
        match change {
            // Names identify lineage, and do not disclose a record kind. The
            // producer can also read names through its operation's graph scope.
            Change::Naming { .. } => self.projects_names || self.produces,
            // A workflow definition has no subject to narrow to. A producer's
            // operation can observe more than its source query's graph.
            Change::Workflow { subject, .. } => {
                self.produces
                    || subject
                        .as_ref()
                        .and_then(|held| held.kind())
                        .is_none_or(entity)
            }
            Change::Entity { entity: held, .. } => held.kind().is_some_and(entity),
            Change::Field {
                entity: held,
                column: changed,
                ..
            }
            | Change::SecretField {
                entity: held,
                column: changed,
                ..
            } => held
                .kind()
                .is_some_and(|kind| column(kind, changed.aspect(), changed.field())),
            Change::Relation { relation: kind, .. } | Change::RelationField { kind, .. } => {
                relation(kind)
            }
        }
    }
}

/// One declared read a merge can change.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryImpactedRead {
    name: String,
    output: bool,
    changes: Vec<usize>,
    through: Vec<String>,
}

impl WorthQueryImpactedRead {
    /// The query's, or the output family's, declared name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether it is an output family, derived again once the merge settles.
    pub const fn is_output(&self) -> bool {
        self.output
    }

    /// The positions, among the preview's changes, of those it reads.
    pub fn changes(&self) -> &[usize] {
        &self.changes
    }

    /// The changed output families it reads.
    pub fn through(&self) -> &[String] {
        &self.through
    }
}

/// What a merge can change of the declared reads, and why.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryMergeImpact {
    impacted: Vec<WorthQueryImpactedRead>,
    scope_filtered: bool,
}

impl WorthQueryMergeImpact {
    /// What a merge the target already holds changes: nothing.
    pub const fn unchanged(scope_filtered: bool) -> Self {
        Self {
            impacted: Vec::new(),
            scope_filtered,
        }
    }

    /// Output families first, in their declared order, then queries in theirs.
    pub fn impacted(&self) -> &[WorthQueryImpactedRead] {
        &self.impacted
    }

    /// Whether only part of the product was shown.
    pub const fn scope_filtered(&self) -> bool {
        self.scope_filtered
    }
}

/// What `preview`'s changes can change of `outputs` and `queries`. An output
/// family is affected after every family whose output it reads, whatever order
/// they are declared in.
///
/// Complexity: O((outputs + queries) * (changes + outputs) * declared reads).
pub fn merge_impact(
    preview: &WorthQueryMergePreview,
    outputs: &[WorthQueryImpactReads],
    queries: &[WorthQueryImpactReads],
) -> WorthQueryMergeImpact {
    let changes = preview.changes();
    let seen = |reads: &WorthQueryImpactReads| -> Vec<usize> {
        (0..changes.len())
            .filter(|at| reads.see(&changes[*at]))
            .collect()
    };
    let direct: Vec<Vec<usize>> = outputs.iter().map(seen).collect();
    let consumed = |at: usize| {
        let reads = &outputs[at];
        (0..outputs.len()).filter(move |other| *other != at && reads.consume(&outputs[*other]))
    };
    let affected = affected_in_order(&direct, &consumed);
    let mut impacted = Vec::new();
    let through = |reads: &WorthQueryImpactReads| -> Vec<String> {
        (outputs.iter().zip(&affected))
            .filter(|(output, affected)| **affected && reads.consume(output))
            .map(|(output, _)| output.name.clone())
            .collect()
    };
    for (at, reads) in outputs.iter().enumerate() {
        if affected[at] {
            impacted.push(WorthQueryImpactedRead {
                name: reads.name.clone(),
                output: true,
                changes: direct[at].clone(),
                through: through(reads),
            });
        }
    }
    for reads in queries {
        let (changes, through) = (seen(reads), through(reads));
        if !changes.is_empty() || !through.is_empty() {
            impacted.push(WorthQueryImpactedRead {
                name: reads.name.clone(),
                output: false,
                changes,
                through,
            });
        }
    }
    WorthQueryMergeImpact {
        impacted,
        scope_filtered: preview.scope_filtered(),
    }
}

/// Which families are affected, by declaration position: those that see a shown
/// change, and those that consume an affected family.
fn affected_in_order<I: Iterator<Item = usize>>(
    direct: &[Vec<usize>],
    consumed: &impl Fn(usize) -> I,
) -> Vec<bool> {
    let changed: Vec<bool> = direct.iter().map(|seen| !seen.is_empty()).collect();
    let parents: Vec<Vec<_>> = (0..changed.len())
        .map(|at| consumed(at).collect())
        .collect();
    let mut affected = vec![false; direct.len()];
    for at in selected_in_order(&changed, &parents) {
        affected[at] = true;
    }
    affected
}

#[cfg(test)]
#[path = "impact/order_tests.rs"]
mod order_tests;
