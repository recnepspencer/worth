//! Required derived outputs: pure producers materialized in the same visible
//! revision as their inputs, kept current by the branch's dependency graph.

use std::{collections::BTreeSet, sync::Arc};

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use super::{DerivedOutput, DerivedReads, LinkedInput, Order, RelationDecl, Schema, Unproduced};
use super::{Fault, Observed, Reach};
use super::{ProducerLabel, RefusedProducer};
use crate::Error;

type Producer = Arc<
    dyn Fn(&mut DerivedReads<'_, '_>, EntityId) -> Result<DerivedOutput, Unproduced> + Send + Sync,
>;
type ChildProducer = Arc<
    dyn Fn(&mut DerivedReads<'_, '_>, EntityId, &[u8], &[u8]) -> Result<DerivedOutput, Unproduced>
        + Send
        + Sync,
>;
type ChildSettled = Arc<dyn Fn(&[u8], bool, u64) + Send + Sync>;
type RetractHook = Arc<dyn Fn(u64) + Send + Sync>;
type Fixed =
    Arc<dyn Fn(EntityId, &[Option<&[Value]>]) -> Result<DerivedOutput, Unproduced> + Send + Sync>;

/// Structural path inputs bound to a witnessed writer at open.
// v2-guard: plain-data
#[derive(Clone)]
pub struct PathInputs {
    pub start: SchemaAspectId,
    pub members: SchemaAspectId,
    pub inward: u32,
    pub row_version: u16,
    pub depth: u16,
    pub partition: u16,
    pub terminal: Option<u16>,
    pub fields: BTreeSet<SchemaAspectId>,
}

#[derive(Clone)]
pub(crate) struct EmissionKey {
    pub(crate) table: TableId,
    pub(crate) name: &'static str,
    pub(crate) fingerprint: worth_value::TypeFingerprint,
    pub(crate) digest: Option<SchemaAspectId>,
    owner_life: bool,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum FormulaInputs {
    Fixed,
    Editable,
}

/// One tier-one materialized output.
#[derive(Clone)]
pub struct DerivedDecl {
    pub(crate) output: SchemaAspectId,
    pub(crate) label: ProducerLabel,
    say: Option<fn(&super::Refusal) -> Option<String>>,
    version: u16,
    pub(crate) producer: Producer,
    pub(crate) occupancy: Option<Arc<super::GroupInputs>>,
    pub(crate) child_producer: Option<ChildProducer>,
    pub(crate) on_child_settled: Option<ChildSettled>,
    pub(crate) on_retract: Option<RetractHook>,
    pub(crate) fixed: Option<Fixed>,
    pub(crate) order: Order,
    pub(super) observations: BTreeSet<(Observed, Reach)>,
    pub(super) departing: bool,
    pub(super) formula: Option<FormulaInputs>,
    pub(crate) group: usize,
    pub(crate) level: u16,
    pub(crate) emits: Vec<TableId>,
    pub(crate) keys: Vec<EmissionKey>,
    pub(crate) targets: BTreeSet<TableId>,
    pub(crate) reference_fields: std::collections::BTreeMap<u32, &'static str>,
    pub(crate) links: Vec<u32>,
    pub(super) linked_inputs: Vec<LinkedInput>,
    pub(crate) witnessed: bool,
    pub(super) path: Option<Arc<PathInputs>>,
    pub(super) pairs: Option<Arc<super::PairInputs>>,
    pub(super) partitions: Vec<(TableId, SchemaAspectId)>,
    pub(crate) indexed: u8,
    pub(super) footprint: Option<super::stages::Binding>,
    /// The acyclic relation a released fold settles along.
    pub(crate) folds: Option<u32>,
}

impl DerivedDecl {
    /// The membership region and callback fields are part of recovery identity.
    #[must_use]
    pub fn paths(mut self, inputs: PathInputs) -> Self {
        self.path = Some(Arc::new(inputs));
        self.witnessed_rows().reads_authored_indexes()
    }

    pub fn path_inputs(&self) -> Option<&PathInputs> {
        self.path.as_deref()
    }

    /// Deployment version of the computation that materializes this output.
    pub fn version(&self) -> u16 {
        self.version
    }

    /// Names this output in every refusal it makes.
    #[must_use]
    pub fn labelled(mut self, label: ProducerLabel) -> Self {
        self.label = label;
        self
    }

    /// Open the declared refusal only when the author is disclosed.
    #[must_use]
    pub fn with_refusal_text(mut self, say: fn(&super::Refusal) -> Option<String>) -> Self {
        self.say = Some(say);
        self
    }

