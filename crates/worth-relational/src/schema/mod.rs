//! The declared shape of a home: tables, aspects, relations and their graph
//! laws, row rules, derived outputs, indexes and the authorization policy.

mod authority;
mod dependency;
mod derived;
pub use dependency::{DependencyStep, Observed, OrderProblem, Reach};
mod disclosure;
mod emissions;
mod failure;
pub use failure::{ProducerDefect, ProducerLabel, RefusedProducer, Stop};
mod group;
mod reduction;
pub(crate) use reduction::{
    key_bytes, Contribution, Group, GroupEdit, Index, ReductionSlot, Rows as ReductionRows, Total,
};
pub use reduction::{ReductionPlan, ReductionSource};
mod index;
mod invariant;
mod linked;
mod naming;
mod occupancy;
pub use occupancy::{ComponentInputs, GroupInputs, LinkInputs};
mod pairs;
mod producer_reads;
mod ranks;
mod retained_edges;
mod rollout;
mod stages;
pub(crate) use stages::{Binding, GroupSet};
mod stats;
pub use retained_edges::RelationEnds;
pub use stats::{
    AttemptScope, AttemptStats, Attempts, SampleOrigin, SettlementCounts, SettlementStats,
};

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_authz::{Ability, BranchPolicyId, BranchProtection, RebacPolicy};
use worth_id::{SchemaAspectId, TableId};

use crate::rows::PRESENCE;
use crate::Error;
pub use derived::{decl_numbers, DerivedDecl, PathInputs};
pub(crate) use index::IndexDispatch;
pub use index::{ExtractInput, Extractor};
pub(crate) use invariant::{Attempt, ChangeCheck, InvariantInput, ScopeCheck, ScopePrepare};
pub use invariant::{InvariantChanges, InvariantDecl};
pub use linked::{LinkedInput, LinkedTarget};
pub use pairs::{PairEnd, PairInputs};
pub(crate) use producer_reads::{
    row_layout, scalar, Author, Children, Disclosers, Emissions, EmittedRows, Fault, Fields,
    Holder, Incoming, Local, Occurrence, Opened, Parent, Parents, PlannedName, ProbeRows, Produced,
    ProducerFailure, RowStore, Shared, Standing, StoredDerivedOutput, Terminal,
};
pub use producer_reads::{
    DerivedReads, EmittedEndpoint, FoldLine, FoldNode, ProducerStop, Refusal, Unproduced,
};
pub(crate) use worth_schema::{contribution, ActionSubject, CoDisclosure, PartitionRule};
pub use worth_schema::{
    ApprovalDecl, ApprovalTouch, AspectDecl, BranchPolicyDecl, ChangeInputs, ChangedRow,
    CheckReads, DerivedOutput, EdgeDirection, FollowHop, GateDecl, GateLanding, GateReads,
    GateRefusal, IndexDecl, IndexQuery, InvariantFollow, InvariantRefusal, InvariantScope,
    InvariantSetDigest, ManualField, ManualSides, MergeLaw, NamingScheme, Order, OwnerEdge,
    PolicyGate, RefMove, RelationDecl, RolloutPosture, RowBefore, ScopedRow, SplitLabel,
    StandingField, UniqueDecl, MAX_FOLLOW_NODES,
};

/// A validated, shareable schema, beside the counters of the home it is open in.
#[derive(Clone)]
pub struct Schema(Arc<Catalog>, Arc<stats::Counters>);

