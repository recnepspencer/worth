//! The declared shape of a home: tables, aspects, relations and their graph
//! laws, row rules, derived outputs, indexes and the authorization policy.

mod aspect;
mod derived;
mod index;
mod relation;
mod rules;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_authz::RebacPolicy;
use worth_id::{SchemaAspectId, TableId};

pub use aspect::{AspectDecl, AspectMerge};
pub use derived::{DerivedDecl, DerivedOutput, Producer};
pub use index::{ExtractInput, Extractor, IndexDecl};
pub use relation::{DeleteRule, RelationDecl};
pub use rules::{InvariantDecl, RowPredicate, UniqueDecl};

use crate::rows::PRESENCE;
use crate::Error;

/// A validated, shareable schema.
#[derive(Clone)]
pub struct Schema(Arc<Catalog>);

#[derive(Default)]
pub(crate) struct Catalog {
    tables: BTreeSet<TableId>,
    aspects: BTreeMap<SchemaAspectId, AspectDecl>,
    relations: BTreeMap<u32, RelationDecl>,
    unique: Vec<UniqueDecl>,
    one_of: Vec<Vec<SchemaAspectId>>,
    invariants: Vec<InvariantDecl>,
    derived: Vec<DerivedDecl>,
    indexes: Vec<IndexDecl>,
    extractors: BTreeMap<SchemaAspectId, Extractor>,
    policy: RebacPolicy,
}

/// Collects declarations; [`SchemaBuilder::build`] validates them together.
#[derive(Default)]
pub struct SchemaBuilder(Catalog);

impl Schema {
    pub fn builder() -> SchemaBuilder {
        SchemaBuilder::default()
    }

    pub(crate) fn aspect(&self, id: SchemaAspectId) -> Result<&AspectDecl, Error> {
        self.0.aspects.get(&id).ok_or(Error::UnknownAspect(id))
    }

    pub(crate) fn has_table(&self, table: TableId) -> bool {
        self.0.tables.contains(&table)
    }

    pub(crate) fn relation(&self, kind: u32) -> Result<&RelationDecl, Error> {
        self.0
            .relations
            .get(&kind)
            .ok_or(Error::UnknownRelation(kind))
    }

    pub(crate) fn relations(&self) -> impl Iterator<Item = &RelationDecl> {
        self.0.relations.values()
    }

    pub(crate) fn unique(&self) -> &[UniqueDecl] {
        &self.0.unique
    }

    pub(crate) fn one_of(&self) -> &[Vec<SchemaAspectId>] {
        &self.0.one_of
    }

    pub(crate) fn invariants(&self) -> &[InvariantDecl] {
        &self.0.invariants
    }

    pub(crate) fn derived(&self) -> &[DerivedDecl] {
        &self.0.derived
    }

    /// The table every entity of which `derived` gives an output.
    pub(crate) fn derived_table(&self, derived: &DerivedDecl) -> Result<TableId, Error> {
        Ok(self.aspect(derived.output)?.table())
    }

    pub(crate) fn indexes(&self) -> &[IndexDecl] {
        &self.0.indexes
    }

    /// The extractor feeding `aspect`'s multikey and text indexes, if any.
    pub(crate) fn extractor(&self, aspect: SchemaAspectId) -> Option<&Extractor> {
        self.0.extractors.get(&aspect)
    }

    pub(crate) fn policy(&self) -> &RebacPolicy {
        &self.0.policy
    }
}

impl SchemaBuilder {
    pub fn table(mut self, table: TableId) -> Self {
        self.0.tables.insert(table);
        self
    }

    pub fn aspect(mut self, aspect: AspectDecl) -> Self {
        self.0.aspects.insert(aspect.id(), aspect);
        self
    }

    pub fn relation(mut self, relation: RelationDecl) -> Self {
        self.0.relations.insert(relation.kind, relation);
        self
    }

