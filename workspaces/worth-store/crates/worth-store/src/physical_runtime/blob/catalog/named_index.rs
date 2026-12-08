use std::ops::Bound;

use worth_store_physical_format::{
    BTreeNodeKind, BTreeNodeV1, PersistedRecordIdentity, NAMED_BLOB_CHUNK_TREE,
    NAMED_BLOB_OBJECT_TREE,
};

use crate::physical_runtime::PhysicalRecordReader;

use super::super::BlobError;
use super::maintenance::{BTreeEdit, ExistingCellEdit};
use super::named_commit::{staged_payload, CatalogCommit, STAGED_HEADER_BYTES};
use super::named_root::read_record;
use super::PhysicalLayoutMaintenanceFailure;

const MAXIMUM_PAGE_BYTES: usize = 8 * 1024;
const MAXIMUM_HEIGHT: usize = 5;

#[derive(Clone, Copy)]
pub(super) enum NamedIndex {
    Objects,
    Chunks,
}

impl NamedIndex {
    pub(super) fn page(
        self,
        reader: &PhysicalRecordReader,
        root: Option<PersistedRecordIdentity>,
        lower: Bound<&[u8]>,
        prefix: &[u8],
        limit: usize,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>)>, BlobError> {
        let mut scan = NamedIndexPage {
            index: self,
            reader,
            lower,
            prefix,
            limit,
            rows: Vec::new(),
        };
        if let Some(root) = root.filter(|_| limit != 0) {
            scan.visit(root, None, 0)?;
        }
        Ok(scan.rows)
    }

    pub(super) fn edit_existing(
        self,
        transaction: &mut CatalogCommit<'_>,
        root: &mut Option<PersistedRecordIdentity>,
        replaced: &mut Vec<PersistedRecordIdentity>,
        edits: &[ExistingCellEdit],
    ) -> Result<(), BlobError> {
        if edits.iter().any(|edit| {
            !self.valid_key(&edit.key)
                || edit
                    .value
                    .as_ref()
                    .is_some_and(|value| value.len() != self.value_bytes())
        }) {
            return Err(BlobError::StorageUnavailable);
        }
        let reader = transaction.reader()?;
        *root = BTreeEdit {
            family_code: self.family_code(),
            maximum_bytes: MAXIMUM_PAGE_BYTES,
            superseded: None,
            read: &|record| {
                self.read_node(&reader, record)
                    .map_err(|_| PhysicalLayoutMaintenanceFailure::TreeTopologyDamaged)
            },
            append: &mut |node| stage_node(transaction, node),
        }
        .edit_existing(*root, edits, replaced)
        .map_err(|_| BlobError::StorageUnavailable)?;
        Ok(())
    }

    fn family_code(self) -> u16 {
        match self {
            Self::Objects => NAMED_BLOB_OBJECT_TREE,
            Self::Chunks => NAMED_BLOB_CHUNK_TREE,
        }
    }

    fn valid_key(self, key: &[u8]) -> bool {
        match self {
            Self::Objects => key.first().is_some_and(|&namespace| {
                (1..=128).contains(&namespace)
                    && (1..=1024).contains(&key.len().saturating_sub(1 + usize::from(namespace)))
            }),
            Self::Chunks => key.len() == 32,
        }
    }

    fn value_bytes(self) -> usize {
        match self {
            Self::Objects => 24,
            Self::Chunks => 36,
        }
    }

