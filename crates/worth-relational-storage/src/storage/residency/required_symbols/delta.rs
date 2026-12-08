//! Exact symbol coverage from changed head and historical carriers.
use super::{visit_state, AuthoritativeRecordAspectState, CollectedSymbols};
use crate::storage::overlay::{PartitionState, TouchedSlots};
use crate::storage::substrate::{RecordArena, RecordKind, SharedColumn, StoredValue};

/// Only values whose persistent owners changed can introduce new meanings.
pub(in crate::internal_port::storage::residency) fn collect_delta(
    previous: &PartitionState,
    current: &PartitionState,
    selected_entities: Option<&TouchedSlots>,
) -> (CollectedSymbols, CollectedSymbols, bool) {
    let entities = ArenaDelta {
        previous: &previous.entity_arena,
        current: &current.entity_arena,
        selected: selected_entities,
    };
    // Dense relation adoption can carry an entire arena. Compare its owners
    // directly, including when replay has selected a different image shape.
    let relations = ArenaDelta {
        previous: &previous.relation_arena,
        current: &current.relation_arena,
        selected: None,
    };
    let mut prefixes_changed = false;
    entities.visit(
        |arena| &arena.history_prefixes,
        |_, _| prefixes_changed = true,
    );
    relations.visit(
        |arena| &arena.history_prefixes,
        |_, _| prefixes_changed = true,
    );
    let mut result = CollectedSymbols::default();
    arena_keys(&entities, &mut result);
    arena_keys(&relations, &mut result);
    entities.visit(
        |arena| &arena.extra,
        |new, _| {
            result.visits += 1;
            if let Some(new) = new {
                if let Some(fingerprint) = new.structural_fingerprint {
                    result.insert(fingerprint.family);
                }
                if let Some(state) = new.authoritative_aspect_state() {
                    visit_state(state, &mut result);
                }
            }
        },
    );
    relations.visit(
        |arena| &arena.extra,
        |new, _| {
            result.visits += 1;
            if let Some(state) = new.and_then(|extra| extra.authoritative_aspect_state()) {
                visit_state(state, &mut result);
            }
        },
    );
    let head = result;
    let mut owned = CollectedSymbols {
        ids: head.ids.clone(),
        visits: head.visits,
        _memory: None,
    };
    history(
        &entities,
        |meta| meta.authoritative_aspect_state(),
        &mut owned,
    );
    history(
        &relations,
        |meta| meta.authoritative_aspect_state(),
        &mut owned,
    );
    (head, owned, prefixes_changed)
}

fn arena_keys<K: RecordKind>(delta: &ArenaDelta<'_, K>, result: &mut CollectedSymbols) {
    delta.visit(
        |arena| &arena.aspect_versions,
        |new, _| {
            result.visits += 1;
            if let Some(new) = new {
                result.extend(new.keys().copied());
            }
        },
    );
    delta.visit(
        |arena| &arena.field_revisions,
        |new, _| {
            result.visits += 1;
            if let Some(Some(new)) = new {
                for (aspect, field) in new.keys() {
                    result.insert(*aspect);
                    result.insert(*field);
                }
            }
        },
    );
}
fn history<K: RecordKind>(
    delta: &ArenaDelta<'_, K>,
    state: impl Fn(&K::Meta) -> Option<&AuthoritativeRecordAspectState>,
    result: &mut CollectedSymbols,
) {
    delta.visit(
        |arena| &arena.metadata_history,
        |new, old| {
            result.visits += 1;
            if let Some(new) = new {
                let empty = crate::storage::substrate::SharedColumn::with_capacity(0);
                new.visit_changed_values(old.unwrap_or(&empty), &mut |_, new, _| {
                    result.visits += 1;
                    if let Some(state) = new.and_then(&state) {
                        visit_state(state, result);
                    }
                });
            }
        },
    );
}

struct ArenaDelta<'a, K: RecordKind> {
    previous: &'a RecordArena<K>,
    current: &'a RecordArena<K>,
    selected: Option<&'a TouchedSlots>,
}

impl<K: RecordKind> ArenaDelta<'_, K> {
    fn visit<T: StoredValue>(
        &self,
        column: impl Fn(&RecordArena<K>) -> &SharedColumn<T>,
        mut visit: impl FnMut(Option<&T::Value>, Option<&T::Value>),
    ) {
        let current = column(self.current);
        let previous = column(self.previous);
        let Some(slots) = self.selected else {
            current.visit_changed_values(previous, &mut |_, new, old| visit(new, old));
            return;
        };

        for &slot in slots {
            // Entity publication only changes journal-selected slots. Adoption
            // retains every predecessor position and appends newly placed rows.
            let old_row = self.previous.physical_index(slot);
            let new_row = self.current.physical_index(slot);
            current.visit_changed_value(new_row, previous, old_row, &mut visit);
        }
    }
}
