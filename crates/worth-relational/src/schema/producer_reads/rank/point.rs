//! Point dependencies have a schema-known writer, but their rank is
//! readable only after the row passes disclosure.

use worth_id::{EntityId, SchemaAspectId, TableId};

use super::{authored_rank, DerivedReads, Position, Unproduced};
use crate::rows::{aspect_key, DirectoryRow};
use crate::schema::{ranks::Phase, WalkDirection};

impl DerivedReads<'_, '_> {
    /// A later stage can still precede a point read at a higher rank.
    /// No rank precedes a terminal row, and no writer without a phase is
    /// ever a predecessor.
    pub(super) fn point_phase(&mut self, writer: SchemaAspectId) -> Result<Phase, Unproduced> {
        let end = match self.position {
            Some(Position::Terminal(stage)) => Phase::Terminal(stage),
            Some(Position::Ranked { .. }) | None => Phase::Terminal(0),
        };
        // The rank is known only after disclosure. check_rank enforces
        // strict precedence, including for a completed prerequisite chain.
        self.schema
            .phase(writer)
            .filter(|at| *at < end)
            .ok_or_else(|| self.out_of_order())
    }

    /// Refuses whatever a read of a row of `table` would refuse by order
    /// alone, reading no row: what a producer learning of a holder it
    /// never reads must still respect.
    pub(crate) fn admit_table_order(&mut self, table: TableId) -> Result<(), Unproduced> {
        self.admit_order(table).map(|_| ())
    }

    /// What ordering a read of `table` needs from the schema: its writer's
    /// phase, and for a ranked reader the field its rows are ranked by.
    fn admit_order(&mut self, table: TableId) -> Result<Option<Phase>, Unproduced> {
        match (self.position, self.schema.emitter(table)) {
            (Some(_), Some(writer)) => return self.point_phase(writer).map(Some),
            (Some(Position::Ranked { .. }), None) => {
                if let Some(field) = self.schema.rank_field(table) {
                    self.admit_fields(field)?;
                }
            }
            (Some(Position::Terminal(_)), None) | (None, _) => {}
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
        if let (Some(_), Some(writer)) = (self.position, output) {
            phase = Some(self.point_phase(writer)?);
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

    fn check_rank(
        &mut self,
        id: EntityId,
        place: DirectoryRow,
        phase: Option<Phase>,
    ) -> Result<(), Unproduced> {
        let (current, at) = match self.position {
            Some(Position::Ranked { rank, stage }) => (rank, stage),
            None | Some(Position::Terminal(_)) => return Ok(()),
        };
        let (rank, root) = if self.schema.emitted(id.table()) {
            let inherited = self
                .inherited_rank(id)?
                .ok_or_else(|| self.out_of_order())?;
            (inherited.rank, inherited.root)
        } else if let Some(field) = self.schema.rank_field(id.table()) {
            let rank = if id == self.subject {
                current
            } else {
                let cell = self.tracked(&aspect_key(place, id, field))?;
                authored_rank(cell.as_ref().and_then(crate::rows::StoredCell::inline))?
            };
            (rank, id)
        } else if phase.is_none() {
            return Ok(());
        } else {
            return Err(self.out_of_order());
        };
        if rank < current {
            return Ok(());
        }
        // A stage edge orders the root's own emissions. An equal-rank
        // peer in a different chain is not a strict prerequisite.
        if rank == current
            && phase < Some(Phase::Ranked(at))
            && (!self.schema.has_footprints()
                || id == self.subject
                || root == self.subject
                || self.schema.emitted(self.subject.table())
                    && self
                        .inherited_rank(self.subject)?
                        .is_some_and(|r| r.root == root))
        {
            return Ok(());
        }
        if self.schema.has_footprints() && root != self.subject {
            return Err(self.refuse_standing("read outside the strict rank prefix"));
        }
        Err(self.out_of_order())
    }

    /// Before entering a walk, check its endpoint tables and link writer
    /// even for empty or withheld roots. Only a disclosed anchor supplies
    /// a specific rank when the walk actually expands it.
    pub(crate) fn check_link_order(
        &mut self,
        kind: u32,
        direction: WalkDirection,
        anchor: Option<EntityId>,
    ) -> Result<(), Unproduced> {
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
            WalkDirection::Out => link.from(),
            WalkDirection::In => link.to(),
            WalkDirection::Both => {
                self.check_link_order(kind, WalkDirection::Out, anchor)?;
                return self.check_link_order(kind, WalkDirection::In, anchor);
            }
        };
        // A subject-to-local link is stored under the emitted endpoint.
        // In a refined pipeline we can also validate the subject's rank
        // and authored edge on its side, even for an empty adjacency.
        // Each returned local endpoint is checked independently by exists.
        let subject_side = self.schema.refined()
            && self.schema.emitter(local) == Some(writer)
            && self.schema.aspect(writer).is_ok_and(|a| a.table() == table);
        if subject_side
            || matches!(
                (direction, out),
                (WalkDirection::Out, true) | (WalkDirection::In, false)
            )
        {
            let phase = self.point_phase(writer)?;
            // The schema gives no such link to an endpoint of another table.
            let Some(id) = anchor.filter(|id| id.table() == table) else {
                return Ok(());
            };
            if let Some(place) = self.placement(id)? {
                return self.check_rank(id, place, Some(phase));
            }
        }
        self.check_range_writer(Some(writer))
    }
}
