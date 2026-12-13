//! The declared shape of a home: tables, aspects, relations and their graph
//! laws, row rules, derived outputs, indexes and the authorization policy.

mod aspect;
mod authority;
mod derived;
mod disclosure;
mod group;
mod index;
mod invariant;
pub(crate) use invariant::{InvariantInput, ScopeCheck, ScopePrepare};
mod manual;
mod naming;
mod policy;
mod producer_reads;
mod relation;
mod rollout;
mod rules;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_authz::{Ability, BranchPolicyId, RebacPolicy};
use worth_id::{SchemaAspectId, TableId};

pub(crate) use aspect::PartitionRule;
pub use aspect::{AspectDecl, AspectMerge};
pub(crate) use derived::Order;
pub use derived::{DerivedDecl, DerivedOutput, Producer};
pub(crate) use disclosure::{ActionSubject, CoDisclosure};
pub(crate) use group::contribution;
pub use index::{ExtractInput, Extractor, IndexDecl};
pub use invariant::{
    ChangedRow, FollowHop, InvariantDecl, InvariantFollow, InvariantRefusal, InvariantScope,
    OwnerEdge, RowBefore, ScopedRow, MAX_FOLLOW_HOPS, MAX_FOLLOW_NODES,
};
pub use manual::{ManualField, ManualSides};
pub use naming::{NamingScheme, SplitLabel};
pub use policy::{
    ApprovalDecl, ApprovalTouch, BranchPolicyDecl, GateDecl, GateLanding, GateReads, GateRefusal,
    IndexQuery, RefMove,
};
pub(crate) use producer_reads::{row_layout, Produced, ProducerFailure, RowStore};
pub use producer_reads::{DerivedReads, Unproduced};
pub use relation::{RelationDecl, WalkDirection};
pub use rollout::{InvariantSetDigest, RolloutPosture};
pub use rules::UniqueDecl;

use crate::rows::PRESENCE;
use crate::Error;

/// A validated, shareable schema.
#[derive(Clone)]
pub struct Schema(Arc<Catalog>);

#[derive(Default)]
struct Catalog {
    program_name: Option<&'static str>,
    tables: BTreeSet<TableId>,
    aspects: BTreeMap<SchemaAspectId, AspectDecl>,
    relations: BTreeMap<u32, RelationDecl>,
    unique: Vec<UniqueDecl>,
    one_of: Vec<Vec<SchemaAspectId>>,
    invariants: Vec<InvariantDecl>,
    derived: Vec<DerivedDecl>,
    stages: BTreeMap<SchemaAspectId, u16>,
    indexes: Vec<IndexDecl>,
    index_owners: BTreeMap<SchemaAspectId, SchemaAspectId>,
    extractors: BTreeMap<SchemaAspectId, Extractor>,
    policy: RebacPolicy,
    /// The co-disclosure classes, shared with every derived producer.
    classes: Arc<CoDisclosure>,
    schemes: Vec<NamingScheme>,
    /// Every branch policy a protection may name, by id.
    policies: BTreeMap<BranchPolicyId, BranchPolicyDecl>,
    /// The ability a program transition demands, when one is declared.
    transition: Option<Ability>,
    /// The table the program's principals are minted in, when declared.
    principal: Option<TableId>,
    /// Digest of invariants, unique, one_of and isolated aspects, set by `build`.
    rules: Option<InvariantSetDigest>,
}

/// Collects declarations; [`SchemaBuilder::build`] validates them together.
#[derive(Default)]
pub struct SchemaBuilder(Catalog);

impl Schema {
    pub fn builder() -> SchemaBuilder {
        SchemaBuilder::default()
    }

    pub(crate) fn program_name(&self) -> Option<&'static str> {
        self.0.program_name
    }

    pub(crate) fn aspect(&self, id: SchemaAspectId) -> Result<&AspectDecl, Error> {
        self.0.aspects.get(&id).ok_or(Error::UnknownAspect(id))
    }

    /// Every declared aspect, in id order.
    pub(crate) fn aspect_ids(&self) -> impl Iterator<Item = SchemaAspectId> + '_ {
        self.0.aspects.keys().copied()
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

    pub(crate) fn index_owner(&self, aspect: SchemaAspectId) -> Option<SchemaAspectId> {
        self.0.index_owners.get(&aspect).copied()
    }

    pub fn indexes(&self) -> &[IndexDecl] {
        &self.0.indexes
    }

    /// The extractor feeding `aspect`'s multikey and text indexes, if any.
    pub(crate) fn extractor(&self, aspect: SchemaAspectId) -> Option<&Extractor> {
        self.0.extractors.get(&aspect)
    }

    pub(crate) fn classes(&self) -> &Arc<CoDisclosure> {
        &self.0.classes
    }

    pub(crate) fn policy(&self) -> &RebacPolicy {
        &self.0.policy
    }

    pub(crate) fn scheme(&self, id: u32) -> Result<&NamingScheme, Error> {
        self.0
            .schemes
            .iter()
            .find(|scheme| scheme.id == id)
            .ok_or(Error::Naming("the naming scheme is not declared"))
    }

    /// The policy `named` names, when it names one; a protection naming a
    /// policy this schema does not declare refuses every movement, so an
    /// unknown policy never reads as none.
    pub(crate) fn branch_policy(
        &self,
        named: Option<BranchPolicyId>,
    ) -> Result<Option<&BranchPolicyDecl>, Error> {
        match named {
            None => Ok(None),
            Some(id) => (self.0.policies.get(&id))
                .map(Some)
                .ok_or(Error::UnknownBranchPolicy(id)),
        }
    }

    pub(crate) fn transition_ability(&self) -> Option<Ability> {
        self.0.transition
    }

    /// The canonical digest of this program's row rules: the set a branch
    /// must be reconciled to.
    pub fn invariant_digest(&self) -> InvariantSetDigest {
        // `build` sets it on every schema.
        self.0.rules.unwrap_or(InvariantSetDigest::VACUOUS)
    }
}