    pub fn unique(mut self, unique: UniqueDecl) -> Self {
        self.0.unique.push(unique);
        self
    }

    /// At most one aspect of `group` may be present on an entity.
    pub fn one_of(mut self, group: &[SchemaAspectId]) -> Self {
        self.0.one_of.push(group.to_vec());
        self
    }

    pub fn invariant(mut self, invariant: InvariantDecl) -> Self {
        self.0.invariants.push(invariant);
        self
    }

    pub fn derived(mut self, derived: DerivedDecl) -> Self {
        self.0.derived.push(derived);
        self
    }

    pub fn index(mut self, index: IndexDecl) -> Self {
        self.0.indexes.push(index);
        self
    }

    /// Feeds `aspect`'s multikey and text indexes through `extractor`
    /// instead of its fields as stored.
    pub fn extract(mut self, aspect: SchemaAspectId, extractor: Extractor) -> Self {
        self.0.extractors.insert(aspect, extractor);
        self
    }

    pub fn policy(mut self, policy: RebacPolicy) -> Self {
        self.0.policy = policy;
        self
    }

    pub fn build(self) -> Result<Schema, Error> {
        let catalog = self.0;
        validate(&catalog)?;
        Ok(Schema(Arc::new(catalog)))
    }
}

fn validate(catalog: &Catalog) -> Result<(), Error> {
    let aspect = |id: &SchemaAspectId| catalog.aspects.get(id).ok_or(Error::UnknownAspect(*id));
    for decl in catalog.aspects.values() {
        if decl.id() == PRESENCE {
            return Err(Error::Schema("aspect 0 is reserved for entity presence"));
        }
        if !catalog.tables.contains(&decl.table()) {
            return Err(Error::UnknownTable(decl.table()));
        }
    }
    for relation in catalog.relations.values() {
        for table in [relation.from, relation.to] {
            if !catalog.tables.contains(&table) {
                return Err(Error::UnknownTable(table));
            }
        }
        if relation.symmetric && relation.from != relation.to {
            return Err(Error::Schema(
                "a symmetric relation joins one table to itself",
            ));
        }
    }
    for unique in &catalog.unique {
        if unique.field >= aspect(&unique.aspect)?.width() {
            return Err(Error::Schema("a unique field lies beyond its aspect"));
        }
    }
    for group in &catalog.one_of {
        let tables: BTreeSet<_> = group
            .iter()
            .map(|id| aspect(id).map(AspectDecl::table))
            .collect::<Result<_, _>>()?;
        if tables.len() != 1 || group.len() < 2 {
            return Err(Error::Schema(
                "an exclusive group names two or more aspects of one table",
            ));
        }
    }
    let mut outputs = BTreeSet::new();
    for derived in &catalog.derived {
        aspect(&derived.output)?;
        if !outputs.insert(derived.output) {
            return Err(Error::Schema("two derived outputs write one aspect"));
        }
    }
    for index in &catalog.indexes {
        let decl = aspect(&index.aspect())?;
        let fits = match *index {
            IndexDecl::Ordered { field, .. } | IndexDecl::Text { field, .. } => {
                field < decl.width()
            }
            IndexDecl::Spatial { .. } => decl.width() >= 6,
            IndexDecl::Arena { .. } | IndexDecl::Multikey { .. } => decl.width() >= 1,
            IndexDecl::Interval { low, high, .. } => low < decl.width() && high < decl.width(),
        };
        if !fits {
            return Err(Error::Schema(
                "an index names fields its aspect does not have",
            ));
        }
    }
    for aspect in catalog.extractors.keys() {
        let fed = catalog.indexes.iter().any(|index| {
            index.aspect() == *aspect
                && matches!(index, IndexDecl::Multikey { .. } | IndexDecl::Text { .. })
        });
        if !fed {
            return Err(Error::Schema(
                "an extractor feeds no multikey or text index",
            ));
        }
    }
    Ok(())
}
