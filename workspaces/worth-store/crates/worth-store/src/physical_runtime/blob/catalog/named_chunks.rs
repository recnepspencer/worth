use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    BlobTreeEntryV1, BlobTreeNodeKind, BlobTreeNodeV1, PersistedRecordIdentity,
};

use crate::physical_runtime::PhysicalRecordReader;

use super::super::{tree::BlobTreeBuilder, BlobError};
use super::named_commit::{staged_payload, CatalogCommit, STAGED_HEADER_BYTES};
use super::named_manifest::ChunkTreeRoot;
use super::named_root::read_record;

type Failure = BlobError;

pub(super) fn build_tree(
    transaction: &mut CatalogCommit<'_>,
    chunks: Vec<BlobTreeEntryV1>,
) -> Result<Option<ChunkTreeRoot>, Failure> {
    if chunks.is_empty() {
        return Ok(None);
    }
    let store = transaction.reader()?.store_identity().bytes();
    let session = super::super::random_nonzero_identity().ok_or(Failure::StorageUnavailable)?;
    let mut tree = BlobTreeBuilder::new(store, session);
    let mut writer = |node: BlobTreeNodeV1, _| transaction.stage(&node.encode());
    for entry in chunks {
        tree.push(entry, &mut writer)
            .map_err(|_| Failure::StorageUnavailable)?;
    }
    let root = tree
        .finish(&mut writer)
        .map_err(|_| Failure::StorageUnavailable)?;
    Ok(Some(ChunkTreeRoot {
        record: root.record,
        digest: root.frame_digest,
        session,
    }))
}

pub(super) fn chunk_at(
    reader: &PhysicalRecordReader,
    root: ChunkTreeRoot,
    size: u64,
    mut offset: u64,
) -> Result<BlobTreeEntryV1, Failure> {
    let mut cursor = TreeCursor::root(root, size);
    for _ in 0..BlobTreeBuilder::maximum_levels() {
        let node = cursor.read(reader)?;
        let mut selected = None;
        for &entry in node.entries() {
            if offset < entry.covered_bytes() {
                selected = Some(entry);
                break;
            }
            offset -= entry.covered_bytes();
        }
        let entry = selected.ok_or(Failure::StorageUnavailable)?;
        if node.occurrence().kind() == BlobTreeNodeKind::Leaf {
            return Ok(entry);
        }
        cursor = cursor.child(&node, entry)?;
    }
    Err(Failure::StorageUnavailable)
}

pub(super) fn visit_chunks(
    reader: &PhysicalRecordReader,
    root: ChunkTreeRoot,
    size: u64,
    nodes: &mut Vec<PersistedRecordIdentity>,
    visit: &mut dyn FnMut(BlobTreeEntryV1) -> Result<(), Failure>,
) -> Result<(), Failure> {
    visit_tree(reader, TreeCursor::root(root, size), nodes, visit)
}

fn visit_tree(
    reader: &PhysicalRecordReader,
    cursor: TreeCursor,
    nodes: &mut Vec<PersistedRecordIdentity>,
    visit: &mut dyn FnMut(BlobTreeEntryV1) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let node = cursor.read(reader)?;
    nodes.push(cursor.record);
    for &entry in node.entries() {
        if node.occurrence().kind() == BlobTreeNodeKind::Leaf {
            visit(entry)?;
        } else {
            visit_tree(reader, cursor.child(&node, entry)?, nodes, visit)?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct TreeCursor {
    record: PersistedRecordIdentity,
    digest: [u8; 32],
    session: [u8; 16],
    covered: u64,
    level: Option<u8>,
}

impl TreeCursor {
    fn root(root: ChunkTreeRoot, size: u64) -> Self {
        Self {
            record: root.record,
            digest: root.digest,
            session: root.session,
            covered: size,
            level: None,
        }
    }

    fn child(self, parent: &BlobTreeNodeV1, entry: BlobTreeEntryV1) -> Result<Self, Failure> {
        let level = parent
            .occurrence()
            .level()
            .checked_sub(1)
            .ok_or(Failure::StorageUnavailable)?;
        Ok(Self {
            record: entry.record(),
            digest: entry.digest(),
            covered: entry.covered_bytes(),
            level: Some(level),
            ..self
        })
    }

    fn read(self, reader: &PhysicalRecordReader) -> Result<BlobTreeNodeV1, Failure> {
        let max = (BlobTreeNodeV1::maximum_encoded_bytes() + STAGED_HEADER_BYTES) as u32;
        let frame = read_record(reader, self.record, max)?;
        let bytes = staged_payload(&frame)?;
        let node = BlobTreeNodeV1::decode(bytes).map_err(|_| Failure::StorageUnavailable)?;
        let occurrence = node.occurrence();
        let digest = match self.level {
            None => Sha256::digest(bytes).into(),
            Some(_) => node.canonical_digest(),
        };
        if digest != self.digest
            || occurrence.store() != reader.store_identity().bytes()
            || occurrence.session() != self.session
            || node.covered_bytes() != self.covered
            || usize::from(occurrence.level()) >= BlobTreeBuilder::maximum_levels()
            || self.level.is_some_and(|level| level != occurrence.level())
        {
            return Err(Failure::StorageUnavailable);
        }
        Ok(node)
    }
}
