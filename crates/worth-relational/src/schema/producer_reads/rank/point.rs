//! Point dependencies have a schema-known writer, but their rank is
//! readable only after the row passes disclosure.

use worth_id::{EntityId, SchemaAspectId};

use super::{authored_rank, DerivedReads, Position, Unproduced};
use crate::rows::{aspect_key, DirectoryRow};
use crate::schema::WalkDirection;

impl DerivedReads<'_, '_> {
    /// A later stage can still precede a point read at a higher rank.
    /// A writer without a ranked stage can never be a predecessor.
    pub(super) fn point_stage(&mut self, writer: SchemaAspectId) -> Result<u16, Unproduced> {
        self.schema.stage(writer).ok_or_else(|| self.out_of_order())
    }

    /// A missing row and a withheld one must give the same answer,
    /// including any refusal determined by the schema alone.
    pub(in super::super) fn read_placement(
        &mut self,
        entity: EntityId,
        output: Option<SchemaAspectId>,
    ) -> Result<Option<DirectoryRow>, Unproduced> {
        let mut stage = None;
        if self.position.is_some() {
            let emitter = self.schema.emitter(entity.table());
            for writer in emitter.into_iter().chain(output) {
                stage = Some(self.point_stage(writer)?);
            }
        }
        if !self.disclosed_with_subject(entity)? {
            return Ok(None);
        }
        let Some(place) = self.placement(entity)? else {
            return Ok(None);
        };
        self.check_rank(entity, place, stage)?;
        Ok(Some(place))
    }

    fn check_rank(
        &mut self,
        id: EntityId,
        place: DirectoryRow,
        stage: Option<u16>,
    ) -> Result<(), Unproduced> {
        let (current, at) = match self.position {
            Some(Position::Ranked { rank, stage }) => (rank, stage),
            None | Some(Position::Terminal) => return Ok(()),
        };
        let rank = if self.schema.emitted(id.table()) {
            self.inherited_rank(id)?
                .ok_or_else(|| self.out_of_order())?
        } else if let Some(field) = self.schema.rank_field(id.table()) {
            self.admit_fields(field)?;
            if id == self.subject {
                current
            } else {
                authored_rank(self.tracked(&aspect_key(place, id, field))?.as_deref())?
            }
        } else if stage.is_none() {
            return Ok(());
        } else {
            return Err(self.out_of_order());
        };
        if (rank, stage) < (current, Some(at)) {
            return Ok(());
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
                if let Some(writer) = self.schema.emitter(table) {
                    self.point_stage(writer)?;
                }
            }
        }
        let Some(writer) = self.schema.link_emitter(kind) else {
            return Ok(());
        };
        let (table, out) = self
            .schema
            .link_anchor(link, writer)
            .map_err(|_| self.out_of_order())?;
        if matches!(
            (direction, out),
            (WalkDirection::Out, true) | (WalkDirection::In, false)
        ) {
            let stage = self.point_stage(writer)?;
            let Some(id) = anchor else { return Ok(()) };
            if id.table() == table
                && let Some(place) = self.placement(id)?
            {
                return self.check_rank(id, place, Some(stage));
            }
        }
        self.check_range_writer(Some(writer))
    }
}
