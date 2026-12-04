//! Persist only changed Native origin entries. The membership proof carries exact bytes.
use super::*;
use contracts::identity::data::record_ids::EntityId;
use contracts::schema::current_publication_ownership::ORIGIN_ENTRY;
use contracts::schema::data::current_publication_storage::CurrentPublicationStorage;
use record::origin_entries::changes;
use worth_relational_branch::internal_port::history::data::CanonicalRequiredOutputOrigin;
use worth_relational_branch::internal_port::publication::ownership::{
    read::roster::PublicationRow, record::origin_commitment::OriginCommitment,
};

pub(super) fn write(
    writer: &mut Writer<'_, '_, '_, '_, '_>,
    storage: &CurrentPublicationStorage,
    row: EntityId,
    custody: CommitId,
    prior: Option<&PublicationRow>,
    candidate: &CanonicalRequiredOutputOrigin,
    membership: &OriginCommitment,
) -> Result<(), TransactionCommitError> {
    changes(
        prior.map(|p| p.value.origin.as_ref()),
        candidate,
        |key, changed| {
            let location = prior.and_then(|p| p.entry_locations.get(key));
            if changed.is_some() {
                let bytes = membership.bytes(key).expect("changed member was encoded");
                writer.retain(2 * bytes.len() as u64)?;
                if let Some((node, _)) = location {
                    writer.update_encoded_entity(node, ORIGIN_ENTRY, custody, bytes.to_vec())?;
                } else {
                    writer.create_encoded_entity(
                        storage.origin_entry_kind,
                        ORIGIN_ENTRY,
                        custody,
                        bytes.to_vec(),
                        Some((storage.origin_entry_link, row, custody)),
                    )?;
                }
            } else if let Some((node, link)) = location {
                writer.delete_relation(link)?;
                writer.delete_entity(node)?;
            }
            Ok(())
        },
    )
}

pub(super) fn retire(
    writer: &mut Writer<'_, '_, '_, '_, '_>,
    old: &PublicationRow,
) -> Result<(), TransactionCommitError> {
    for (node, link) in old.entry_locations.values() {
        writer.delete_relation(link)?;
        writer.delete_entity(node)?;
    }
    Ok(())
}
