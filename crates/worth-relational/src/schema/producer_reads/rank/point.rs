//! Point dependencies have a schema-known writer, but their rank is
//! readable only after the row passes disclosure.

use worth_id::{EntityId, SchemaAspectId, TableId};

use super::{authored_rank, DerivedReads, Position, Unproduced};
use crate::rows::{aspect_key, DirectoryRow};
use crate::schema::{EdgeDirection, Observed};

impl DerivedReads<'_, '_> {
    pub(super) fn authored_root(&mut self, id: EntityId) -> Result<EntityId, Unproduced> {
        let Some(via) = self.schema.rank_parent(id.table()) else {
            return Ok(id);
        };
        self.admit_fields(via)?;
        let place = self
            .placement(id)?
            .ok_or_else(|| Unproduced::refused("missing ranked child"))?;
        let parent = self
            .tracked(&aspect_key(place, id, via))?
            .as_ref()
            .and_then(crate::rows::named)
            .ok_or_else(|| Unproduced::refused("missing rank parent"))?;
        if !self.disclosed_with_subject(parent)? {
            return Err(Unproduced::refused("missing rank parent"));
        }
        Ok(parent)
    }

    /// Completed groups are visible to all ranks. Recursive edges retain the strict cut.
    fn point_level(
        &mut self,
        writer: SchemaAspectId,
        input: Observed,
    ) -> Result<Option<u16>, Unproduced> {
        // Another settled input may have raised this reader's local level.
        // That never widens a strict cut to include the current rank.
        if let Some(position) = self.position
            && self
                .schema
                .producer(self.output)
                .is_some_and(|(_, d)| d.strict(input))
        {
            return Ok(Some(position.level));
        }
        if self.schema.completed_before(writer, self.output)
            && !self.schema.same_rank_root(writer, self.output)
        {
            return Ok(None);
        }
        if let Some(at) = self.schema.ranked_stage(writer)
            && self.position.is_some()
        {
            return Ok(Some(at));
        }
        if self.schema.completed_before(writer, self.output) {
            return Ok(None);
        }
        Err(self.out_of_order())
    }

    /// Schema admission for a retired holder without a live position.
    pub(crate) fn admit_table_order(&mut self, table: TableId) -> Result<(), Unproduced> {
        self.admit_order(table).map(|_| ())
    }

    /// Validate the writer or authored rank field before disclosure.
    fn admit_order(&mut self, table: TableId) -> Result<Option<u16>, Unproduced> {
        match (self.position, self.schema.emitter(table)) {
            (Some(_), Some(writer)) => return self.point_level(writer, Observed::Names(table)),
            (Some(Position { .. }), None) => {
                if let Some(field) = self.schema.rank_field(table) {
                    self.admit_fields(field)?;
                }
            }
            (None, Some(writer)) if writer == self.output => return Err(self.out_of_order()),
            (None, _) => {}
        }
        Ok(None)
    }

    /// A missing row and a withheld one must give the same answer,
    /// including any refusal determined by the schema alone.
    pub(crate) fn read_placement(
        &mut self,
        entity: EntityId,
        output: Option<SchemaAspectId>,
    ) -> Result<Option<DirectoryRow>, Unproduced> {
        let mut phase = self.admit_order(entity.table())?;
        // A scalar chain can refer to a different subject of its own
        // declaration. A row writer cannot consume its own current population,
        // even through a retained ID whose row has already disappeared.
        if self.position.is_none()
            && let Some(writer) = output
            && ((writer == self.output
                && (entity == self.subject
                    || self.schema.producer(writer).is_some_and(|(_, d)| d.keyed())))
                || self.schema.completed_before(self.output, writer))
        {
            return Err(self.out_of_order());
        }
        if let (Some(_), Some(writer)) = (self.position, output) {
            phase = self.point_level(writer, Observed::Aspect(writer))?;
            if phase.is_none() {
                return if self.disclosed_with_subject(entity)? {
                    self.placement(entity)
                } else {
                    Ok(None)
                };
            }
        }
        if !self.disclosed_with_subject(entity)? {
            return Ok(None);
        }
        let Some(place) = self.placement(entity)? else {
            return Ok(None);
        };
        self.check_rank(entity, place, phase)?;
        Ok(Some(place))
    }

