//! Graph-private prefixes sort by owner cluster, root table and position.
mod point;
mod predecessor;

use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::Value;

use super::{DerivedReads, ProbeRows, Unproduced};
use crate::rows::{RowKey, Scope};
use crate::schema::ranks::Phase;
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
        let aspect = AspectDecl::field(
            SchemaAspectId::new(key),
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
const MIXED_GRID: &str = "a producer probed a grid in another box encoding";

#[derive(Clone, Copy)]
pub(super) enum Position {
    Ranked { rank: u64, stage: u16 },
    Terminal(u16),
}

impl Position {
    fn phase(self) -> Phase {
        match self {
            Self::Ranked { stage, .. } => Phase::Ranked(stage),
            Self::Terminal(stage) => Phase::Terminal(stage),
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
                .map(|r| r.rank)
                .ok_or_else(|| Unproduced::refused("missing inherited rank"))
        } else {
            let root = self.authored_root(self.subject)?;
            authored_rank(self.get(root, field)?.as_deref())
        }
    }

    pub(super) fn run(&mut self, decl: &DerivedDecl) -> Result<DerivedOutput, Unproduced> {
        if let Order::Ranked { field, stage, .. } = decl.order {
            let rank = self.subject_rank(field)?;
            self.position = Some(Position::Ranked { rank, stage });
            // Probes depend on the declared prerequisite too.
            if let Some((source, _)) = decl.footprint_binding() {
                self.produced(self.subject, source)?;
            }
        } else {
            self.position = decl.terminal.map(Position::Terminal);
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
        if let Some(Position::Ranked { rank, .. }) = self.position {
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
        let Some(position) = self.position else {
            return Ok(());
        };
        let table = self
            .schema
            .aspect(aspect)
            .map_err(|_| Unproduced::refused("unknown aspect"))?
            .table();
        let derived = self.schema.produces(aspect);
        if matches!(position, Position::Terminal(_)) {
            self.check_range_writer(self.schema.emitter(table))?;
            return self.check_range_writer(derived.then_some(aspect));
        }
        if derived || self.schema.emitted(table) || self.schema.rank_field(table).is_some() {
            self.standing.get_or_insert(OUT_OF_ORDER);
            return Err(Unproduced::refused("use earlier to scan ranked subjects"));
        }
        Ok(())
    }

    fn out_of_order(&mut self) -> Unproduced {
        self.refuse_standing(OUT_OF_ORDER)
    }

    /// Refuses the output with `reason` even if the callback catches it.
    pub(crate) fn refuse_standing(&mut self, reason: &'static str) -> Unproduced {
        self.standing.get_or_insert(reason);
        Unproduced::refused(reason)
    }

    fn check_range_writer(&mut self, writer: Option<SchemaAspectId>) -> Result<(), Unproduced> {
        if let (Some(position), Some(output)) = (self.position, writer)
            && self.point_phase(output)? >= position.phase()
        {
            return Err(self.out_of_order());
        }
        Ok(())
    }

    /// The last rank of `writer` that a probe may show. Lower ranks of the
    /// reader's own stage have settled. Its siblings may still be running.
    fn settled_ranks(
        &mut self,
        writer: SchemaAspectId,
        earlier: bool,
    ) -> Result<Option<u64>, Unproduced> {
        match (self.position, self.schema.phase(writer)) {
            (Some(Position::Ranked { rank, stage }), Some(Phase::Ranked(at)))
                if earlier || at == stage =>
            {
                return Ok(rank.checked_sub(1));
            }
            (None, Some(Phase::Ranked(_))) => {}
            // An unordered writer must not read an index that it, or a
            // writer it cannot be ordered against, is still building.
            (None, _) => {
                let this = self.schema.producer(self.output);
                if this.is_some_and(|(_, d)| !d.emits.is_empty()) {
                    return Err(self.out_of_order());
                }
            }
            (Some(_), _) => self.check_range_writer(Some(writer))?,
        }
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
            Some(Position::Ranked { rank, .. }) => rank.checked_sub(u64::from(earlier)),
            None | Some(Position::Terminal(_)) if earlier => return Err(self.out_of_order()),
            None | Some(Position::Terminal(_)) => Some(u64::MAX),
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
                Order::Unranked | Order::Index(_) => return Err(self.out_of_order()),
            }
        }
        if let Some(writer) = self.schema.emitter(table) {
            limit = limit.min(self.settled_ranks(writer, earlier)?);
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
            Err(crate::Error::Store(e)) => Err(self.unavailable(std::sync::Arc::new(e))),
            Err(crate::Error::Ptree(worth_ptree::Error::MixedEncoding)) => {
                Err(self.refuse_standing(MIXED_GRID))
            }
            Err(error) => {
                self.standing.get_or_insert(OUT_OF_ORDER);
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
            ids.extend(crate::rows::named(row));
        })?;
        if worth_id::usize_to_u64(ids.len()) != count {
            return Err(Unproduced::refused("invalid rank projection"));
        }
        Ok(ids)
    }
}