#[derive(Default)]
struct Catalog {
    helpers: Option<worth_exec::HelperThreads>,
    sensitive: bool,
    program_name: Option<&'static str>,
    profile_binding: Option<[u8; 32]>,
    tables: BTreeSet<TableId>,
    authored_witnesses: BTreeMap<TableId, Option<SchemaAspectId>>,
    deadlines: BTreeMap<TableId, SchemaAspectId>,
    aspects: Arc<BTreeMap<SchemaAspectId, AspectDecl>>,
    relations: BTreeMap<u32, RelationDecl>,
    identified_by_aspect: BTreeMap<SchemaAspectId, u32>,
    /// Reverse lookup of the schema's parent-to-child ownership relations.
    owned_by: BTreeMap<TableId, (TableId, u32)>,
    dispatch: Arc<IndexDispatch>,
    links: BTreeMap<TableId, Vec<(u32, SchemaAspectId, bool)>>,
    unique: Vec<UniqueDecl>,
    one_of: Vec<Vec<SchemaAspectId>>,
    invariants: Vec<InvariantDecl>,
    isolated: BTreeSet<SchemaAspectId>,
    derived: Vec<DerivedDecl>,
    group_writers: Vec<u32>,
    derived_by_output: BTreeMap<SchemaAspectId, u32>,
    derived_by_table: BTreeMap<TableId, Vec<u32>>,
    emitted: BTreeMap<TableId, SchemaAspectId>,
    key_owners: BTreeSet<TableId>,
    emitted_links: BTreeMap<u32, SchemaAspectId>,
    plan: stages::Plan,
    ranks: BTreeMap<TableId, SchemaAspectId>,
    topological: BTreeMap<TableId, TopologicalRank>,
    rank_parents: BTreeMap<TableId, SchemaAspectId>,
    footprints: BTreeMap<TableId, BTreeMap<u16, Binding>>,
    refined: bool,
    reductions: BTreeMap<SchemaAspectId, ReductionPlan>,
    indexes: Vec<IndexDecl>,
    named_index_binding: Option<[u8; 32]>,
    index_owners: BTreeMap<SchemaAspectId, SchemaAspectId>,
    pick_links: BTreeMap<SchemaAspectId, Vec<SchemaAspectId>>,
    extractors: BTreeMap<SchemaAspectId, Extractor>,
    policy: RebacPolicy,
    /// The co-disclosure classes, shared with every derived producer.
    classes: Arc<CoDisclosure>,
    freezes: BTreeMap<TableId, disclosure::Freeze>,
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
pub struct SchemaBuilder(Catalog, Vec<TopologicalRank>);
pub(crate) use ranks::TopologicalRank;

impl Schema {
    pub(crate) fn settlement_work(&self, work: worth_exec::Work) -> worth_exec::Work {
        match &self.0.helpers {
            Some(helpers) => work.reporting(helpers),
            None => work,
        }
    }
    pub fn builder() -> SchemaBuilder {
        SchemaBuilder::default()
    }

    /// Whether this is `other` itself, not one that declares the same.
    pub(crate) fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn has_sensitive_fields(&self) -> bool {
        self.0.sensitive
    }

    /// The host's structural layouts and label read declarations.
    pub fn profile_binding(&self) -> Option<[u8; 32]> {
        self.0.profile_binding
    }

    pub fn program_name(&self) -> Option<&'static str> {
        self.0.program_name
    }

    pub fn aspect(&self, id: SchemaAspectId) -> Result<&AspectDecl, Error> {
        self.0.aspects.get(&id).ok_or(Error::UnknownAspect(id))
    }