    /// This index projection could not read its fields. It names no row.
    pub(crate) fn unindexed(&self) -> Error {
        Error::IndexSource {
            index: self.label.producer,
        }
    }

    /// `fault` of this output for `subject`, to a reader it is disclosed to.
    pub(crate) fn failed(&self, subject: EntityId, fault: Fault, reader_bound: bool) -> Error {
        let label = self.label;
        match fault {
            Fault::Stopped(stop) => Error::Exec(stop),
            Fault::Store(fault) => Arc::unwrap_or_clone(fault).into(),
            Fault::ReachIncomplete(reach, limit) => Error::ReachIncomplete { reach, limit },
            Fault::Undisclosed => Error::ReleaseUnavailable,
            Fault::Defect(defect) => Error::ProducerDefect {
                label,
                subject,
                defect,
            },
            Fault::Refused(refusal) => Error::ProducerRefused(Box::new(RefusedProducer {
                label,
                version: self.version,
                subject,
                shown: self
                    .say
                    .filter(|_| reader_bound)
                    .and_then(|say| say(&refusal)),
                refusal,
            })),
        }
    }

    /// Changing this version makes previously settled outputs incompatible.
    #[must_use]
    pub fn with_version(mut self, version: u16) -> Self {
        self.version = version;
        self
    }

    #[must_use]
    pub fn emission_key(
        mut self,
        (table, name): (TableId, &'static str),
        fingerprint: worth_value::TypeFingerprint,
        digest: Option<SchemaAspectId>,
        owner_life: bool,
    ) -> Self {
        self.keys.push(EmissionKey {
            table,
            name,
            fingerprint,
            digest,
            owner_life,
        });
        self.keys.sort_by_key(|key| key.table);
        self
    }

    #[must_use]
    pub fn targets(mut self, table: TableId) -> Self {
        self.targets.insert(table);
        self
    }

    #[must_use]
    pub fn reference_field(mut self, kind: u32, field: &'static str) -> Self {
        self.reference_fields.insert(kind, field);
        self
    }

    pub fn bind_emission_keys(&self, mut hash: worth_id::Derivation) -> worth_id::Derivation {
        if let Some(g) = &self.occupancy {
            hash = hash
                .fixed(b"group-v1")
                .framed(g.name.as_bytes())
                .fixed(&g.row.get().to_le_bytes())
                .fixed(&g.via.get().to_le_bytes());
            if let Some(c) = &g.components {
                hash = hash.fixed(b"components-v1");
                let optional = |h: worth_id::Derivation, field: Option<SchemaAspectId>| match field
                {
                    None => h.fixed(&[0]),
                    Some(id) => h.fixed(&[1]).fixed(&id.get().to_le_bytes()),
                };
                hash = optional(hash, c.prescribed).u64(worth_id::usize_to_u64(c.relations.len()));
                for relation in &c.relations {
                    hash = hash.fixed(&relation.to_le_bytes());
                }
                hash = hash.u64(worth_id::usize_to_u64(c.links.len()));
                for (table, link) in &c.links {
                    hash = hash.fixed(&table.get().to_le_bytes());
                    for field in [link.via, link.from, link.to] {
                        hash = hash.fixed(&field.get().to_le_bytes());
                    }
                    hash = optional(hash, link.participates);
                }
            }
            for field in &g.fields {
                hash = hash.fixed(&field.get().to_le_bytes());
            }
        }
        hash = hash.u64(worth_id::usize_to_u64(self.keys.len()));
        for k in &self.keys {
            let key = k.fingerprint;
            hash = hash
                .fixed(&k.table.get().to_le_bytes())
                .framed(key.namespace().as_bytes())
                .fixed(&key.version().to_le_bytes())
                .u64(key.schema_digest())
                .fixed(&[u8::from(k.digest.is_some()), u8::from(k.owner_life)]);
        }
        if self.references() && !self.links.is_empty() {
            hash = hash.framed(b"keyed-edge-associations-v1");
        }
        hash = hash.u64(worth_id::usize_to_u64(self.targets.len()));
        for t in &self.targets {
            hash = hash.fixed(&t.get().to_le_bytes());
        }
        hash
    }

    pub(crate) fn references(&self) -> bool {
        !self.targets.is_empty() || self.keys.iter().any(|k| k.digest.is_some())
    }

    pub fn emission_tables(&self) -> &[TableId] {
        &self.emits
    }
    pub fn emission_links(&self) -> &[u32] {
        &self.links
    }
    pub fn order(&self) -> Order {
        self.order
    }

    /// An output of `output`'s table computed from fixed `inputs` of the
    /// same entity, absent ones `None`, in declared order.
    pub fn new(
        output: SchemaAspectId,
        inputs: &[SchemaAspectId],
        producer: impl Fn(EntityId, &[Option<&[Value]>]) -> Result<DerivedOutput, Unproduced>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        let observed = inputs
            .iter()
            .map(|&id| (Observed::Aspect(id), Reach::Settled))
            .collect();
        let inputs = inputs.to_vec();
        let fixed: Fixed = Arc::new(producer);
        let producer = fixed.clone();
        let mut decl = Self::tracked(output, move |reads, entity| {
            let fields = inputs
                .iter()
                .map(|aspect| reads.get(entity, *aspect))
                .collect::<Result<Vec<_>, _>>()?;
            let views: Vec<Option<&[Value]>> = fields.iter().map(|cell| cell.as_deref()).collect();
            producer(entity, &views)
        });
        decl.fixed = Some(fixed);
        decl.observations = observed;
        decl
    }

    /// An output of `output`'s table computed by `producer`, which reads
    /// whatever it needs — other aspects, other entities through pointer
    /// fields, whole clusters, other derived outputs — through the tracked
    /// [`DerivedReads`]. Only what it read re-evaluates it.
    pub fn tracked(
        output: SchemaAspectId,
        producer: impl for<'r, 'g> Fn(&mut DerivedReads<'r, 'g>, EntityId) -> Result<DerivedOutput, Unproduced>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            output,
            label: ProducerLabel::default(),
            say: None,
            version: 1,
            producer: Arc::new(producer),
            occupancy: None,
            child_producer: None,
            on_child_settled: None,
            on_retract: None,
            fixed: None,
            order: Order::Unranked,
            observations: BTreeSet::new(),
            departing: false,
            formula: None,
            group: 0,
            level: 0,
            emits: Vec::new(),
            keys: Vec::new(),
            targets: BTreeSet::new(),
            reference_fields: std::collections::BTreeMap::new(),
            links: Vec::new(),
            linked_inputs: Vec::new(),
            witnessed: false,
            path: None,
            pairs: None,
            partitions: Vec::new(),
            indexed: 0,
            footprint: None,
            folds: None,
        }
    }

