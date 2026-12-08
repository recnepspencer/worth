//! Copy-on-write B-tree insertion. The caller supplies the protected node
//! reader and the transaction that stages each replacement page.

use worth_store_physical_format::{
    BTreeNodeCellV1, BTreeNodeDenial, BTreeNodeKind, BTreeNodeV1, PersistedRecordIdentity,
};

use super::{
    leaf_cells::{write_leaf_cell, LeafCellWrite},
    replacements::ReplacementPath,
    PhysicalLayoutMaintenanceFailure, MAXIMUM_HEIGHT,
};

mod existing;
mod split;
pub(in crate::physical_runtime::blob::catalog) use existing::ExistingCellEdit;

type ReadNode<'a> =
    dyn Fn(PersistedRecordIdentity) -> Result<BTreeNodeV1, PhysicalLayoutMaintenanceFailure> + 'a;
type AppendNode<'a> = dyn FnMut(&BTreeNodeV1) -> Result<PersistedRecordIdentity, PhysicalLayoutMaintenanceFailure>
    + 'a;

pub(in crate::physical_runtime::blob::catalog) struct BTreeEdit<'a> {
    pub(in crate::physical_runtime::blob::catalog) family_code: u16,
    pub(in crate::physical_runtime::blob::catalog) maximum_bytes: usize,
    pub(in crate::physical_runtime::blob::catalog) superseded: Option<&'a [u8]>,
    pub(in crate::physical_runtime::blob::catalog) read: &'a ReadNode<'a>,
    pub(in crate::physical_runtime::blob::catalog) append: &'a mut AppendNode<'a>,
}

struct InsertedNode {
    root: PersistedRecordIdentity,
    level: u8,
    split: Option<(Vec<u8>, PersistedRecordIdentity)>,
    changed: bool,
    replaced: ReplacementPath,
}

