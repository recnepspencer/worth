use super::*;
// Logical keys in a private source. The cluster distinguishes row, table,
// direction and coverage, independently of the changed row's placement.
pub(super) fn field(row: Option<EntityId>, table: TableId, aspect: SchemaAspectId) -> RowKey {
    RowKey::new(
        Scope::Branch,
        u64::from(row.is_none()),
        row.unwrap_or(EntityId::new(table, 0, 0)),
        aspect,
    )
}
pub(super) fn whole(row: Option<EntityId>, table: TableId) -> RowKey {
    RowKey::new(
        Scope::Branch,
        6 + u64::from(row.is_none()),
        row.unwrap_or(EntityId::new(table, 0, 0)),
        PRESENCE,
    )
}
pub(super) fn columns(
    row: Option<EntityId>,
    table: TableId,
    aspects: &FieldSelection,
    mut post: impl FnMut(RowKey),
) {
    match aspects {
        FieldSelection::Whole => post(whole(row, table)),
        FieldSelection::Fields(fields) => {
            post(field(row, table, PRESENCE));
            for &aspect in fields {
                post(field(row, table, aspect));
            }
        }
    }
}
pub(super) fn edge(relation: u32, owner: Option<(EntityId, bool)>) -> RowKey {
    let (cluster, id) = owner.map_or((2, crate::rows::NO_ITEM), |(id, incoming)| {
        (3 + u64::from(incoming), id)
    });
    RowKey::new(Scope::Branch, cluster, id, SchemaAspectId::new(relation))
}
// A successor or its owner may move independently of the held name.
// Cross the graph route without keeping private lineage keys in the memo.
pub(super) fn names() -> RowKey {
    RowKey::new(Scope::Branch, 8, crate::rows::NO_ITEM, PRESENCE)
}

fn posting(result: &mut BTreeSet<RowKey>, key: RowKey, cell: &crate::StoredCell) {
    if let Some(worth_value::Value::Entity(end)) = cell.field(0) {
        result.insert(page::posting(key.aspect(), *end));
    }
}

pub(in crate::readings) fn changed(
    changes: &[crate::RowChange],
    rows: &crate::RowSpace,
) -> Result<BTreeSet<RowKey>, crate::Error> {
    let mut result = BTreeSet::new();
    for change in changes {
        let key = change.key;
        // A reverse witness posting is indexed under the input row.
        // Adding an answer does not edit the subject it points at.
        if key.cluster() == SystemCluster::Witnesses.id() && key.aspect() != PRESENCE {
            continue;
        }
        // Home includes a directory change for each settled row whose
        // witness moved. Even unchanged side and gap postings can now
        // disclose a partner previously absent from a page.
        if key.cluster() == SystemCluster::Directory.id()
            && change.before.is_some()
            && let Some(cell) = &change.after
        {
            let at = crate::rows::DirectoryRow::decode(cell)?;
            let range = RowKey::entity_range(Scope::Branch, at.cluster, key.entity());
            rows.scan(&range, |key, atom| posting(&mut result, *key, atom.cell()))?;
        }
        if crate::is_lineage_row(&key)
            || key.cluster() == SystemCluster::NameHolders.id()
            || key.cluster() == SystemCluster::Directory.id()
        {
            result.insert(names());
        }
        let id = key.entity();
        let relation = key.aspect().get();
        let incoming = key.cluster() == SystemCluster::RelationIn.id();
        if incoming || key.cluster() == SystemCluster::RelationOut.id() {
            result.insert(edge(relation, None));
            result.insert(edge(relation, Some((id, incoming))));
        } else {
            for row in [Some(id), None] {
                result.insert(field(row, id.table(), key.aspect()));
                result.insert(whole(row, id.table()));
            }
        }
        if key.bundled() {
            let before = change.before.as_ref().map(|row| row.cell());
            for cell in before.into_iter().chain(change.after.as_ref()) {
                posting(&mut result, key, cell);
            }
        }
    }
    Ok(result)
}
