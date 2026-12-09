//! The checkpoint image. Tree nodes are not paged one by one: the image is
//! the root's home rows, branch references and commit graph (each commit's
//! logged writes, not its rows), chunked into store pages under one index
//! page. Loading it rebuilds every head by re-applying the logged writes in
//! commit order — the same feed the live path uses, and no producer runs.

use std::sync::Arc;

use worth_id::{BranchId, CommitId, CommitSeq, HomeId, HomeIncarnation, RecoveryEpoch, Stamp};
use worth_store::{Lsn, PageRef, Store, MAX_PAGE_BYTES};
use worth_value::{
    decode_column, encode_column, ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint,
    Value, WorthBinaryValue,
};

use super::Home;
use crate::commit::{
    changes_of, feed_indexes, kind_of, kind_tag, sharing_fields, sharing_of, DbRoot,
};
use crate::git::{BranchRef, CommitGraph, CommitNode, DurabilityPolicy, Snapshot};
use crate::indexes::IndexSet;
use crate::rows::{branch_stamp, cell, LoggedWrite, RowKey, RowSpace, RowVersion};
use crate::schema::Schema;
use crate::Error;

const FAN_OUT: usize = 256;

/// One commit as the image stores it: its logged writes, not its rows.
struct ImageCommit {
    id: CommitId,
    header: ((u64, u64), (u64, (u64, u64))),
    parents: Vec<CommitId>,
    kind: u8,
    writes: Vec<LoggedWrite>,
    effects: Vec<u64>,
}

struct Image {
    incarnation: u64,
    next_branch: u64,
    home: Vec<(RowKey, ((u32, u64), Vec<Value>))>,
    branches: Vec<BranchRef>,
    commits: Vec<ImageCommit>,
}

impl Image {
    fn of(root: &DbRoot) -> Self {
        let mut nodes: Vec<&Arc<CommitNode>> = root.graph.nodes().collect();
        nodes.sort_by_key(|node| node.ordinal);
        Self {
            incarnation: root.incarnation.get(),
            next_branch: root.next_branch,
            home: root
                .home_rows
                .iter()
                .map(|(key, row)| {
                    (
                        *key,
                        (
                            (row.stamp().epoch().get(), row.stamp().seq().get()),
                            row.cell().to_vec(),
                        ),
                    )
                })
                .collect(),
            branches: root.branches.values().copied().collect(),
            commits: nodes
                .into_iter()
                .map(|node| ImageCommit {
                    id: node.id,
                    header: (
                        (node.ordinal, node.generation),
                        (node.branch.get(), (node.clock, node.undo_group)),
                    ),
                    parents: node.parents.clone(),
                    kind: kind_tag(node.kind),
                    writes: node.writes.to_vec(),
                    effects: node.effects.clone(),
                })
                .collect(),
        }
    }
}

fn put_reference(out: &mut ColumnWriter, reference: &BranchRef) -> Result<(), ValueError> {
    let (sharing, forbid, approver) = sharing_fields(reference.sharing);
    out.write(&reference.id.get())?;
    out.write(&reference.incarnation.get())?;
    out.write(&reference.movement_generation)?;
    out.write(&reference.head.to_bytes())?;
    out.write(&(sharing, (forbid, approver)))?;
    out.write(&(reference.durability == DurabilityPolicy::PowerLossDurable))?;
    out.write(&reference.redo_tip.map(|tip| tip.to_bytes()))?;
    out.write(&(reference.undo_group, (reference.clock, reference.rewinds)))?;
    out.write(&(
        reference.gesture.map(BranchId::get),
        reference.gesture_of.map(BranchId::get),
    ))
}

