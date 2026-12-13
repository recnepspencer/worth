//! The rank projection is private to the graph source. Its keys sort by
//! owner cluster, root table and authored position. The output aspect
//! never participates in selecting a prefix.

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use super::{DerivedReads, Unproduced};
use crate::rows::{aspect_key, DirectoryRow, RowKey, Scope};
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
        let mut derived = Self::tracked(aspect.id(), move |reads, id| {
            authored_rank(reads.get(id, field)?.as_deref())?;
            Ok(DerivedOutput::Inline(vec![Value::Entity(id)]))
        });
        derived.order = Order::Index(field);
        (aspect, derived)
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

const OUT_OF_ORDER: &str = "a ranked producer read outside its strict predecessor order";

pub(super) struct Position {
    field: SchemaAspectId,
    rank: u64,
    stage: u16,
}

fn authored_rank(cell: Option<&[Value]>) -> Result<u64, Unproduced> {
    match cell {
        Some([Value::UInt(rank)]) => Ok(*rank),
        _ => Err(Unproduced::refused("missing or invalid authored rank")),
    }
}

impl DerivedReads<'_, '_> {
    pub(super) fn run(&mut self, decl: &DerivedDecl) -> Result<DerivedOutput, Unproduced> {
        if let Order::Ranked { field, stage, .. } = decl.order {
            let rank = authored_rank(self.get(self.subject, field)?.as_deref())?;
            self.position = Some(Position { field, rank, stage });
        }
        if !decl.emits.is_empty() {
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
        if let Some(position) = &self.position {
            return Ok(Some(position.rank));
        }
        if !self.schema.emitted(self.subject.table()) {
            return Ok(None);
        }
        self.tracked(&crate::rows::source_record(self.subject))?
            .as_deref()
            .map(crate::rows::EmissionSource::decode)
            .transpose()
            .map(|rank| rank.and_then(|source| source.rank).map(|r| r.rank))
            .map_err(|_| Unproduced::refused("invalid inherited rank"))
    }

    /// Read the strict prefix, including gaps before, between and after
    /// the returned subjects. Rank zero has no possible predecessor.
    pub fn earlier(&mut self) -> Result<Vec<EntityId>, Unproduced> {
        let Some(Position { field, rank, .. }) = self.position else {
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
        let key = |at| RowKey::rank_key(cluster, self.subject.table(), field, at);
        let mut ids = Vec::new();
        let count = self.scan_keys(&(key(0)..=key(last)), |_, row| {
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
        let Some(position) = &self.position else {
            return Ok(());
        };
        let same_table = id.table() == self.subject.table();
        if output.is_none() && (!same_table || id == self.subject) {
            return Ok(());
        }
        let limit = (position.rank, Some(position.stage));
        let stage = output.and_then(|key| self.schema.stage(key));
        if same_table && (output.is_none() || stage.is_some()) {
            let rank = if id == self.subject {
                position.rank
            } else {
                // The stage already admitted the rank field on this table.
                let key = aspect_key(place, id, position.field);
                authored_rank(self.tracked(&key)?.as_deref())?
            };
            if (rank, stage) < limit {
                return Ok(());
            }
        }
        // A callback cannot turn an illegal dependency into a default by
        // catching the refusal.
        self.forward_read = true;
        Err(Unproduced::refused(OUT_OF_ORDER))
    }
}
