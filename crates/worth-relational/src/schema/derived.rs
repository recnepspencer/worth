//! Required derived outputs: pure producers whose results are materialized as
//! rows (inline fields or a blob reference) in the same visible revision as
//! the inputs they were computed from. Every entity of the output aspect's
//! table has one output per declaration, kept current by the branch's
//! long-lived dependency graph.

use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use super::{AspectDecl, Catalog, DerivedReads, Schema, Unproduced};
use crate::Error;

/// What a producer returns.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DerivedOutput {
    /// Stored as the output aspect's fields.
    Inline(Vec<Value>),
    /// Stored in the home's blob store; the output aspect holds one `Blob` field.
    Blob(Vec<u8>),
    /// No row: the output aspect is removed (a projection whose inputs are
    /// incomplete).
    Absent,
}

/// A pure producer: what it reads through [`DerivedReads`] is exactly what
/// its output depends on, wherever the reads lead.
pub type Producer = Arc<
    dyn Fn(&mut DerivedReads<'_, '_>, EntityId) -> Result<DerivedOutput, Unproduced> + Send + Sync,
>;

type Fixed =
    Arc<dyn Fn(EntityId, &[Option<&[Value]>]) -> Result<DerivedOutput, String> + Send + Sync>;

/// Ordering is schema data, shared by evaluation and checkpoint admission.
#[derive(Clone, Copy)]
pub enum Order {
    Unranked,
    Index(SchemaAspectId),
    Ranked {
        field: SchemaAspectId,
        owner: SchemaAspectId,
        stage: u16,
    },
}

/// One tier-one materialized output.
#[derive(Clone)]
pub struct DerivedDecl {
    pub(crate) output: SchemaAspectId,
    pub(crate) producer: Producer,
    pub(crate) fixed: Option<Fixed>,
    pub(crate) order: Order,
    pub(crate) emits: Vec<TableId>,
    pub(crate) links: Vec<u32>,
    pub(crate) disclose: bool,
}

impl DerivedDecl {
    pub fn emission_tables(&self) -> &[TableId] {
        &self.emits
    }
    pub fn emission_links(&self) -> &[u32] {
        &self.links
    }
    pub fn discloses_emissions(&self) -> bool {
        self.disclose
    }
    pub fn order(&self) -> Order {
        self.order
    }

    /// An output of `output`'s table computed from fixed `inputs` of the
    /// same entity, absent ones `None`, in declared order.
    pub fn new(
        output: SchemaAspectId,
        inputs: &[SchemaAspectId],
        producer: impl Fn(EntityId, &[Option<&[Value]>]) -> Result<DerivedOutput, String>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        let inputs = inputs.to_vec();
        let fixed: Fixed = Arc::new(producer);
        let producer = fixed.clone();
        let mut decl = Self::tracked(output, move |reads, entity| {
            let fields = inputs
                .iter()
                .map(|aspect| reads.get(entity, *aspect))
                .collect::<Result<Vec<_>, _>>()?;
            let views: Vec<Option<&[Value]>> = fields.iter().map(|cell| cell.as_deref()).collect();
            producer(entity, &views).map_err(Unproduced::refused)
        });
        decl.fixed = Some(fixed);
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
            producer: Arc::new(producer),
            fixed: None,
            order: Order::Unranked,
            emits: Vec::new(),
            links: Vec::new(),
            disclose: false,
        }
    }

    /// Owns the complete keyed set of this table for each subject.
    #[must_use]
    pub fn emits(mut self, table: TableId) -> Self {
        self.emits.push(table);
        self
    }

    #[must_use]
    pub fn emits_link(mut self, kind: u32) -> Self {
        self.links.push(kind);
        self
    }

    /// Give an otherwise unclassed subject its own disclosure partition.
    /// Raw writers may instead retain independent, scope-visible rows.
    #[must_use]
    pub fn disclose_emissions(mut self) -> Self {
        self.disclose = true;
        self
    }

    pub fn keyed(&self) -> bool {
        !self.emits.is_empty() || !self.links.is_empty()
    }

    pub fn output(&self) -> SchemaAspectId {
        self.output
    }
}

/// Validate the entire order before a home can declare even its first row.
pub(super) fn validate_orders<'c>(
    catalog: &'c Catalog,
    aspect: &impl Fn(&SchemaAspectId) -> Result<&'c AspectDecl, Error>,
) -> Result<(), Error> {
    let mut indexes = std::collections::BTreeMap::new();
    let authored = |field, table| {
        catalog
            .aspects
            .get(&field)
            .is_some_and(|a| a.table() == table && a.width() == 1)
            && !catalog.derived.iter().any(|d| d.output == field)
    };
    for decl in &catalog.derived {
        if let Order::Index(field) = decl.order {
            let aspect = aspect(&decl.output)?;
            let table = aspect.table();
            if catalog.classes.child(table).is_none()
                || !authored(field, table)
                || *aspect.index_sources != [field]
            {
                return Err(Error::Schema(
                    "rank requires an authored field on an owned table",
                ));
            }
            if indexes.insert(table, field).is_some() {
                return Err(Error::Schema("one rank index per subject table"));
            }
        }
    }
    let mut owners = std::collections::BTreeMap::new();
    for decl in &catalog.derived {
        if let Order::Ranked { field, owner, .. } = decl.order {
            let table = aspect(&decl.output)?.table();
            if indexes.get(&table) != Some(&field)
                || !authored(owner, table)
                || owners
                    .insert(table, owner)
                    .is_some_and(|prior| prior != owner)
            {
                return Err(Error::Schema(
                    "ranked outputs require one shared index and owner",
                ));
            }
        }
    }
    Ok(())
}

