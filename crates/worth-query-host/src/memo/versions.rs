//! Footprint versions: for one audience, the identity of what each table,
//! row, field and declared adjacency discloses at a commit. A version is a
//! commit whose content the cell still discloses, so equal versions name
//! equal disclosed content.
//!
//! The cells a commit changed form one sorted run, shared by every later
//! commit's versions. Runs merge once a newer one reaches half the size of
//! its elder, so a lookup is a binary search over logarithmically many runs
//! and an advance costs what it changed, not what changed before it.
//!
//! No change is too large to follow. Past [`CELLS_KEPT`] cells, the table or
//! relation naming the most is told as one: its own cells all move to the
//! commit, and every other table and relation keeps its versions.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::{CommitId, EntityId, SchemaAspectId, TableId};

/// How many cells one audience's versions name one by one.
pub(super) const CELLS_KEPT: usize = 1 << 18;

/// One thing a footprint names. Relation kinds and field aspects may have
/// the same numeric id.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Cell {
    Table(TableId),
    /// One field aspect across every row of its table.
    Column(TableId, SchemaAspectId),
    Adjacency(u32),
    Row(EntityId),
    Field(EntityId, SchemaAspectId),
    Incident(u32, EntityId),
}

/// The cells told as one when there are too many to name.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Group {
    Rows(TableId),
    Owners(u32),
}

impl Cell {
    /// `None` for a cell the schema bounds, which is always named.
    fn group(self) -> Option<Group> {
        match self {
            Self::Table(_) | Self::Column(_, _) | Self::Adjacency(_) => None,
            Self::Row(row) | Self::Field(row, _) => Some(Group::Rows(row.table())),
            Self::Incident(kind, _) => Some(Group::Owners(kind)),
        }
    }
}

/// The groups of `cells` to tell as one, largest first, until at most half
/// of `kept` cells are named, so the next collapse is as far away.
fn oversized(cells: impl Iterator<Item = Cell>, kept: usize) -> BTreeSet<Group> {
    let (mut named, mut sizes) = (0_usize, BTreeMap::<Group, usize>::new());
    for cell in cells {
        named += 1;
        if let Some(group) = cell.group() {
            *sizes.entry(group).or_default() += 1;
        }
    }
    let mut collapsed = BTreeSet::new();
    while named > kept / 2 {
        let Some((group, size)) = sizes
            .iter()
            .map(|(group, size)| (*group, *size))
            .max_by_key(|(group, size)| (*size, std::cmp::Reverse(*group)))
        else {
            break;
        };
        sizes.remove(&group);
        named -= size;
        collapsed.insert(group);
    }
    collapsed
}

/// The disclosed cells that differ between two commits, gathered as a paged
/// diff hands them over and never more than [`CELLS_KEPT`] of them at once.
#[derive(Default)]
pub(crate) struct Changes {
    cells: BTreeSet<Cell>,
    collapsed: BTreeSet<Group>,
}

impl Changes {
    /// A field change also moves its row, its table and its column.
    pub(crate) fn field(&mut self, entity: EntityId, aspect: SchemaAspectId) {
        self.cells.insert(Cell::Table(entity.table()));
        self.cells.insert(Cell::Column(entity.table(), aspect));
        self.note(Cell::Row(entity));
        self.note(Cell::Field(entity, aspect));
    }

    pub(crate) fn note(&mut self, cell: Cell) {
        if (cell.group()).is_some_and(|group| self.collapsed.contains(&group)) {
            return;
        }
        self.cells.insert(cell);
        if self.cells.len() > CELLS_KEPT {
            self.collapsed
                .extend(oversized(self.cells.iter().copied(), CELLS_KEPT));
            let collapsed = &self.collapsed;
            self.cells
                .retain(|cell| (cell.group()).is_none_or(|group| !collapsed.contains(&group)));
        }
    }

