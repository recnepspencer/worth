//! The rank projection is private to the graph source. Its keys sort by
//! owner cluster, root table and authored position. The output aspect
//! never participates in selecting a prefix.

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use super::{DerivedReads, Unproduced};
use crate::rows::{aspect_key, DirectoryRow, RowKey, Scope, SystemCluster};
use crate::schema::{AspectDecl, DerivedDecl, DerivedOutput, Order};

fn projection(field: SchemaAspectId) -> SchemaAspectId {
    let digest = worth_id::derive(
        worth_id::Domain::Aspect,
        &[b"rank", &field.get().to_le_bytes()],
    );
    let [a, b, c, d, ..] = digest;
    SchemaAspectId::new(u32::from_le_bytes([a, b, c, d]).max(1))
}

impl DerivedDecl {
    /// One graph-only projection per ranked table. Its produced key is
    /// bound from the authored row at declaration, before any output runs.
    pub fn rank_index(
        table: TableId,
        field: SchemaAspectId,
        policy: worth_authz::FieldPolicy,
    ) -> (AspectDecl, Self) {
        let aspect = AspectDecl::field(projection(field), table, policy)
            .projected_from(Box::new([field]), None);
        Self::posting(aspect, field)
    }

    pub(crate) fn inherited_index(table: TableId, field: SchemaAspectId) -> (AspectDecl, Self) {
        let aspect = AspectDecl::field(
            SchemaAspectId::new(worth_id::name_id(
                "inherited-rank",
                &table.get().to_string(),
            )),
            table,
            worth_authz::FieldPolicy::Open,
        );
        Self::posting(aspect, field)
    }

    fn posting(aspect: AspectDecl, field: SchemaAspectId) -> (AspectDecl, Self) {
        let mut index = Self::tracked(aspect.id(), move |reads, id| {
            reads.subject_rank(field)?;
            Ok(DerivedOutput::Inline(vec![Value::Entity(id)]))
        });
        index.order = Order::Index(field);
        (aspect, index)
    }

    /// Bind an output to its authored rank, disclosure owner and fixed stage.
    #[must_use]
    pub fn ranked(mut self, field: SchemaAspectId, owner: SchemaAspectId, stage: u16) -> Self {
        self.order = Order::Ranked {
            field,
            owner,
            stage,
        };
        self
    }

    pub(crate) fn rank_input(&self) -> Option<SchemaAspectId> {
        match self.order {
            Order::Index(field) => Some(field),
            Order::Ranked { .. } | Order::Unranked => None,
        }
    }
}

impl RowKey {
    pub(crate) fn rank_key(cluster: u64, table: TableId, field: SchemaAspectId, rank: u64) -> Self {
        Self::new(
            Scope::Volatile,
            cluster,
            EntityId::new(table, rank, 0),
            field,
        )
    }
}

const OUT_OF_ORDER: &str = "a producer read outside its strict predecessor order";

#[derive(Clone, Copy)]
pub(super) enum Position {
    Ranked { rank: u64, stage: u16 },
    Terminal,
}

impl Position {
    fn accepts_stage(self, stage: u16) -> bool {
        match self {
            Self::Ranked { stage: at, .. } => stage < at,
            Self::Terminal => true,
        }
    }
}

fn authored_rank(cell: Option<&[Value]>) -> Result<u64, Unproduced> {
    match cell {
        Some([Value::UInt(rank)]) => Ok(*rank),
        _ => Err(Unproduced::refused("missing or invalid authored rank")),
    }
}

impl DerivedReads<'_, '_> {
    fn subject_rank(&mut self, field: SchemaAspectId) -> Result<u64, Unproduced> {
        if self.schema.emitted(self.subject.table()) {
            self.admit_fields(field)?;
            self.inherited_rank(self.subject)?
                .ok_or_else(|| Unproduced::refused("missing inherited rank"))
        } else {
            authored_rank(self.get(self.subject, field)?.as_deref())
        }
    }

    pub(super) fn run(&mut self, decl: &DerivedDecl) -> Result<DerivedOutput, Unproduced> {
        if let Order::Ranked { field, stage, .. } = decl.order {
            let rank = self.subject_rank(field)?;
            self.position = Some(Position::Ranked { rank, stage });
        } else if decl.terminal {
            self.position = Some(Position::Terminal);
        }
        if decl.keyed() {
            // Even a constant writer must move its children with its scope
            // and pass root reorders on to its descendants.
            self.placement(self.subject)?;
            self.rank()?;
        }
        let result = (decl.producer)(self, self.subject);
        if self.forward_read {
            return Err(Unproduced::refused(OUT_OF_ORDER));
        }
        result
    }