fn get_reference(
    input: &mut ColumnReader<'_>,
    incarnation: HomeIncarnation,
) -> Result<BranchRef, Error> {
    let id = BranchId::new(input.read()?);
    let _written_under: u64 = input.read()?;
    let movement_generation = input.read()?;
    let head = CommitId::from_bytes(input.read()?);
    let (sharing, (forbid, approver)): (u8, (bool, bool)) = input.read()?;
    let durable: bool = input.read()?;
    let redo_tip: Option<[u8; 32]> = input.read()?;
    let (undo_group, (clock, rewinds)): (u64, (u64, u64)) = input.read()?;
    let (gesture, gesture_of): (Option<u64>, Option<u64>) = input.read()?;
    Ok(BranchRef {
        id,
        incarnation,
        movement_generation,
        head,
        sharing: sharing_of(sharing, forbid, approver)?,
        durability: if durable {
            DurabilityPolicy::PowerLossDurable
        } else {
            DurabilityPolicy::MemoryOnly
        },
        redo_tip: redo_tip.map(CommitId::from_bytes),
        undo_group,
        clock,
        rewinds,
        gesture: gesture.map(BranchId::new),
        gesture_of: gesture_of.map(BranchId::new),
    })
}

fn corrupt(what: &'static str) -> ValueError {
    ValueError::OutOfRange { what }
}

impl WorthBinaryValue for Image {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.image", 1);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&(self.incarnation, self.next_branch))?;
        out.write(&self.home)?;
        out.write(&(self.branches.len() as u64))?;
        for reference in &self.branches {
            put_reference(out, reference)?;
        }
        out.write(&(self.commits.len() as u64))?;
        for commit in &self.commits {
            out.write(&commit.id.to_bytes())?;
            out.write(&commit.header)?;
            out.write(
                &commit
                    .parents
                    .iter()
                    .map(|parent| parent.to_bytes())
                    .collect::<Vec<_>>(),
            )?;
            out.write(&commit.kind)?;
            out.write(&commit.writes)?;
            out.write(&commit.effects)?;
        }
        Ok(())
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        let (incarnation, next_branch) = input.read()?;
        let home = input.read()?;
        let mut branches = Vec::new();
        for _ in 0..input.read::<u64>()? {
            branches.push(
                get_reference(input, HomeIncarnation::new(incarnation))
                    .map_err(|_| corrupt("branch reference"))?,
            );
        }
        let mut commits = Vec::new();
        for _ in 0..input.read::<u64>()? {
            commits.push(ImageCommit {
                id: CommitId::from_bytes(input.read()?),
                header: input.read()?,
                parents: input
                    .read::<Vec<[u8; 32]>>()?
                    .into_iter()
                    .map(CommitId::from_bytes)
                    .collect(),
                kind: input.read()?,
                writes: input.read()?,
                effects: input.read()?,
            });
        }
        Ok(Self {
            incarnation,
            next_branch,
            home,
            branches,
            commits,
        })
    }
}

fn load_root(schema: &Schema, home: HomeId, image: Image) -> Result<DbRoot, Error> {
    let mut home_rows = RowSpace::default();
    home_rows.restore(image.home.into_iter().map(|(key, ((epoch, seq), fields))| {
        (
            key,
            RowVersion::new(
                Stamp::new(RecoveryEpoch::new(epoch), CommitSeq::new(seq)),
                cell(fields),
            ),
        )
    }));
    let branches = image
        .branches
        .into_iter()
        .map(|reference| (reference.id, reference))
        .collect();
    let mut graph = CommitGraph::default();
    for commit in image.commits {
        let ((ordinal, generation), (branch, (clock, undo_group))) = commit.header;
        let snapshot = match commit.parents.first() {
            None => Snapshot {
                rows: RowSpace::default(),
                indexes: IndexSet::new(schema)?,
            },
            Some(parent) => {
                let base = graph.get(*parent)?.snapshot.clone();
                let changes = changes_of(&base.rows, &commit.writes);
                let mut rows = base.rows.clone();
                rows.apply(&changes, branch_stamp(clock));
                let indexes = feed_indexes(schema, base.indexes, (&base.rows, &rows), &changes)?;
                Snapshot { rows, indexes }
            }
        };
        graph.insert(CommitNode {
            id: commit.id,
            ordinal,
            parents: commit.parents,
            generation,
            branch: BranchId::new(branch),
            clock,
            kind: kind_of(commit.kind)?,
            undo_group,
            writes: Arc::from(commit.writes),
            effects: commit.effects,
            snapshot,
        });
    }
    let incarnation = HomeIncarnation::new(image.incarnation);
    Ok(DbRoot {
        home,
        home_rows,
        branches,
        graph,
        incarnation,
        next_branch: image.next_branch,
    })
}

