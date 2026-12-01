//! Export the generational ownership observed in the structural court's semantic diff.
use std::path::PathBuf;
use worth_query_decl::facade::application_schema::fragment::Relation;

use super::schema::{ElementOf, MarkOf};
use worth_query_host::facade::branches::{RecordChange, SemanticChange};
use worth_relational::facade::identity::EntityId;

pub(super) fn owners_in(changes: &[SemanticChange], expected: RecordChange) -> Vec<(EntityId, u8)> {
    changes
        .iter()
        .filter_map(|change| match change {
            SemanticChange::Entity { entity, change, .. } if *change == expected => {
                let kind = entity.kind().unwrap().to_ascii_lowercase();
                let rank = ["sketch", "element", "mark"]
                    .iter()
                    .position(|name| kind.ends_with(name))
                    .unwrap();
                Some((entity.identity().unwrap(), rank as u8))
            }
            _ => None,
        })
        .collect()
}

pub(super) fn record_ownership_trace(
    directory: bool,
    removed: &[(EntityId, u8)],
    added: &[(EntityId, u8)],
    changes: &[SemanticChange],
) {
    let Some(root) = std::env::var_os("WORTH_SEMANTIC_GIT_TRACE_DIR") else {
        return;
    };
    let entities: Vec<_> = removed
        .iter()
        .chain(added)
        .map(|(entity, _)| *entity)
        .collect();
    let id = |entity| {
        entities
            .iter()
            .position(|candidate| *candidate == entity)
            .unwrap()
    };
    let ranks = |rows: &[(EntityId, u8)]| {
        rows.iter()
            .map(|&(entity, rank)| [id(entity), usize::from(rank)])
            .collect::<Vec<_>>()
    };
    let edges: Vec<_> = changes
        .iter()
        .filter_map(|change| match change {
            SemanticChange::Relation {
                relation,
                from,
                to,
                change: RecordChange::Added,
                ..
            } if relation == ElementOf::NAME || relation == MarkOf::NAME => {
                Some([id(from.identity().unwrap()), id(to.identity().unwrap())])
            }
            _ => None,
        })
        .collect();
    let path = PathBuf::from(root);
    std::fs::create_dir_all(&path).unwrap();
    let medium = if directory { "directory" } else { "memory" };
    std::fs::write(
        path.join(format!("structural_restore_{medium}.ndjson")),
        format!(
            "{{\"removed\": {:?}, \"restored\": {:?}, \"edges\": {edges:?}}}\n",
            ranks(removed),
            ranks(added)
        ),
    )
    .unwrap();
}
