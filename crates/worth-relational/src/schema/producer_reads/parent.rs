//! Reads of the opening head fence publication but never subscribe a
//! producer to its own writes. Workers read independent drafts and return
//! only their observations to the committing transaction.
use super::{rank::Position, DerivedReads, Unproduced};
use crate::rows::{Draft, ReadSet, RowSpace};
use std::sync::Mutex;
use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};

pub(crate) struct Parent<'a> {
    base: &'a RowSpace,
    reads: Mutex<Vec<ReadSet>>,
}

impl<'a> Parent<'a> {
    pub(crate) fn new(base: &'a RowSpace) -> Self {
        Self {
            base,
            reads: Mutex::default(),
        }
    }

    /// Fences what was read, and keeps it in `seen`.
    pub(crate) fn fence(self, rows: &mut Draft, seen: &mut Vec<ReadSet>) {
        for reads in self
            .reads
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            seen.push(reads.clone());
            rows.adopt(reads);
        }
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
        let mut rows = Draft::new(parent.base.clone());
        let result = read(&mut rows, writer);
        parent
            .reads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(rows.into_reads());
        result.map_err(|e| self.unread(e))
    }
}
