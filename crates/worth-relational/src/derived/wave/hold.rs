//! Names settle at emitting-stage boundaries. While a stage still emits,
//! or its emitters' names have yet to settle, no producer of a strictly
//! later stage runs: a later reader of a name sees its settled holder.
//! An unranked scalar held so still settles once every producer before it
//! is blocked: it may be the prerequisite a blocked writer waits for, and
//! names that settle later wake it again. A merge preview holds only
//! behind the emitters it shows. A schema whose producers name no emitted
//! row keeps its rank order.
use super::{DerivedState, Visible};
use crate::rows::RowSpace;
use crate::schema::{DerivedDecl, Order, Schema};
use crate::Error;
use worth_id::SchemaAspectId;

/// A producer's place in stage order: index projections, ranked stages,
/// terminal stages, unranked emitters, then every other unranked producer.
pub(crate) type StageKey = (u8, u16);

pub(crate) fn stage_of(decl: &DerivedDecl) -> StageKey {
    match decl.order {
        Order::Ranked { stage, .. } => (1, stage),
        Order::Index(_) => (0, 0),
        Order::Unranked if decl.fixed.is_some() => (0, 0),
        Order::Unranked => match decl.terminal {
            Some(stage) => (2, stage),
            None if !decl.emits.is_empty() => (3, 0),
            None => (4, 0),
        },
    }
}

impl DerivedState {
    /// Holds back every producer after the earliest stage that still has
    /// an unsettled emitter, or whose `unnamed` emitters' names have yet
    /// to settle; answers whether a producer waits behind that stage. A
    /// preview, `sees` given, counts only the producers it would settle.
    pub(crate) fn hold_after(
        &mut self,
        schema: &Schema,
        unnamed: impl IntoIterator<Item = SchemaAspectId>,
        (rows, sees): (&RowSpace, Option<&Visible<'_>>),
    ) -> Result<bool, Error> {
        self.held = None;
        if !schema.names_emissions() {
            return Ok(false);
        }
        self.hold_unnamed(schema, unnamed)?;
        let mut latest = None;
        for node in self.unsettled() {
            let target = self
                .target_of(node)
                .ok_or(Error::Corrupt("missing producer target"))?;
            let decl = schema.numbered(target.0)?;
            if let Some(sees) = sees.filter(|_| schema.has_footprints())
                && !(matches!(decl.order, Order::Unranked) && decl.fixed.is_none())
                && !sees(self.preview_root(schema, rows, node, target.1)?)?
            {
                continue;
            }
            if !decl.emits.is_empty() {
                self.lower(stage_of(decl));
            }
            latest = latest.max(Some(stage_of(decl)));
        }
        // A later producer may also wake while the earlier stage runs.
        Ok((self.held).is_some_and(|cap| latest.is_some_and(|latest| latest > cap)))
    }

    /// Lowers the hold to the earliest stage of the `unnamed` emitters,
    /// whose names have yet to settle.
    pub(crate) fn hold_unnamed(
        &mut self,
        schema: &Schema,
        unnamed: impl IntoIterator<Item = SchemaAspectId>,
    ) -> Result<(), Error> {
        if !schema.names_emissions() {
            return Ok(());
        }
        for output in unnamed {
            let (_, decl) = schema
                .producer(output)
                .ok_or(Error::Corrupt("names pending for no producer"))?;
            self.lower(stage_of(decl));
        }
        Ok(())
    }

    fn lower(&mut self, key: StageKey) {
        self.held = Some(self.held.map_or(key, |cap| cap.min(key)));
    }

    /// Whether `decl`'s producer waits for an earlier stage's names.
    pub(crate) fn holds(&self, decl: &DerivedDecl) -> bool {
        self.held.is_some_and(|cap| stage_of(decl) > cap)
    }

    /// Whether `decl`'s producer waits even while every producer before it
    /// is blocked: any but an unranked scalar, which may be what they wait
    /// for.
    pub(crate) fn holds_blocked(&self, decl: &DerivedDecl) -> bool {
        self.holds(decl) && stage_of(decl).0 != 4
    }

    pub(crate) fn release_hold(&mut self) {
        self.held = None;
    }
}