    /// Every owner of `kind` moved, or too many to name.
    pub(crate) fn all_owners(&mut self, kind: u32) {
        let group = Group::Owners(kind);
        self.collapsed.insert(group);
        self.cells.retain(|cell| cell.group() != Some(group));
    }
}

/// Cells ascending, each with its version.
type Run = Arc<[(Cell, CommitId)]>;

/// The disclosed content identity of every cell at one commit.
pub(crate) struct Versions {
    base: CommitId,
    /// Oldest first, each at least twice as long as the next.
    runs: Vec<Run>,
    /// The version of each collapsed group's cells that no run names.
    floors: BTreeMap<Group, CommitId>,
}

impl Versions {
    pub(crate) fn fresh(base: CommitId) -> Self {
        Self {
            base,
            runs: Vec::new(),
            floors: BTreeMap::new(),
        }
    }

    pub(crate) fn cell(&self, cell: Cell) -> CommitId {
        self.runs
            .iter()
            .rev()
            .find_map(|run| {
                let at = run.binary_search_by_key(&cell, |(cell, _)| *cell).ok()?;
                run.get(at).map(|(_, version)| *version)
            })
            .or_else(|| self.floors.get(&cell.group()?).copied())
            .unwrap_or(self.base)
    }

    /// How many cells the runs hold, a cell in two runs counted twice.
    pub(super) fn held(&self) -> usize {
        self.runs.iter().map(|run| run.len()).sum()
    }

    /// These versions with every cell of `changed` moved to `commit`.
    pub(crate) fn advanced(&self, commit: CommitId, changed: &Changes) -> Self {
        let mut next = Self {
            base: self.base,
            runs: self.runs.clone(),
            floors: self.floors.clone(),
        };
        next.push(changed.cells.iter().map(|cell| (*cell, commit)).collect());
        next.collapse(commit, &changed.collapsed);
        if next.held() > 2 * CELLS_KEPT {
            next.merge_all();
            if next.held() > CELLS_KEPT {
                let cells = next.runs.iter().flat_map(|run| run.iter());
                let groups = oversized(cells.map(|(cell, _)| *cell), CELLS_KEPT);
                next.collapse(commit, &groups);
            }
        }
        next
    }

    fn push(&mut self, mut run: Run) {
        if run.is_empty() {
            return;
        }
        while let Some(older) = self.runs.pop_if(|older| older.len() < 2 * run.len()) {
            run = merged(&older, &run);
        }
        self.runs.push(run);
    }

    fn merge_all(&mut self) {
        let runs = std::mem::take(&mut self.runs);
        self.runs.extend(
            runs.into_iter()
                .reduce(|older, newer| merged(&older, &newer)),
        );
    }

    /// Tells every cell of `groups` as changed at `commit`.
    fn collapse(&mut self, commit: CommitId, groups: &BTreeSet<Group>) {
        if groups.is_empty() {
            return;
        }
        self.merge_all();
        for run in &mut self.runs {
            *run = (run.iter().copied())
                .filter(|(cell, _)| cell.group().is_none_or(|group| !groups.contains(&group)))
                .collect();
        }
        self.floors
            .extend(groups.iter().map(|group| (*group, commit)));
    }
}

// Neither may be copied whole: later versions share runs. A `Clone` impl
// makes the type match both impls below, and its line ambiguous.
const _: fn() = || {
    trait NeverClone<Marker> {
        fn sealed() {}
    }
    impl<T> NeverClone<()> for T {}
    impl<T: Clone> NeverClone<u8> for T {}
    let _ = <Versions as NeverClone<_>>::sealed;
    let _ = <Changes as NeverClone<_>>::sealed;
};

/// Both runs as one, `newer` deciding a cell they share.
fn merged(older: &Run, newer: &Run) -> Run {
    let mut cells: BTreeMap<_, _> = older.iter().copied().collect();
    cells.extend(newer.iter().copied());
    cells.into_iter().collect()
}
