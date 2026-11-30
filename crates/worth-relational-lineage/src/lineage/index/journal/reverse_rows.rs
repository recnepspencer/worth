//! Undo data for inserting a binding or discarding one hidden by a fork.
use std::collections::BTreeSet;

use crate::contracts::identity::data::primitives::LineageId;
use crate::lineage::naming_pages::codec::NamingCodec;
use crate::lineage::tiered::{CommitKeyedRow, TieredMap};

pub(in super::super) struct ReverseRowJournal<V> {
    undo: Vec<(LineageId, Option<Option<V>>)>,
    pub(super) bound: BTreeSet<LineageId>,
}

impl<V> Default for ReverseRowJournal<V> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            bound: BTreeSet::new(),
        }
    }
}

impl<V: Clone + NamingCodec + CommitKeyedRow> ReverseRowJournal<V> {
    pub(in super::super) fn bind(
        &mut self,
        lineage: LineageId,
        value: V,
        table: &mut TieredMap<LineageId, V>,
    ) {
        self.undo.push((lineage, table.slot(&lineage)));
        self.bound.insert(lineage);
        table.insert(lineage, value);
    }

    pub(in super::super) fn hide(
        &mut self,
        lineage: LineageId,
        table: &mut TieredMap<LineageId, V>,
    ) {
        self.undo.push((lineage, table.slot(&lineage)));
        table.remove_blind(&lineage);
    }

    pub(super) fn restore(self, table: &mut TieredMap<LineageId, V>) {
        for (lineage, slot) in self.undo.into_iter().rev() {
            table.restore_slot(lineage, slot);
        }
    }
}
