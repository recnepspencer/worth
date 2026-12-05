//! Change a live entry receipt while preserving its key and the publication roots.
use super::*;
use record::origin_entries::{EntryKey, OriginEntry};

pub(super) fn change_member_receipt(
    partition: &mut PartitionCheckpointImage,
    publication: CommitId,
    storage: &CurrentPublicationStorage,
) -> bool {
    use contracts::schema::current_publication_ownership::ORIGIN_ENTRY;

    let arena = &mut partition.entity_arena;
    for (index, extra) in arena.extra.iter_mut().enumerate() {
        if arena.kind_ids[index] != Some(storage.origin_entry_kind)
            || arena.lifecycle[index] != RecordLifecycleState::Live
            || payload(extra.authoritative_aspect_state.as_ref(), ORIGIN_ENTRY)
                .is_none_or(|(custody, _)| custody != publication.0)
        {
            continue;
        }
        if rewrite(
            &mut extra.authoritative_aspect_state,
            ORIGIN_ENTRY,
            change_receipt,
        ) {
            let latest = arena.metadata_history[index]
                .last_mut()
                .expect("live entry");
            assert!(rewrite(
                &mut latest.authoritative_aspect_state,
                ORIGIN_ENTRY,
                change_receipt
            ));
            return true;
        }
    }
    false
}

fn change_receipt(text: &str) -> Option<String> {
    let (prefix, body) = text.split_at_checked(EntryKey::PREFIX)?;
    let OriginEntry::Member(mut value) = serde_json::from_str(body).ok()? else {
        return None;
    };
    value.after_write.0 = value.after_write.0.checked_add(1)?;
    let encoded = serde_json::to_string(&OriginEntry::Member(value)).ok()?;
    Some(format!("{prefix}{encoded}"))
}