    /// The writer's authored position, inherited through emitted subjects.
    pub fn rank(&mut self) -> Result<Option<u64>, Unproduced> {
        if let Some(Position::Ranked { rank, .. }) = self.position {
            return Ok(Some(rank));
        }
        if !self.schema.emitted(self.subject.table()) {
            return Ok(None);
        }
        self.inherited_rank(self.subject)
    }

    fn inherited_rank(&mut self, id: EntityId) -> Result<Option<u64>, Unproduced> {
        self.tracked(&crate::rows::source_record(id))?
            .as_deref()
            .map(crate::rows::EmissionSource::decode)
            .transpose()
            .map(|rank| rank.and_then(|source| source.rank).map(|r| r.rank))
            .map_err(|_| Unproduced::refused("invalid inherited rank"))
    }

    /// Only the writer's half of the relation identifies a single rank.
    /// Check before scanning so even an empty range depends on its writer.
    pub(crate) fn check_link_order(&mut self, key: &RowKey) -> Result<(), Unproduced> {
        let kind = key.aspect().get();
        let (Some(_), Some(writer)) = (&self.position, self.schema.link_emitter(kind)) else {
            return Ok(());
        };
        let (table, out) = self
            .schema
            .relation(kind)
            .and_then(|relation| self.schema.link_anchor(relation, writer))
            .map_err(|_| Unproduced::refused("invalid emitted link"))?;
        let id = key.entity();
        if id.table() == table
            && (key.cluster() == SystemCluster::RelationOut.id()) == out
            && (self.schema.emitted(table) || self.schema.rank_field(table).is_some())
            && let Some(place) = self.placement(id)?
        {
            return self.check_order(id, place, Some(writer));
        }
        self.check_range_writer(Some(writer))
    }

    pub(super) fn check_scan_order(&mut self, aspect: SchemaAspectId) -> Result<(), Unproduced> {
        let Some(position) = self.position else {
            return Ok(());
        };
        let table = self
            .schema
            .aspect(aspect)
            .map_err(|_| Unproduced::refused("unknown aspect"))?
            .table();
        let derived = self.schema.derived().iter().any(|d| d.output() == aspect);
        if matches!(position, Position::Terminal) {
            self.check_range_writer(self.schema.emitter(table))?;
            return self.check_range_writer(derived.then_some(aspect));
        }
        if derived || self.schema.emitted(table) || self.schema.rank_field(table).is_some() {
            self.forward_read = true;
            return Err(Unproduced::refused("use earlier to scan ranked subjects"));
        }
        Ok(())
    }

    fn check_range_writer(&mut self, writer: Option<SchemaAspectId>) -> Result<(), Unproduced> {
        if let (Some(position), Some(output)) = (&self.position, writer)
            && self
                .schema
                .stage(output)
                .is_none_or(|stage| !position.accepts_stage(stage))
        {
            self.forward_read = true;
            return Err(Unproduced::refused(OUT_OF_ORDER));
        }
        Ok(())
    }

