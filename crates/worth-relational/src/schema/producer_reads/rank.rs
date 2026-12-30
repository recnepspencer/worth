//! Graph-private prefixes sort by owner cluster, root table and position.
mod point;
mod predecessor;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use super::{DerivedReads, ProbeRows, Unproduced};
use crate::rows::{RowKey, Scope};

use crate::schema::{AspectDecl, DerivedDecl, DerivedOutput, IndexDecl, IndexQuery, Order};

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
        let key = worth_id::name_id("inherited-rank", &table.get().to_string());
        Self::posting(
            AspectDecl::field(
                SchemaAspectId::new(key),
                table,
                worth_authz::FieldPolicy::Open,
            ),
            field,
        )
    }

    fn posting(aspect: AspectDecl, field: SchemaAspectId) -> (AspectDecl, Self) {
        let mut index = Self::tracked(aspect.id(), move |reads, id| {
            reads.subject_rank(field)?;
            Ok(DerivedOutput::Inline(vec![Value::Entity(id)]))
        });
        index.order = Order::Index(field);
        (aspect, index)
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
const MIXED_GRID: &str = "a producer probed a grid in another box encoding";

#[derive(Clone, Copy)]
pub(super) struct Position {
    rank: u64,
    level: u16,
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
                .map(|r| r.rank)
                .ok_or_else(|| Unproduced::refused("missing inherited rank"))
        } else {
            let root = self.authored_root(self.subject)?;
            authored_rank(self.get(root, field)?.as_deref())
        }
    }

    pub(super) fn run(
        &mut self,
        decl: &DerivedDecl,
        child: Option<(&[u8], &[u8])>,
    ) -> Result<DerivedOutput, Unproduced> {
        if let Some((key, payload)) = child {
            return match &decl.child_producer {
                Some(run) => run(self, self.subject, key, payload),
                None => Err(Unproduced::refused("missing child producer")),
            };
        }
        if let Order::Ranked { field, .. } = decl.order {
            let rank = self.subject_rank(field)?;
            self.position = Some(Position {
                rank,
                level: decl.level,
            });
            // Probes depend on the declared prerequisite too.
            if let Some((source, _)) = decl.footprint_binding() {
                let root = self.reader_root()?;
                self.produced(root, source)?;
            }
        }
        if decl.keyed() {
            // Propagate scope and rank moves even through constant writers.
            self.placement(self.subject)?;
            self.rank()?;
        }
        (decl.producer)(self, self.subject)
    }

    /// The writer's authored position, inherited through emitted subjects.
    pub fn rank(&mut self) -> Result<Option<u64>, Unproduced> {
        if let Some(Position { rank, .. }) = self.position {
            return Ok(Some(rank));
        }
        if !self.schema.emitted(self.subject.table()) {
            return Ok(None);
        }
        Ok(self.inherited_rank(self.subject)?.map(|r| r.rank))
    }

    pub(crate) fn inherited_rank(
        &mut self,
        id: EntityId,
    ) -> Result<Option<crate::rows::RootRank>, Unproduced> {
        self.tracked(&crate::rows::source_record(id))?
            .as_ref()
            .map(crate::rows::EmissionSource::decode)
            .transpose()
            .map(|rank| rank.and_then(|source| source.rank))
            .map_err(|_| Unproduced::refused("invalid inherited rank"))
    }

    pub(super) fn check_scan_order(&mut self, aspect: SchemaAspectId) -> Result<(), Unproduced> {
        let table = self
            .schema
            .aspect(aspect)
            .map_err(|_| Unproduced::refused("unknown aspect"))?
            .table();
        let derived = self.schema.produces(aspect);
        if self.position.is_none()
            || (self
                .schema
                .emitter(table)
                .is_some_and(|w| self.schema.completed_before(w, self.output))
                && (!derived || self.schema.completed_before(aspect, self.output)))
        {
            self.check_range_writer(self.schema.emitter(table))?;
            return self.check_range_writer(derived.then_some(aspect));
        }
        if derived || self.schema.emitted(table) || self.schema.rank_field(table).is_some() {
            self.standing.get_or_insert(OUT_OF_ORDER);
            return Err(Unproduced::refused("use earlier to scan ranked subjects"));
        }
        Ok(())
    }

    /// Latch a refused host lookup even if a producer catches the error.
    pub fn out_of_order(&mut self) -> Unproduced {
        self.refuse_standing(OUT_OF_ORDER)
    }

    /// Refuses the output with `reason` even if the callback catches it.
    pub(crate) fn refuse_standing(&mut self, reason: &'static str) -> Unproduced {
        self.standing.get_or_insert(reason);
        Unproduced::refused(reason)
    }

    fn check_range_writer(&mut self, writer: Option<SchemaAspectId>) -> Result<(), Unproduced> {
        if let Some(output) = writer
            && !self.schema.completed_before(output, self.output)
        {
            return Err(self.out_of_order());
        }
        Ok(())
    }

    fn settled_ranks(
        &mut self,
        writer: SchemaAspectId,
        earlier: bool,
    ) -> Result<Option<u64>, Unproduced> {
        let Some(position) = self.position else {
            self.check_range_writer(Some(writer))?;
            return Ok(Some(u64::MAX));
        };
        if !self.schema.same_rank_root(writer, self.output)
            && self.schema.completed_before(writer, self.output)
        {
            return Ok(Some(u64::MAX));
        }
        if let Some(level) = self.schema.ranked_stage(writer) {
            if earlier || level == position.level {
                return Ok(position.rank.checked_sub(1));
            }
            if level < position.level
                && (self.schema.completed_before(writer, self.output)
                    || self
                        .schema
                        .producer(writer)
                        .zip(self.schema.producer(self.output))
                        .is_some_and(|((_, a), (_, b))| a.group == b.group))
            {
                return Ok(Some(position.rank));
            }
        }
        self.check_range_writer(Some(writer))?;
        Ok(Some(u64::MAX))
    }

    /// Read a declared index inside the output's disclosure partition.
    /// Reject an illegal stage even on a withheld root or a caught error.
    pub fn probe_owned(
        &mut self,
        owner: EntityId,
        aspect: SchemaAspectId,
        query: IndexQuery,
    ) -> Result<Vec<EntityId>, Unproduced> {
        let mut ids = Vec::new();
        self.read_partition(owner, aspect, query, ProbeRows::All(&mut ids, None), false)?;
        Ok(ids)
    }

    /// Read only strictly earlier ranks, including later stages on them.
    /// A new earlier posting can invalidate a speculative empty answer.
    pub fn probe_earlier(
        &mut self,
        owner: EntityId,
        aspect: SchemaAspectId,
        query: IndexQuery,
    ) -> Result<Vec<EntityId>, Unproduced> {
        let mut ids = Vec::new();
        self.read_partition(owner, aspect, query, ProbeRows::All(&mut ids, None), true)?;
        Ok(ids)
    }

    /// The lowest visible ID at the nearest key, or no row in the gap.
    pub fn probe_owned_first(
        &mut self,
        owner: EntityId,
        aspect: SchemaAspectId,
        query: IndexQuery,
    ) -> Result<Option<EntityId>, Unproduced> {
        if !matches!(query, IndexQuery::Neighbor { .. }) {
            return Err(Unproduced::refused(
                "expected an ordered predecessor or successor",
            ));
        }
        let mut first = None;
        self.read_partition(owner, aspect, query, ProbeRows::First(&mut first), false)?;
        Ok(first)
    }

    fn read_partition(
        &mut self,
        owner: EntityId,
        aspect: SchemaAspectId,
        query: IndexQuery,
        rows: ProbeRows<'_>,
        earlier: bool,
    ) -> Result<(), Unproduced> {
        self.admit_fields(aspect)?;
        let index = self
            .schema
            .aspect(aspect)
            .map_err(|_| Unproduced::refused("unknown index"))?;
        let table = index.table();
        if matches!(rows, ProbeRows::All(_, Some(_))) && !self.schema.emitted(table) {
            return Err(Unproduced::refused("expected an index on emitted rows"));
        }
        if let Some(rank) = self.schema.rank_field(table) {
            self.admit_fields(rank)?;
        }
        let Some(class) = self.schema.classes().child(table) else {
            return Err(Unproduced::refused("probe requires a disclosure partition"));
        };
        let partition = self.schema.index_owner(aspect);
        if class.owner != owner.table() || partition.is_none() || partition != class.reference {
            return Err(Unproduced::refused("incorrect index partition"));
        }
        let mut indexes = self.schema.indexes().iter();
        if !indexes.any(|decl| match (decl, &query) {
            (IndexDecl::Multikey { .. }, IndexQuery::Exact(_) | IndexQuery::Range(..)) => {
                decl.aspect() == aspect && self.schema.emitted(table)
            }
            (IndexDecl::Interval { .. }, IndexQuery::Stab(_))
            | (IndexDecl::Spatial { .. }, IndexQuery::Overlap(..))
            | (IndexDecl::Ordered { .. }, IndexQuery::Neighbor { .. }) => decl.aspect() == aspect,
            (..) => false,
        }) {
            return Err(Unproduced::refused("probe requires its index"));
        }
        let mut limit = match self.position {
            Some(Position { .. })
                if !earlier
                    && self.schema.emitter(table).is_some_and(|writer| {
                        self.schema.completed_before(writer, self.output)
                            && !self.schema.same_rank_root(writer, self.output)
                    }) =>
            {
                Some(u64::MAX)
            }
            Some(Position { rank, .. }) => rank.checked_sub(u64::from(earlier)),
            None if earlier => return Err(self.out_of_order()),
            None => Some(u64::MAX),
        };
        // A physical key may itself be a settled scalar, or a fixed
        // projection over several such outputs. Each bounds the prefix.
        let sources = index.index_sources();
        let watched = if sources.is_empty() {
            std::slice::from_ref(&aspect)
        } else {
            sources
        };
        for &output in watched {
            let Some((_, input)) = self.schema.producer(output) else {
                continue;
            };
            match input.order {
                Order::Ranked { .. } => {
                    limit = limit.min(self.settled_ranks(input.output, earlier)?)
                }
                Order::Unranked if input.fixed.is_some() => {}
                Order::Unranked | Order::Index(_) => self.check_range_writer(Some(output))?,
            }
        }
        if let Some(writer) = self.schema.emitter(table) {
            limit = limit.min(self.settled_ranks(writer, earlier)?);
        }
        // Same-level probes are inherently strict. An ordinary probe over a
        // lower level may include this rank and cannot use a strict declaration.
        if let (Some(position), Some(last)) = (self.position, limit)
            && last >= position.rank
            && self
                .schema
                .producer(self.output)
                .is_some_and(|(_, d)| d.strict(crate::Observed::Index(aspect)))
        {
            return Err(self.out_of_order());
        }
        let disclosed = self.subject_discloser()? == Some(owner);
        let probe = self
            .probe
            .as_mut()
            .ok_or_else(|| Unproduced::refused("index outside settlement"))?;
        // No rank precedes the first, so its own stage shows it nothing.
        let (true, Some(limit)) = (disclosed, limit) else {
            return Ok(());
        };
        match probe(Some(owner), aspect, query, limit, rows) {
            // Found or empty, the answer rests on the whole region.
            Ok(region) => {
                let read = self.reads.region(self.source, region);
                self.record(read)
            }
            Err(crate::Error::Store(e)) => Err(self.unavailable(e)),
            Err(crate::Error::Ptree(worth_ptree::Error::MixedEncoding)) => {
                Err(self.refuse_standing(MIXED_GRID))
            }
            Err(error) => {
                self.standing.get_or_insert(OUT_OF_ORDER);
                Err(Unproduced::refused(error.to_string()))
            }
        }
    }
}