    #[must_use]
    pub fn emits(mut self, table: TableId) -> Self {
        self.emits.push(table);
        self
    }
    #[must_use]
    pub fn reads_indexes(mut self) -> Self {
        self.indexed = 2;
        self
    }
    #[must_use]
    pub fn reads_authored_indexes(mut self) -> Self {
        self.indexed = 1;
        self
    }
    #[must_use]
    pub fn disclosed_emission(mut self, table: TableId, reference: SchemaAspectId) -> Self {
        self.partitions.push((table, reference));
        self
    }
    #[must_use]
    pub fn emits_link(mut self, kind: u32) -> Self {
        self.links.push(kind);
        self
    }
    #[must_use]
    pub fn witnessed_rows(mut self) -> Self {
        self.witnessed = true;
        self
    }
    pub fn keyed(&self) -> bool {
        !self.emits.is_empty() || !self.links.is_empty()
    }
    pub fn output(&self) -> SchemaAspectId {
        self.output
    }
}

/// Each derived declaration with its number, the `u32` a target names it by.
pub fn decl_numbers<T>(decls: &[T]) -> impl Iterator<Item = (u32, &T)> {
    (0..=u32::MAX).zip(decls)
}

impl Schema {
    /// The relations some released fold settles along.
    pub(crate) fn folded_relations(&self) -> BTreeSet<u32> {
        self.derived().iter().filter_map(|d| d.folds).collect()
    }

    pub(crate) fn numbered(&self, decl: u32) -> Result<&DerivedDecl, Error> {
        (self.derived().get(worth_id::u32_to_usize(decl)))
            .ok_or(Error::Schema("a derived target names no declaration"))
    }

    pub(crate) fn produces(&self, aspect: SchemaAspectId) -> bool {
        self.0.derived_by_output.contains_key(&aspect)
    }

    pub(crate) fn has_derived_for_table(&self, table: TableId) -> bool {
        self.0.derived_by_table.contains_key(&table)
    }

    /// Whether an action supplies this table’s witness lists.
    pub fn authored_witnesses(&self, table: TableId) -> bool {
        self.0.authored_witnesses.contains_key(&table)
    }

    pub(crate) fn answer_subject(&self, table: TableId) -> Option<SchemaAspectId> {
        self.0.authored_witnesses.get(&table).copied().flatten()
    }

    pub fn has_authored_witnesses(&self) -> bool {
        !self.0.authored_witnesses.is_empty()
    }