    /// Every declared aspect, in id order.
    pub(crate) fn aspect_ids(&self) -> impl Iterator<Item = SchemaAspectId> + '_ {
        self.0.aspects.keys().copied()
    }

    pub(crate) fn deadlines(&self) -> &BTreeMap<TableId, SchemaAspectId> {
        &self.0.deadlines
    }

    /// All declared tables, including those without rows or aspects.
    pub fn tables(&self) -> &BTreeSet<TableId> {
        &self.0.tables
    }

    pub(crate) fn has_table(&self, table: TableId) -> bool {
        self.0.tables.contains(&table)
    }

    pub fn relation(&self, kind: u32) -> Result<&RelationDecl, Error> {
        self.0
            .relations
            .get(&kind)
            .ok_or(Error::UnknownRelation(kind))
    }

    pub(crate) fn relations(&self) -> impl Iterator<Item = &RelationDecl> {
        self.0.relations.values()
    }

    pub(crate) fn identified_by_aspect(&self) -> &BTreeMap<SchemaAspectId, u32> {
        &self.0.identified_by_aspect
    }

    pub(crate) fn has_links(&self) -> bool {
        !self.0.links.is_empty()
    }

    /// Bound relations of a source table, with their field and optionality.
    pub fn links(&self, table: TableId) -> &[(u32, SchemaAspectId, bool)] {
        self.0.links.get(&table).map_or(&[], Vec::as_slice)
    }

    /// The unique keys the program declares.
    pub fn unique(&self) -> &[UniqueDecl] {
        &self.0.unique
    }

    pub(crate) fn one_of(&self) -> &[Vec<SchemaAspectId>] {
        &self.0.one_of
    }

    pub(crate) fn invariants(&self) -> &[InvariantDecl] {
        &self.0.invariants
    }

    pub fn derived(&self) -> &[DerivedDecl] {
        &self.0.derived
    }

    /// The table every entity of which `derived` gives an output.
    pub fn derived_table(&self, derived: &DerivedDecl) -> Result<TableId, Error> {
        Ok(self.aspect(derived.output)?.table())
    }

    pub(crate) fn classes(&self) -> &Arc<CoDisclosure> {
        &self.0.classes
    }

    pub(crate) fn has_gates(&self) -> bool {
        self.0
            .policies
            .values()
            .any(|policy| !policy.gates().is_empty())
    }

    pub fn policy(&self) -> &RebacPolicy {
        &self.0.policy
    }

    pub(crate) fn scheme(&self, id: u32) -> Result<&NamingScheme, Error> {
        self.0
            .schemes
            .iter()
            .find(|scheme| scheme.id() == id)
            .ok_or(Error::Naming("the naming scheme is not declared"))
    }

    pub(crate) fn pick_links(&self, aspect: SchemaAspectId) -> &[SchemaAspectId] {
        self.0.pick_links.get(&aspect).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn references(&self, gate: worth_authz::GateId) -> Result<&[StandingField], Error> {
        self.0
            .policies
            .values()
            .flat_map(|p| p.gates())
            .find_map(|rule| match rule {
                PolicyGate::References(id, fields) if *id == gate => Some(fields.as_slice()),
                PolicyGate::Rows(_) | PolicyGate::References(..) => None,
            })
            .ok_or(Error::Schema("undeclared reference gate"))
    }

    /// The policy `named` names, when it names one; a protection naming a
    /// policy this schema does not declare refuses every movement, so an
    /// unknown policy never reads as none.
    pub fn branch_policy(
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

    /// `recorded` as its policy enforces it, for a branch protected before
    /// the program gave that policy approvals.
    pub fn enforced(&self, recorded: BranchProtection) -> BranchProtection {
        let policy = recorded.policy().and_then(|id| self.0.policies.get(&id));
        policy.map_or(recorded, |policy| policy.enforced(recorded))
    }

    pub fn transition_ability(&self) -> Option<Ability> {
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
    /// Report helper reads to the confinement scope installed with the producer callbacks.
    pub fn settlement_helpers(mut self, helpers: worth_exec::HelperThreads) -> Self {
        self.0.helpers = Some(helpers);
        self
    }
    /// Bind the host's checked program name. Direct schemas default to unnamed.
    pub fn program_name(mut self, name: &'static str) -> Self {
        self.0.program_name = Some(name);
        self
    }

    /// Register the single-field timestamp aspect whose disclosure carries validity.
    pub fn valid_until(mut self, table: TableId, aspect: SchemaAspectId) -> Self {
        self.0.deadlines.insert(table, aspect);
        self
    }

    /// Bind the checked storage profiles to durable declarations.
    pub fn profile_binding(mut self, binding: [u8; 32]) -> Self {
        self.0.profile_binding = Some(binding);
        self
    }

    pub fn table(mut self, table: TableId) -> Self {
        self.0.tables.insert(table);
        self
    }

    pub fn aspect(mut self, aspect: AspectDecl) -> Self {
        Arc::make_mut(&mut self.0.aspects).insert(aspect.id(), aspect);
        self
    }

    pub fn relation(mut self, relation: RelationDecl) -> Self {
        self.0.relations.insert(relation.kind(), relation);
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

    pub fn policy(mut self, policy: RebacPolicy) -> Self {
        self.0.policy = policy;
        self
    }

    /// Discloses each `child` row with the `owner` row it points at via `via`.
    pub fn disclosed_with(mut self, child: TableId, owner: TableId, via: u32) -> Self {
        Arc::make_mut(&mut self.0.classes).declare(child, owner, via);
        self
    }

    /// Fence an authored pick and its standing through the same mandatory link.
    pub fn pick_within(
        mut self,
        source: SchemaAspectId,
        standing: SchemaAspectId,
        owner: SchemaAspectId,
    ) -> Self {
        self.0
            .pick_links
            .extend([(source, vec![owner]), (standing, vec![owner])]);
        self
    }

    pub fn naming(mut self, scheme: NamingScheme) -> Self {
        self.0.schemes.push(scheme);
        self
    }

    /// Declares a branch policy protections may name.
    pub fn branch_policy(mut self, policy: BranchPolicyDecl) -> Self {
        self.0.policies.insert(policy.id(), policy);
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
        emissions::bind_emissions(&mut catalog)?;
        ranks::bind(&mut catalog)?;
        ranks::bind_topological(&mut catalog, self.1)?;
        catalog.derived.sort_by_key(DerivedDecl::output);
        stages::bind_lookup(&mut catalog)?;
        linked::bind(&catalog)?;
        emissions::check_references(&catalog)?;
        stages::bind(&mut catalog)?;
        disclosure::bind_pick_links(&mut catalog)?;
        validate(&catalog)?;
        // `constraints::laws` refuses an edge that leaves any other table.
        catalog.policy = std::mem::take(&mut catalog.policy)
            .leaving(|kind| Some(catalog.relations.get(&kind.get())?.from()));
        catalog.dispatch = Arc::new(IndexDispatch::bind(&catalog)?);
        catalog.bind_relations();
        catalog.sensitive = catalog
            .aspects
            .values()
            .any(|a| a.policies().contains(&worth_authz::FieldPolicy::Sensitive));
        let isolated: Vec<SchemaAspectId> = (catalog.aspects.values())
            .filter(|decl| decl.partition() == PartitionRule::Isolated)
            .map(AspectDecl::id)
            .collect();
        catalog.isolated = isolated.iter().copied().collect();
        let mut schema = Schema(Arc::new(catalog), Arc::default());
        let digest = rollout::digest(&schema, &isolated)?;
        Arc::get_mut(&mut schema.0)
            .ok_or(Error::Schema("shared unfinished schema"))?
            .rules = Some(digest);
        Ok(schema)
    }
}

fn validate(catalog: &Catalog) -> Result<(), Error> {
    worth_schema::validate_schemes(&catalog.schemes, &catalog.tables)?;
    (catalog.classes).validate(&catalog.relations, &catalog.aspects, &catalog.policy)?;
    disclosure::validate_freezes(catalog)?;
    worth_schema::validate_shapes(
        &catalog.tables,
        &catalog.aspects,
        &catalog.relations,
        PRESENCE,
    )?;
    for invariant in &catalog.invariants {
        invariant
            .dependencies()
            .validate(&catalog.tables, &catalog.aspects, &catalog.relations)?;
    }
    worth_schema::validate_policies(
        &catalog.policies,
        &catalog.aspects,
        &catalog.tables,
        &catalog.relations,
    )?;
    worth_schema::validate_keys(&catalog.aspects, &catalog.unique, &catalog.one_of)?;
    worth_schema::validate_indexes(&catalog.indexes, &catalog.aspects)?;
    worth_schema::validate_authority(
        catalog.principal,
        &catalog.tables,
        &catalog.policy,
        &catalog.aspects,
    )?;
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

/// The bound that stopped a precedence traversal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TraversalLimit {
    Depth,
    Rows,
    Edges,
}