/// Writes `bytes` as leaf pages under index pages; answers the top page.
fn write_pages(store: &Store, bytes: &[u8]) -> Result<PageRef, Error> {
    let pages = store.pages();
    let mut level: Vec<PageRef> = Vec::new();
    for chunk in bytes.chunks(MAX_PAGE_BYTES) {
        level.push(pages.write(chunk, &[])?);
    }
    let length = (bytes.len() as u64).to_le_bytes();
    loop {
        let parents: Result<Vec<PageRef>, Error> = level
            .chunks(FAN_OUT)
            .map(|group| Ok(pages.write(&length, group)?))
            .collect();
        level = parents?;
        if level.len() <= 1 {
            return level
                .pop()
                .map_or_else(|| Ok(pages.write(&length, &[])?), Ok);
        }
    }
}

fn read_pages(store: &Store, top: PageRef) -> Result<Vec<u8>, Error> {
    let pages = store.pages();
    let mut level = vec![top];
    let mut bytes = Vec::new();
    while let Some(page) = level.pop() {
        let children = pages.children(page)?;
        if children.is_empty() {
            bytes.extend_from_slice(&pages.read(page)?);
        } else {
            level.extend(children.into_iter().rev());
        }
    }
    Ok(bytes)
}

/// The root a store's checkpoint holds, or `None` when it has none.
pub(crate) fn load(
    store: &Store,
    schema: &Schema,
    roots: &[PageRef],
) -> Result<Option<DbRoot>, Error> {
    let Some(top) = roots.first() else {
        return Ok(None);
    };
    let pages = store.pages();
    let length = u64::from_le_bytes(
        pages.read(*top)?[..8]
            .try_into()
            .map_err(|_| Error::Corrupt("image index page"))?,
    );
    let bytes = read_pages(store, *top)?;
    if bytes.len() as u64 != length {
        return Err(Error::Corrupt("image length"));
    }
    load_root(schema, store.home(), decode_column::<Image>(&bytes)?).map(Some)
}

/// Seeds a fresh store on `media` with `root` as its checkpoint.
pub(crate) fn seed(
    media: std::sync::Arc<dyn worth_store::Media>,
    config: &super::HomeConfig,
    root: &DbRoot,
) -> Result<(), Error> {
    let (store, recovery) = Store::open_shared(media, config.store())?;
    if !recovery.records().is_empty() || !recovery.roots().is_empty() {
        return Err(Error::Schema("an environment fork needs empty media"));
    }
    let top = write_pages(&store, &encode_column(&Image::of(root))?.into_vec())?;
    store.checkpoint(&[top], store.last_lsn())?;
    Ok(())
}

impl Home {
    /// Writes the current root as the store's checkpoint and retires the
    /// WAL it covers. Holds the writer lock so the image is exactly the
    /// records through its LSN.
    pub fn checkpoint(&self) -> Result<u64, Error> {
        let writer = self.writer()?;
        let lsn = self.shared.store.last_lsn();
        let bytes = encode_column(&Image::of(&writer.root))?.into_vec();
        let top = write_pages(&self.shared.store, &bytes)?;
        self.shared.store.checkpoint(&[top], Lsn::new(lsn.get()))?;
        drop(writer);
        Ok(lsn.get())
    }
}