    /// Whether the rows of `table` are disclosed by their witnesses.
    pub(crate) fn witnessed(&self, table: TableId) -> bool {
        let output = self.emitter(table);
        self.authored_witnesses(table)
            || output.is_some_and(|output| self.producer(output).is_some_and(|(_, d)| d.witnessed))
    }

    /// Whether `decl` settles rows across owners. What that takes tells of
    /// rows the writer may not see, so no receipt counts it.
    pub(crate) fn settles_witnessed(&self, decl: u32) -> bool {
        self.numbered(decl).is_ok_and(|decl| decl.witnessed)
    }

    /// Whether any row can be disclosed by its witnesses.
    pub(crate) fn has_witnessed_rows(&self) -> bool {
        self.has_authored_witnesses() || self.derived().iter().any(|decl| decl.witnessed)
    }

    pub(crate) fn rank_field(&self, table: TableId) -> Option<SchemaAspectId> {
        self.0.ranks.get(&table).copied()
    }

    /// A fresh birth can supply key life only in an authored part of a
    /// class with typed emissions. Leave all other identity spaces alone.
    pub(crate) fn key_origin_table(&self, table: TableId) -> bool {
        !self.0.key_owners.is_empty()
            && !self.emitted(table)
            && self
                .classes()
                .class_of(table)
                .is_some_and(|owner| self.0.key_owners.contains(&owner))
    }

    pub(crate) fn address(&self, table: TableId) -> Option<&EmissionKey> {
        self.producer(self.emitter(table)?)?
            .1
            .keys
            .iter()
            .find(|key| key.table == table && key.digest.is_some())
    }

    pub(crate) fn emitter(&self, table: TableId) -> Option<SchemaAspectId> {
        self.0.emitted.get(&table).copied()
    }

    pub(crate) fn staged_indexes(&self) -> bool {
        !self.derived().is_empty()
    }

    pub fn emitted_link(&self, kind: u32) -> bool {
        self.link_emitter(kind).is_some()
    }

    pub(crate) fn link_emitter(&self, kind: u32) -> Option<SchemaAspectId> {
        self.0.emitted_links.get(&kind).copied()
    }

    /// The adjacency owned by one writer invocation. A local endpoint
    /// takes precedence over the subject, with the source breaking ties.
    pub(crate) fn link_anchor(
        &self,
        relation: &RelationDecl,
        writer: SchemaAspectId,
    ) -> Result<(TableId, bool), Error> {
        let (from, to) = (relation.from(), relation.to());
        let out = self.emitter(from) == Some(writer)
            || (self.emitter(to) != Some(writer) && self.aspect(writer)?.table() == from);
        Ok((if out { from } else { to }, out))
    }

    pub fn emitted(&self, table: TableId) -> bool {
        self.emitter(table).is_some()
    }

    /// Only the child bundle and its placement are written exclusively
    /// by settlement. An authored edge still needs both endpoints.
    pub fn emitted_row(&self, key: &crate::rows::RowKey) -> bool {
        crate::rows::Edge::from_row(key).is_some_and(|e| self.emitted_link(e.kind))
            || (key.bundled() || *key == crate::rows::directory_key(key.entity()))
                && self.emitted(key.entity().table())
    }

    pub fn admission_keys(
        &self,
        rows: &crate::rows::Draft,
    ) -> Result<Vec<crate::rows::RowKey>, Error> {
        let mut keys = Vec::new();
        for (key, authored) in rows.attempts() {
            if self.needs_admission(&key, authored)? {
                keys.push(key);
            }
        }
        Ok(keys)
    }

    pub fn needs_admission(
        &self,
        key: &crate::rows::RowKey,
        authored: bool,
    ) -> Result<bool, Error> {
        use crate::rows::{ClusterSpec, RowMergeMode, SystemCluster};
        if key.cluster() == SystemCluster::Witnesses.id()
            || key.cluster() == SystemCluster::IsolatedRefs.id()
            || key.cluster() == SystemCluster::Noncanonical.id()
            || key.cluster() == SystemCluster::RankValidity.id()
        {
            return Ok(false);
        }
        if !authored
            && self.authored_witnesses(key.entity().table())
            && (key.bundled() || *key == crate::rows::directory_key(key.entity()))
        {
            return Ok(false);
        }
        if authored {
            return Ok(true);
        }
        Ok(ClusterSpec::of(key)?.merge != RowMergeMode::Rebuild
            && !self.emitted_row(key)
            && !(key.bundled() && self.produces(key.aspect())))
    }

    pub fn require_authored(&self, table: TableId) -> Result<(), Error> {
        if self.emitted(table) {
            return Err(Error::Schema("only the producer may write an emitted row"));
        }
        Ok(())
    }
}