    pub(super) fn point(
        self,
        reader: &PhysicalRecordReader,
        mut root: Option<PersistedRecordIdentity>,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>, BlobError> {
        let mut expected = None;
        for _ in 0..MAXIMUM_HEIGHT {
            let Some(record) = root else { return Ok(None) };
            let node = self.read_node(reader, record)?;
            if expected.is_some_and(|level| node.level() != level) {
                return Err(BlobError::StorageUnavailable);
            }
            let cells = node.cells();
            if node.kind() == BTreeNodeKind::Leaf {
                return Ok(cells
                    .binary_search_by(|cell| cell.key().cmp(key))
                    .ok()
                    .and_then(|position| cells[position].leaf_value().map(<[u8]>::to_vec)));
            }
            let position = cells.partition_point(|cell| cell.key() <= key);
            root = if position == 0 {
                node.first_child()
            } else {
                cells[position - 1].child()
            };
            if root.is_none() {
                return Err(BlobError::StorageUnavailable);
            }
            expected = node.level().checked_sub(1);
        }
        Err(BlobError::StorageUnavailable)
    }

    pub(super) fn insert(
        self,
        transaction: &mut CatalogCommit<'_>,
        root: &mut Option<PersistedRecordIdentity>,
        replaced: &mut Vec<PersistedRecordIdentity>,
        key: Vec<u8>,
        value: Vec<u8>,
    ) -> Result<(), BlobError> {
        if !self.valid_key(&key) || value.len() != self.value_bytes() {
            return Err(BlobError::StorageUnavailable);
        }
        let reader = transaction.reader()?;
        let prior = self.point(&reader, *root, &key)?;
        let (next, path) = BTreeEdit {
            family_code: self.family_code(),
            maximum_bytes: MAXIMUM_PAGE_BYTES,
            superseded: prior.as_deref(),
            read: &|record| {
                self.read_node(&reader, record)
                    .map_err(|_| PhysicalLayoutMaintenanceFailure::TreeTopologyDamaged)
            },
            append: &mut |node| stage_node(transaction, node),
        }
        .insert(*root, key, value)
        .map_err(|_| BlobError::StorageUnavailable)?;
        *root = Some(next);
        replaced.extend(path.into_records());
        Ok(())
    }

    pub(super) fn read_node(
        self,
        reader: &PhysicalRecordReader,
        record: PersistedRecordIdentity,
    ) -> Result<BTreeNodeV1, BlobError> {
        let frame = read_record(
            reader,
            record,
            (MAXIMUM_PAGE_BYTES + STAGED_HEADER_BYTES) as u32,
        )?;
        let node = BTreeNodeV1::decode(staged_payload(&frame)?)
            .map_err(|_| BlobError::StorageUnavailable)?;
        if node.family_code() != self.family_code()
            || node.cells().iter().any(|cell| {
                !self.valid_key(cell.key())
                    || (node.kind() == BTreeNodeKind::Leaf
                        && cell
                            .leaf_value()
                            .is_none_or(|value| value.len() != self.value_bytes()))
            })
        {
            return Err(BlobError::StorageUnavailable);
        }
        Ok(node)
    }
}

fn stage_node(
    transaction: &mut CatalogCommit<'_>,
    node: &BTreeNodeV1,
) -> Result<PersistedRecordIdentity, PhysicalLayoutMaintenanceFailure> {
    let bytes = node
        .encode(MAXIMUM_PAGE_BYTES)
        .map_err(PhysicalLayoutMaintenanceFailure::NodeFormat)?;
    transaction
        .stage(&bytes)
        .map_err(|_| PhysicalLayoutMaintenanceFailure::TreeTopologyDamaged)
}

struct NamedIndexPage<'a> {
    index: NamedIndex,
    reader: &'a PhysicalRecordReader,
    lower: Bound<&'a [u8]>,
    prefix: &'a [u8],
    limit: usize,
    rows: Vec<(Vec<u8>, Vec<u8>)>,
}

impl NamedIndexPage<'_> {
    /// Returns whether traversal should continue into the next subtree.
    fn visit(
        &mut self,
        record: PersistedRecordIdentity,
        expected: Option<u8>,
        depth: usize,
    ) -> Result<bool, BlobError> {
        if depth >= MAXIMUM_HEIGHT {
            return Err(BlobError::StorageUnavailable);
        }
        let node = self.index.read_node(self.reader, record)?;
        if expected.is_some_and(|level| node.level() != level) {
            return Err(BlobError::StorageUnavailable);
        }
        let cells = node.cells();
        if node.kind() == BTreeNodeKind::Leaf {
            let start = cells.partition_point(|cell| match self.lower {
                Bound::Included(key) => cell.key() < key,
                Bound::Excluded(key) => cell.key() <= key,
                Bound::Unbounded => false,
            });
            for cell in &cells[start..] {
                if !cell.key().starts_with(self.prefix) || self.rows.len() == self.limit {
                    return Ok(false);
                }
                let value = cell.leaf_value().ok_or(BlobError::StorageUnavailable)?;
                self.rows.push((cell.key().to_vec(), value.to_vec()));
            }
            return Ok(self.rows.len() < self.limit);
        }
        let start = cells.partition_point(|cell| match self.lower {
            Bound::Included(key) | Bound::Excluded(key) => cell.key() <= key,
            Bound::Unbounded => false,
        });
        for index in start..=cells.len() {
            let child = if index == 0 {
                node.first_child()
            } else {
                cells[index - 1].child()
            }
            .ok_or(BlobError::StorageUnavailable)?;
            if !self.visit(child, Some(node.level() - 1), depth + 1)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