impl Schema {
    pub(super) fn stage(&self, output: SchemaAspectId) -> Option<u16> {
        self.0.stages.get(&output).copied()
    }
}

/// A table has one parent writer, so following parents must end at an
/// authored root. Reject cycles before any callback can mint a subject.
pub(super) fn bind_emissions(catalog: &mut Catalog) -> Result<(), Error> {
    let mut parents = std::collections::BTreeMap::new();
    let mut roots = std::collections::BTreeSet::new();
    for decl in &catalog.derived {
        for &kind in &decl.links {
            let r = catalog
                .relations
                .get(&kind)
                .ok_or(Error::UnknownRelation(kind))?;
            if r.owned
                || r.identified.is_some()
                || r.on_delete == worth_value::DeleteRule::Cascade
                || catalog.emitted_links.insert(kind, decl.output).is_some()
            {
                return Err(Error::Schema(
                    "a producer exclusively owns anonymous non-cascading links",
                ));
            }
        }
        if decl.keyed()
            && catalog
                .aspects
                .get(&decl.output)
                .ok_or(Error::UnknownAspect(decl.output))?
                .policies()
                .iter()
                .any(|p| *p != worth_authz::FieldPolicy::Open)
        {
            return Err(Error::Schema("emitted row existence requires open inputs"));
        }
        for &table in &decl.emits {
            let output = catalog
                .aspects
                .get(&decl.output)
                .ok_or(Error::UnknownAspect(decl.output))?;
            if !catalog.tables.contains(&table) {
                return Err(Error::UnknownTable(table));
            }
            if catalog.emitted.insert(table, decl.output).is_some() {
                return Err(Error::Schema("two writers emit the same table"));
            }
            if catalog.principal == Some(table)
                || catalog.classes.class_of(table).is_some()
                || catalog.relations.values().any(|r| {
                    (r.owned && r.to == table)
                        || r.identified
                            .and_then(|id| catalog.aspects.get(&id))
                            .is_some_and(|a| a.table() == table)
                        || (r.from == table && r.on_delete == worth_value::DeleteRule::Cascade)
                })
            {
                return Err(Error::Schema(
                    "emitted rows require exclusive producer ownership",
                ));
            }
            if decl.disclose {
                roots.insert(output.table());
            }
            parents.insert(table, output.table());
        }
    }
    for (table, &output) in &catalog.emitted {
        let mut next = table;
        for _ in 0..=parents.len() {
            let Some(parent) = parents.get(next) else {
                break;
            };
            if parent == table {
                return Err(Error::Schema("producer subject cycle"));
            }
            next = parent;
        }
        // One inherited edge goes directly to the authored class owner,
        // even through several levels of emitted subjects.
        let Some(owner) = catalog
            .classes
            .class_of(*next)
            .or_else(|| roots.get(next).copied())
        else {
            continue;
        };
        let via = worth_id::name_id("emitted-owner", &table.get().to_string());
        let relation = super::RelationDecl::new(via, *table, owner).laws(&[
            worth_value::GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            worth_value::GraphLaw::SamePartition,
            worth_value::GraphLaw::OnDelete(worth_value::DeleteRule::Cascade),
        ]);
        if catalog.relations.insert(via, relation).is_some()
            || catalog
                .policy
                .inheriting()
                .contains(&worth_authz::RelationKind::new(via))
        {
            return Err(Error::Schema("emitted owner relation collision"));
        }
        Arc::make_mut(&mut catalog.classes).declare(*table, owner, via);
        catalog.policy = std::mem::take(&mut catalog.policy)
            .inherit_through(worth_authz::RelationKind::new(via));
        catalog.emitted_links.insert(via, output);
    }
    Ok(())
}

impl Schema {
    /// Whether rows use their disclosure owner's cluster, including emitted children.
    pub fn in_disclosure_class(&self, table: TableId) -> bool {
        self.classes().class_of(table).is_some()
    }

    pub(crate) fn emitter(&self, table: TableId) -> Option<SchemaAspectId> {
        self.0.emitted.get(&table).copied()
    }

    pub fn disclosure_owner_table(&self, table: TableId) -> bool {
        self.classes().class_of(table) == Some(table)
    }

    pub(crate) fn disclosed_output(&self, table: TableId) -> bool {
        self.emitted(table) && self.classes().child(table).is_some()
    }

    pub fn emitted_link(&self, kind: u32) -> bool {
        self.0.emitted_links.contains_key(&kind)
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

    /// Settlement may also retire names and detach ordinary edges.
    /// Those operations still need holder and endpoint admission.
    pub fn needs_admission(
        &self,
        key: &crate::rows::RowKey,
        authored: bool,
    ) -> Result<bool, Error> {
        use crate::rows::{ClusterSpec, RowMergeMode};
        if authored {
            return Ok(true);
        }
        Ok(ClusterSpec::of(key)?.merge != RowMergeMode::Rebuild
            && !self.emitted_row(key)
            && !(key.bundled() && self.derived().iter().any(|d| d.output == key.aspect())))
    }

    /// Check action ownership before preparing even a no-op field edit.
    pub fn require_authored(&self, table: TableId) -> Result<(), Error> {
        if self.emitted(table) {
            return Err(Error::Schema("only the producer may write an emitted row"));
        }
        Ok(())
    }
}