    /// Read a declared index inside the output's disclosure partition.
    /// Reject an illegal stage even on an empty root or a caught error.
    pub fn probe_owned(
        &mut self,
        owner: EntityId,
        aspect: SchemaAspectId,
        query: crate::schema::IndexQuery,
    ) -> Result<Vec<EntityId>, Unproduced> {
        self.admit_fields(aspect)?;
        let index = self
            .schema
            .aspect(aspect)
            .map_err(|_| Unproduced::refused("unknown index"))?;
        let table = index.table();
        if let Some(rank) = self.schema.rank_field(table) {
            self.admit_fields(rank)?;
        }
        let Some(class) = self.schema.classes().child(table) else {
            return Err(Unproduced::refused("probe requires a disclosure partition"));
        };
        if class.owner != owner.table()
            || self.schema.index_owner(aspect).is_none()
            || self.schema.index_owner(aspect) != class.reference
        {
            return Err(Unproduced::refused("incorrect index partition"));
        }
        if self.subject_discloser()? != Some(owner) {
            return Ok(Vec::new());
        }
        // A physical key may itself be a settled scalar, or a fixed
        // projection over several earlier-stage scalar outputs.
        for input in self.schema.derived().iter().filter(|d| {
            (index.index_sources().is_empty() && d.output == aspect)
                || index.index_sources().contains(&d.output)
        }) {
            let accepted = match input.order {
                Order::Ranked { stage, .. } => self.position.is_none_or(|p| p.accepts_stage(stage)),
                Order::Unranked => input.fixed.is_some(),
                Order::Index(_) => false,
            };
            if !accepted {
                self.forward_read = true;
                return Err(Unproduced::refused(OUT_OF_ORDER));
            }
        }
        let writer = self.schema.emitter(table);
        self.check_range_writer(writer)?;
        let limit = if let Some(Position::Ranked { rank, .. }) = self.position {
            rank
        } else {
            // A terminal reduction sees every ranked stage. An unordered
            // writer must not form a cycle via the index it is building.
            if writer.is_some_and(|w| self.schema.stage(w).is_none())
                && self
                    .schema
                    .derived()
                    .iter()
                    .any(|d| d.output == self.output && !d.emits.is_empty())
            {
                self.forward_read = true;
                return Err(Unproduced::refused(OUT_OF_ORDER));
            }
            u64::MAX
        };
        let probe = self
            .probe
            .as_mut()
            .ok_or_else(|| Unproduced::refused("index outside settlement"))?;
        match probe(owner, aspect, query, limit) {
            Ok(ids) => Ok(ids),
            Err(crate::Error::Store(e)) => Err(self.unavailable(std::sync::Arc::new(e))),
            Err(error) => {
                self.forward_read = true;
                Err(Unproduced::refused(error.to_string()))
            }
        }
    }

    /// Read the strict prefix, including gaps before, between and after
    /// the returned subjects. Rank zero has no possible predecessor.
    pub fn earlier(&mut self) -> Result<Vec<EntityId>, Unproduced> {
        let Some(Position::Ranked { rank, .. }) = self.position else {
            return Err(Unproduced::refused("earlier requires a ranked producer"));
        };
        let Some(last) = rank.checked_sub(1) else {
            return Ok(Vec::new());
        };
        let cluster = self
            .placement(self.subject)?
            .ok_or_else(|| Unproduced::refused("missing ranked subject"))?
            .cluster;
        if !self.admit_cluster(cluster)? {
            return Ok(Vec::new());
        }
        let field = self
            .schema
            .rank_field(self.subject.table())
            .ok_or_else(|| Unproduced::refused("missing rank projection"))?;
        self.admit_fields(field)?;
        let key = |at| RowKey::rank_key(cluster, self.subject.table(), field, at);
        let mut ids = Vec::new();
        let count = self.scan_keys(&(key(0)..=*key(last).items_range().end()), |_, row| {
            if let [Value::Entity(id)] = row {
                ids.push(*id);
            }
        })?;
        if worth_id::usize_to_u64(ids.len()) != count {
            return Err(Unproduced::refused("invalid rank projection"));
        }
        Ok(ids)
    }

    /// Called only after disclosure and placement. Authored fields precede
    /// every stage of their root. Auxiliary tables supply ordinary inputs.
    pub(super) fn check_order(
        &mut self,
        id: EntityId,
        place: DirectoryRow,
        output: Option<SchemaAspectId>,
    ) -> Result<(), Unproduced> {
        let (current, stage) = match self.position {
            None => return Ok(()),
            Some(Position::Terminal) => {
                self.check_range_writer(self.schema.emitter(id.table()))?;
                return self.check_range_writer(output);
            }
            Some(Position::Ranked { rank, stage }) => (rank, stage),
        };
        let limit = (current, Some(stage));
        if let Some(writer) = self.schema.emitter(id.table()) {
            // The row itself settles at its writer. An output on that row
            // settles at its own stage, even when it shares the same rank.
            if let Some(stage) = self.schema.stage(output.unwrap_or(writer))
                && let Some(rank) = self.inherited_rank(id)?
                && (rank, Some(stage)) < limit
            {
                return Ok(());
            }
        } else if let Some(field) = self.schema.rank_field(id.table()) {
            self.admit_fields(field)?;
            let stage = output.and_then(|key| self.schema.stage(key));
            if output.is_none() || stage.is_some() {
                let rank = if id == self.subject {
                    current
                } else {
                    authored_rank(self.tracked(&aspect_key(place, id, field))?.as_deref())?
                };
                if (rank, stage) < limit {
                    return Ok(());
                }
            }
        } else if output.is_none() {
            return Ok(());
        }
        // A callback cannot turn an illegal dependency into a default by
        // catching the refusal.
        self.forward_read = true;
        Err(Unproduced::refused(OUT_OF_ORDER))
    }
}
