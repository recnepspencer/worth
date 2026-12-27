//! Reads of the opening head fence publication but never subscribe a
//! producer to its own writes. Workers read independent drafts and return
//! only their observations to the committing transaction.
use super::{rank::Position, DerivedReads, Unproduced};
use crate::rows::{Draft, ReadSet, RowSpace};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_signal::NodeId;

/// The opening head as one run of one producer reads it.
pub(crate) struct Parent(RefCell<Draft>);

/// What each producer of one wave read of the opening head: one set each,
/// that of its last run or of the earlier answer it took over.
pub(crate) struct Parents<'a> {
    base: &'a RowSpace,
    seen: Mutex<BTreeMap<NodeId, ReadSet>>,
}

impl<'a> Parents<'a> {
    pub(crate) fn new(base: &'a RowSpace) -> Self {
        Self {
            base,
            seen: Mutex::default(),
        }
    }

    pub(crate) fn run<T>(&self, node: NodeId, run: impl FnOnce(&Parent) -> T) -> T {
        let parent = Parent(RefCell::new(Draft::new(self.base.clone())));
        let result = run(&parent);
        self.saw(node, parent.0.into_inner().into_reads());
        result
    }

    pub(crate) fn saw(&self, node: NodeId, reads: ReadSet) {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.insert(node, reads);
    }

    pub(crate) fn into_seen(self) -> BTreeMap<NodeId, ReadSet> {
        self.seen
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

pub(crate) struct Terminal {
    pub(crate) subject: EntityId,
    pub(crate) output: SchemaAspectId,
    pub(crate) owner: EntityId,
    pub(crate) scope: ScopeKey,
    pub(crate) via: u32,
}

impl DerivedReads<'_, '_> {
    pub(crate) fn with_parent<T>(
        &mut self,
        table: TableId,
        fields: &[SchemaAspectId],
        read: impl FnOnce(&mut Draft, Terminal) -> Result<T, crate::Error>,
    ) -> Result<T, Unproduced> {
        let Some(parent) = self.parent.filter(|_| {
            matches!(self.position, Some(Position::Terminal(_)))
                && self.schema.emitter(table) == Some(self.output)
                && !self.schema.witnessed(table)
        }) else {
            return Err(Unproduced::refused(
                "expected this terminal writer's emitted table",
            ));
        };
        for &field in fields {
            self.admit_fields(field)?;
            if self.schema.produces(field)
                || !self.schema.aspect(field).is_ok_and(|a| a.table() == table)
            {
                return Err(Unproduced::refused("expected an emitted field"));
            }
        }
        let at = self
            .placement(self.subject)?
            .ok_or_else(|| Unproduced::refused("missing terminal subject"))?;
        let via = self
            .schema
            .classes()
            .child(table)
            .ok_or_else(|| Unproduced::refused("expected a disclosed emission"))?
            .via;
        let writer = Terminal {
            via,
            subject: self.subject,
            output: self.output,
            owner: self.subject_scope()?,
            scope: at.scope,
        };
        let result = read(&mut parent.0.borrow_mut(), writer);
        result.map_err(|e| self.unread(e))
    }
}
