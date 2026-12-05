//! Closed corruption of current facts; the ordinary reader must reject the result.
use worth_relational_branch::internal_port::publication::ownership::record;
use worth_relational_contracts::internal_port as contracts;
pub mod coherent;
use contracts::history::data::coordinates::CommitId;
use worth_foundational::facade::*;
use worth_relational_storage::internal_port::storage::data::partition_checkpoint_image::PartitionCheckpointImage;

pub(super) fn alter(
    partition: &mut PartitionCheckpointImage,
    publication: CommitId,
    change: u8,
    storage: &contracts::schema::data::current_publication_storage::CurrentPublicationStorage,
) -> bool {
    if change >= 3 {
        return coherent::alter(partition, publication, change, storage);
    }
    let mut changed = false;
    for extra in &mut partition.entity_arena.extra {
        changed |= state(&mut extra.authoritative_aspect_state, publication, change);
    }
    for history in &mut partition.entity_arena.metadata_history {
        for meta in history {
            changed |= state(&mut meta.authoritative_aspect_state, publication, change);
        }
    }
    changed
}
fn state(state: &mut Option<PortableRecordAspectState>, publication: CommitId, change: u8) -> bool {
    rewrite(
        state,
        contracts::schema::current_publication_ownership::CATALOG,
        |text| {
            let mut catalog: record::Catalog = serde_json::from_str(text).ok()?;
            let index = catalog
                .routes
                .iter()
                .position(|route| route.publication == publication)?;
            match change {
                0 => {
                    catalog.routes.remove(index);
                }
                1 => {
                    let mut extra = catalog.routes[index].clone();
                    extra.meaning.family.push_str(".foreign");
                    catalog.routes.push(extra);
                }
                2 => {
                    catalog.routes[index].meaning.source_scope.generation.0 += 1;
                }
                _ => unreachable!("closed corruption choice"),
            }
            Some(serde_json::to_string(&catalog).expect("the real catalog grammar encodes"))
        },
    )
}

fn rewrite(
    state: &mut Option<PortableRecordAspectState>,
    aspect: &str,
    mut change: impl FnMut(&str) -> Option<String>,
) -> bool {
    let Some(original) = state else {
        return false;
    };
    let mut changed = false;
    let entries = original
        .entries()
        .iter()
        .map(|entry| {
            if entry.basis().key().as_str() != aspect {
                return entry.clone();
            }
            let ContractValidationInput::Struct(fields) = entry.value() else {
                return entry.clone();
            };
            let payload = FieldKey::new("payload").unwrap();
            let Some(text) = (fields.get(&payload))
                .as_ref()
                .and_then(|value| value.raw_text())
            else {
                return entry.clone();
            };
            let Some(text) = change(text) else {
                return entry.clone();
            };
            changed = true;
            let value = StructAspectValue::new(fields.fields().map(|(key, value)| {
                (
                    key.clone(),
                    if key == &payload {
                        AspectValue::String(text.clone().into())
                    } else {
                        value.clone()
                    },
                )
            }))
            .unwrap();
            PortableRecordAspectStateEntry::new(entry.basis().clone(), value.into())
        })
        .collect::<Vec<_>>();
    if changed {
        *state = Some(PortableRecordAspectState::new(entries));
    }
    changed
}