    /// A strict point read cannot take the equal-rank exception even
    /// when its field supplier has already settled. Withheld and missing
    /// rows remain indistinguishable.
    pub fn require_earlier(&mut self, id: EntityId) -> Result<(), Unproduced> {
        let Some(position) = self.position else {
            return Err(self.out_of_order());
        };
        if self.disclosed_with_subject(id)?
            && let Some(place) = self.placement(id)?
        {
            self.check_rank(id, place, Some(position.level))?;
        }
        Ok(())
    }

    pub(super) fn check_rank(
        &mut self,
        id: EntityId,
        place: DirectoryRow,
        phase: Option<u16>,
    ) -> Result<(), Unproduced> {
        let Some(Position { rank, level }) = self.position else {
            return Ok(());
        };
        let current = rank;
        let (rank, root) = if id == self.subject {
            (current, id)
        } else if self.schema.emitted(id.table()) {
            let r = self
                .inherited_rank(id)?
                .ok_or_else(|| self.out_of_order())?;
            (r.rank, r.root)
        } else if let Some(field) = self.schema.rank_field(id.table()) {
            let root = self.authored_root(id)?;
            let cell = self.tracked(&aspect_key(place, root, field))?;
            let values = cell.as_ref().and_then(crate::rows::StoredCell::inline);
            (authored_rank(values)?, root)
        } else if phase.is_none() {
            return Ok(());
        } else {
            return Err(self.out_of_order());
        };
        // Equal rank is safe only along an earlier stage of this chain.
        let same = rank == current
            && phase < Some(level)
            && (!self.schema.has_footprints()
                || id == self.subject
                || root == self.reader_root()?);
        if crate::kernel::strict_input(rank, current, same) {
            return Ok(());
        }
        if self.schema.has_footprints() && root != self.subject {
            return Err(self.refuse_standing("read outside the strict rank prefix"));
        }
        Err(self.out_of_order())
    }

    /// Check the writer even for an empty or withheld adjacency.
    pub(crate) fn check_link_order(
        &mut self,
        kind: u32,
        direction: EdgeDirection,
        anchor: Option<EntityId>,
    ) -> Result<(), Unproduced> {
        if self.position.is_none()
            && let Some(writer) = self.schema.link_emitter(kind)
            && !self.schema.completed_before(writer, self.output)
        {
            return Err(self.out_of_order());
        }
        let (Some(_), Ok(link)) = (self.position, self.schema.relation(kind)) else {
            return Ok(());
        };
        if anchor.is_none() {
            for table in [link.from(), link.to()] {
                self.admit_order(table)?;
            }
        }
        let Some(writer) = self.schema.link_emitter(kind) else {
            return Ok(());
        };
        let (local, out) = self
            .schema
            .link_anchor(link, writer)
            .map_err(|_| self.out_of_order())?;
        let table = match direction {
            EdgeDirection::Out => link.from(),
            EdgeDirection::In => link.to(),
            EdgeDirection::Both => {
                self.check_link_order(kind, EdgeDirection::Out, anchor)?;
                return self.check_link_order(kind, EdgeDirection::In, anchor);
            }
        };
        // A refined stage also orders the subject side of an emitted edge.
        let subject_side = self.schema.refined()
            && self.schema.emitter(local) == Some(writer)
            && self.schema.aspect(writer).is_ok_and(|a| a.table() == table);
        if subject_side
            || (direction == EdgeDirection::Out) == out
            || (self.schema.rank_field(table).is_some()
                && self
                    .schema
                    .ranked_stage(writer)
                    .is_some_and(|at| self.position.is_some_and(|p| at < p.level)))
        {
            let phase = self.point_level(
                writer,
                Observed::Edges {
                    relation: kind,
                    direction,
                },
            )?;
            // The schema gives no such link to an endpoint of another table.
            let Some(id) = anchor.filter(|id| id.table() == table) else {
                return Ok(());
            };
            if let Some(place) = self.placement(id)? {
                return self.check_rank(id, place, phase);
            }
        }
        self.check_range_writer(Some(writer))
    }
}