impl BTreeEdit<'_> {
    pub(in crate::physical_runtime::blob::catalog) fn insert(
        &mut self,
        root: Option<PersistedRecordIdentity>,
        key: Vec<u8>,
        value: Vec<u8>,
    ) -> Result<(PersistedRecordIdentity, ReplacementPath), PhysicalLayoutMaintenanceFailure> {
        let Some(root) = root else {
            let node = BTreeNodeV1::leaf(
                self.family_code,
                vec![BTreeNodeCellV1::leaf(key, value)],
                None,
                None,
            )
            .map_err(PhysicalLayoutMaintenanceFailure::NodeFormat)?;
            return Ok(((self.append)(&node)?, ReplacementPath::empty()));
        };
        let result = self.insert_at(root, &key, &value, None, 0)?;
        let root = if let Some((separator, right)) = result.split {
            if result.level + 1 >= MAXIMUM_HEIGHT {
                return Err(PhysicalLayoutMaintenanceFailure::TreeHeightLimit);
            }
            let root = BTreeNodeV1::interior(
                self.family_code,
                result.level + 1,
                result.root,
                vec![BTreeNodeCellV1::interior(separator, right)],
                None,
                None,
            )
            .map_err(PhysicalLayoutMaintenanceFailure::NodeFormat)?;
            (self.append)(&root)?
        } else {
            result.root
        };
        Ok((root, result.replaced))
    }

    fn insert_at(
        &mut self,
        record: PersistedRecordIdentity,
        key: &[u8],
        value: &[u8],
        expected_level: Option<u8>,
        depth: u8,
    ) -> Result<InsertedNode, PhysicalLayoutMaintenanceFailure> {
        if depth >= MAXIMUM_HEIGHT {
            return Err(PhysicalLayoutMaintenanceFailure::TreeHeightLimit);
        }
        let node = (self.read)(record)?;
        if expected_level.is_some_and(|level| node.level() != level) {
            return Err(PhysicalLayoutMaintenanceFailure::TreeTopologyDamaged);
        }
        match node.kind() {
            BTreeNodeKind::Leaf => self.insert_leaf(record, node, key, value),
            BTreeNodeKind::Interior => self.insert_interior(record, node, key, value, depth),
        }
    }

    fn insert_leaf(
        &mut self,
        old_record: PersistedRecordIdentity,
        node: BTreeNodeV1,
        key: &[u8],
        value: &[u8],
    ) -> Result<InsertedNode, PhysicalLayoutMaintenanceFailure> {
        let mut cells = node.cells().to_vec();
        if write_leaf_cell(&mut cells, key, value, self.superseded)? == LeafCellWrite::Unchanged {
            return Ok(InsertedNode {
                root: old_record,
                level: 0,
                split: None,
                changed: false,
                replaced: ReplacementPath::empty(),
            });
        }
        let candidate = BTreeNodeV1::leaf(self.family_code, cells.clone(), None, None)
            .map_err(PhysicalLayoutMaintenanceFailure::NodeFormat)?;
        if candidate.encode(self.maximum_bytes).is_ok() {
            return Ok(InsertedNode {
                root: (self.append)(&candidate)?,
                level: 0,
                split: None,
                changed: true,
                replaced: ReplacementPath::one(old_record),
            });
        }
        let split_at = split::boundary(&cells, self.maximum_bytes, BTreeNodeKind::Leaf).ok_or(
            PhysicalLayoutMaintenanceFailure::NodeFormat(BTreeNodeDenial::NodeTooLarge),
        )?;
        let right_cells = cells.split_off(split_at);
        let separator = right_cells[0].key().to_vec();
        let left = BTreeNodeV1::leaf(self.family_code, cells, None, None)
            .map_err(PhysicalLayoutMaintenanceFailure::NodeFormat)?;
        let right = BTreeNodeV1::leaf(self.family_code, right_cells, None, None)
            .map_err(PhysicalLayoutMaintenanceFailure::NodeFormat)?;
        let left_record = (self.append)(&left)?;
        let right_record = (self.append)(&right)?;
        Ok(InsertedNode {
            root: left_record,
            level: 0,
            split: Some((separator, right_record)),
            changed: true,
            replaced: ReplacementPath::one(old_record),
        })
    }

    fn insert_interior(
        &mut self,
        old_record: PersistedRecordIdentity,
        node: BTreeNodeV1,
        key: &[u8],
        value: &[u8],
        depth: u8,
    ) -> Result<InsertedNode, PhysicalLayoutMaintenanceFailure> {
        let level = node.level();
        let mut first_child = node
            .first_child()
            .ok_or(PhysicalLayoutMaintenanceFailure::TreeTopologyDamaged)?;
        let mut cells = node.cells().to_vec();
        let position = cells.partition_point(|cell| cell.key() <= key);
        let selected_child = if position == 0 {
            first_child
        } else {
            cells[position - 1]
                .child()
                .ok_or(PhysicalLayoutMaintenanceFailure::TreeTopologyDamaged)?
        };
        let inserted = self.insert_at(selected_child, key, value, Some(level - 1), depth + 1)?;
        if !inserted.changed {
            return Ok(InsertedNode {
                root: old_record,
                level,
                split: None,
                changed: false,
                replaced: ReplacementPath::empty(),
            });
        }
        let mut replaced = inserted.replaced;
        replaced.push(old_record);
        if position == 0 {
            first_child = inserted.root;
        } else {
            let separator = cells[position - 1].key().to_vec();
            cells[position - 1] = BTreeNodeCellV1::interior(separator, inserted.root);
        }
        if let Some((separator, right)) = inserted.split {
            cells.insert(position, BTreeNodeCellV1::interior(separator, right));
        }
        let candidate = BTreeNodeV1::interior(
            self.family_code,
            level,
            first_child,
            cells.clone(),
            None,
            None,
        )
        .map_err(PhysicalLayoutMaintenanceFailure::NodeFormat)?;
        if candidate.encode(self.maximum_bytes).is_ok() {
            return Ok(InsertedNode {
                root: (self.append)(&candidate)?,
                level,
                split: None,
                changed: true,
                replaced,
            });
        }
        if cells.len() < 3 {
            return Err(PhysicalLayoutMaintenanceFailure::TreeHeightLimit);
        }
        let split_at = split::boundary(&cells, self.maximum_bytes, BTreeNodeKind::Interior).ok_or(
            PhysicalLayoutMaintenanceFailure::NodeFormat(BTreeNodeDenial::NodeTooLarge),
        )?;
        let right_cells = cells.split_off(split_at + 1);
        let promoted = cells.pop().expect("interior split has a middle cell");
        let separator = promoted.key().to_vec();
        let right_first = promoted
            .child()
            .ok_or(PhysicalLayoutMaintenanceFailure::TreeTopologyDamaged)?;
        let left = BTreeNodeV1::interior(self.family_code, level, first_child, cells, None, None)
            .map_err(PhysicalLayoutMaintenanceFailure::NodeFormat)?;
        let right = BTreeNodeV1::interior(
            self.family_code,
            level,
            right_first,
            right_cells,
            None,
            None,
        )
        .map_err(PhysicalLayoutMaintenanceFailure::NodeFormat)?;
        Ok(InsertedNode {
            root: (self.append)(&left)?,
            level,
            split: Some((separator, (self.append)(&right)?)),
            changed: true,
            replaced,
        })
    }
}
