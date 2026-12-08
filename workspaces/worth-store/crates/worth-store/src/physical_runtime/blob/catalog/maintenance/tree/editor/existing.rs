use super::{
    BTreeEdit, BTreeNodeCellV1, BTreeNodeKind, BTreeNodeV1, PersistedRecordIdentity,
    PhysicalLayoutMaintenanceFailure as Failure, MAXIMUM_HEIGHT,
};

/// Replace or remove selected cells. Every changed page is written once
/// even when the edit touches many keys on that page.
pub(in crate::physical_runtime::blob::catalog) struct ExistingCellEdit {
    pub(in crate::physical_runtime::blob::catalog) key: Vec<u8>,
    pub(in crate::physical_runtime::blob::catalog) value: Option<Vec<u8>>,
}

impl BTreeEdit<'_> {
    pub(in crate::physical_runtime::blob::catalog) fn edit_existing(
        &mut self,
        root: Option<PersistedRecordIdentity>,
        edits: &[ExistingCellEdit],
        replaced: &mut Vec<PersistedRecordIdentity>,
    ) -> Result<Option<PersistedRecordIdentity>, Failure> {
        if edits.is_empty() {
            return Ok(root);
        }
        if edits.windows(2).any(|pair| pair[0].key >= pair[1].key) {
            return Err(Failure::TreeTopologyDamaged);
        }
        let root = root.ok_or(Failure::TreeTopologyDamaged)?;
        self.edit_existing_at(root, edits, None, 0, replaced)
    }

    fn edit_existing_at(
        &mut self,
        record: PersistedRecordIdentity,
        edits: &[ExistingCellEdit],
        expected_level: Option<u8>,
        depth: u8,
        replaced: &mut Vec<PersistedRecordIdentity>,
    ) -> Result<Option<PersistedRecordIdentity>, Failure> {
        if edits.is_empty() {
            return Ok(Some(record));
        }
        if depth >= MAXIMUM_HEIGHT {
            return Err(Failure::TreeHeightLimit);
        }
        let node = (self.read)(record)?;
        let level = node.level();
        if expected_level.is_some_and(|expected| expected != level) {
            return Err(Failure::TreeTopologyDamaged);
        }
        let next = match node.kind() {
            BTreeNodeKind::Leaf => edit_leaf(self.family_code, node.cells(), edits)?,
            BTreeNodeKind::Interior => self.edit_children(&node, edits, depth, replaced)?,
        };
        replaced.push(record);
        next.map(|node| (self.append)(&node)).transpose()
    }

    fn edit_children(
        &mut self,
        node: &BTreeNodeV1,
        mut edits: &[ExistingCellEdit],
        depth: u8,
        replaced: &mut Vec<PersistedRecordIdentity>,
    ) -> Result<Option<BTreeNodeV1>, Failure> {
        let cells = node.cells();
        let first = node.first_child().ok_or(Failure::TreeTopologyDamaged)?;
        let child_level = node
            .level()
            .checked_sub(1)
            .ok_or(Failure::TreeTopologyDamaged)?;
        let mut new_first = None;
        let mut new_cells = Vec::with_capacity(cells.len());
        for index in 0..=cells.len() {
            let preceding = index.checked_sub(1).map(|index| &cells[index]);
            let child = match preceding {
                Some(cell) => cell.child().ok_or(Failure::TreeTopologyDamaged)?,
                None => first,
            };
            let count = cells.get(index).map_or(edits.len(), |next| {
                edits.partition_point(|edit| edit.key.as_slice() < next.key())
            });
            let (here, later) = edits.split_at(count);
            edits = later;
            let Some(child) =
                self.edit_existing_at(child, here, Some(child_level), depth + 1, replaced)?
            else {
                continue;
            };
            if new_first.is_none() {
                new_first = Some(child);
            } else {
                let key = preceding.ok_or(Failure::TreeTopologyDamaged)?.key();
                new_cells.push(BTreeNodeCellV1::interior(key.to_vec(), child));
            }
        }
        new_first
            .map(|child| {
                BTreeNodeV1::interior(self.family_code, node.level(), child, new_cells, None, None)
                    .map_err(Failure::NodeFormat)
            })
            .transpose()
    }
}

fn edit_leaf(
    family: u16,
    cells: &[BTreeNodeCellV1],
    edits: &[ExistingCellEdit],
) -> Result<Option<BTreeNodeV1>, Failure> {
    let mut edits = edits.iter().peekable();
    let mut updated = Vec::with_capacity(cells.len());
    for cell in cells {
        match edits.peek().map(|edit| edit.key.as_slice().cmp(cell.key())) {
            Some(std::cmp::Ordering::Less) => return Err(Failure::TreeTopologyDamaged),
            Some(std::cmp::Ordering::Equal) => {
                if let Some(value) = &edits.next().expect("matched edit").value {
                    updated.push(BTreeNodeCellV1::leaf(cell.key().to_vec(), value.clone()));
                }
            }
            _ => updated.push(cell.clone()),
        }
    }
    if edits.next().is_some() {
        return Err(Failure::TreeTopologyDamaged);
    }
    if updated.is_empty() {
        return Ok(None);
    }
    BTreeNodeV1::leaf(family, updated, None, None)
        .map(Some)
        .map_err(Failure::NodeFormat)
}