impl SchemaBuilder {
    /// Bind the host's checked program name. Direct schemas default to unnamed.
    pub fn program_name(mut self, name: &'static str) -> Self {
        self.0.program_name = Some(name);
        self
    }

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
        if let Order::Ranked { stage, .. } = derived.order {
            self.0.stages.insert(derived.output(), stage);
        }
        self.0.derived.push(derived);
        self
    }

    /// Maintain owner partitions for this index using the row's ownership aspect.
    pub fn partition_index(mut self, aspect: SchemaAspectId, owner: SchemaAspectId) -> Self {
        self.0.index_owners.insert(aspect, owner);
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

    /// Discloses each `child` row with the `owner` row it points at via `via`.
    pub fn disclosed_with(mut self, child: TableId, owner: TableId, via: u32) -> Self {
        Arc::make_mut(&mut self.0.classes).declare(child, owner, via);
        self
    }

    pub fn naming(mut self, scheme: NamingScheme) -> Self {
        self.0.schemes.push(scheme);
        self
    }

    /// Declares a branch policy protections may name.
    pub fn branch_policy(mut self, policy: BranchPolicyDecl) -> Self {
        self.0.policies.insert(policy.id, policy);
        self
    }

    /// Declares the capability a program transition demands: only a
    /// principal holding `ability` on the branch may run one.
    pub fn program_transitions(mut self, ability: Ability) -> Self {
        self.0.transition = Some(ability);
        self
    }

    pub fn build(self) -> Result<Schema, Error> {
        let mut catalog = self.0;
        group::install(&mut catalog)?;
        group::bind_floors(&mut catalog)?;
        validate(&catalog)?;
        let isolated: Vec<SchemaAspectId> = (catalog.aspects.values())
            .filter(|decl| decl.partition() == PartitionRule::Isolated)
            .map(AspectDecl::id)
            .collect();
        let mut schema = Schema(Arc::new(catalog));
        let digest = InvariantSetDigest::of(&schema, &isolated)?;
        Arc::get_mut(&mut schema.0)
            .ok_or(Error::Schema("shared unfinished schema"))?
            .rules = Some(digest);
        Ok(schema)
    }
}

fn validate(catalog: &Catalog) -> Result<(), Error> {
    naming::validate_schemes(catalog)?;
    (catalog.classes).validate(&catalog.relations, &catalog.aspects, &catalog.policy)?;
    let aspect = |id: &SchemaAspectId| catalog.aspects.get(id).ok_or(Error::UnknownAspect(*id));
    for decl in catalog.aspects.values() {
        if decl.id() == PRESENCE {
            return Err(Error::Schema("aspect 0 is reserved for entity presence"));
        }
        if !catalog.tables.contains(&decl.table()) {
            return Err(Error::UnknownTable(decl.table()));
        }
        if decl.manual_rule().is_some()
            && (decl.width() != 1 || decl.merge() != AspectMerge::ThreeWay)
        {
            return Err(Error::Schema(
                "a manual field is a single-field aspect merged three-way",
            ));
        }
        let single = matches!(
            decl.merge(),
            AspectMerge::Counter { .. } | AspectMerge::LastWriterWins | AspectMerge::PreferRicher
        );
        if single && decl.width() != 1 {
            return Err(Error::Schema(
                "a counter, last-writer-wins or prefer-richer aspect holds one field",
            ));
        }
    }
    for relation in catalog.relations.values() {
        for table in [relation.from, relation.to] {
            if !catalog.tables.contains(&table) {
                return Err(Error::UnknownTable(table));
            }
        }
        if relation.orbit {
            return Err(Error::Schema(
                "orbit laws are not enforced yet; drop `orbit` or model the group as an entity",
            ));
        }
        if relation.symmetric && relation.from != relation.to {
            return Err(Error::Schema(
                "a symmetric relation joins one table to itself",
            ));
        }
        if let Some(endpoints) = relation.identified {
            let decl = aspect(&endpoints)?;
            if decl.width() != 2 || decl.merge() != AspectMerge::ThreeWay || relation.symmetric {
                return Err(Error::Schema(
                    "an identified relation is directed, its endpoints one two-field three-way aspect",
                ));
            }
        }
    }
    for invariant in &catalog.invariants {
        invariant.validate(&catalog.tables, &catalog.aspects, &catalog.relations)?;
    }
    policy::validate_policies(catalog.policies.values(), &aspect, |table| {
        catalog.tables.contains(&table)
    })?;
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
    derived::validate_orders(catalog, &aspect)?;
    index::validate(catalog)?;
    authority::validate(catalog, &aspect)?;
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
