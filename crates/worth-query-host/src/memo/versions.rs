//! Footprint versions: for one audience, the identity of what each table,
//! row, field and declared adjacency discloses at a commit. A version is a
//! commit whose content the cell still discloses, so equal versions name
//! equal disclosed content.
//!
//! Each table and relation has its own history, shared by every later
//! commit's versions until a commit changes it. The cells a commit changed
//! there form one sorted run. Runs merge once a newer one reaches half the
//! size of its elder, so a lookup is a binary search in each of at most
//! logarithmically many runs, and an advance costs what it changed, not
//! what changed before it.
//!
//! No change is too large to follow. Past [`CELLS_KEPT`] cells, a table or
//! relation is told as one: its own cells all move to the commit. Only a
//! commit that changed it can do that. What others change never moves it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::{CommitId, EntityId, SchemaAspectId, TableId};

/// How many cells one comparison names one by one. Histories may hold twice
/// as many, counting a cell once in each run that names it.
pub(super) const CELLS_KEPT: usize = 1 << 18;

/// How many cells of one table or relation are named however many the others
/// hold, so one that filled the histories cannot take the rest cold with
/// every commit.
const CELLS_GRANTED: usize = 1 << 13;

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

/// What changed in one table or relation. The cells the schema bounds have
/// one between them, which is never collapsed.
#[derive(Default)]
struct History {
    /// Oldest first, each at least twice as long as the next.
    runs: Vec<Run>,
    /// The version of the cells no run names, once the group was collapsed.
    floor: Option<CommitId>,
}

impl History {
    fn cell(&self, cell: Cell) -> Option<CommitId> {
        self.runs
            .iter()
            .rev()
            .find_map(|run| {
                let at = run.binary_search_by_key(&cell, |(cell, _)| *cell).ok()?;
                run.get(at).map(|(_, version)| *version)
            })
            .or(self.floor)
    }

    fn held(&self) -> usize {
        self.runs.iter().map(|run| run.len()).sum()
    }

    fn collapsed(commit: CommitId) -> Self {
        Self {
            runs: Vec::new(),
            floor: Some(commit),
        }
    }

    /// This history followed by the cells of `run`.
    fn followed(&self, mut run: Run) -> Self {
        let mut runs = self.runs.clone();
        while let Some(older) = runs.pop_if(|older| older.len() < 2 * run.len()) {
            run = merged(&older, &run);
        }
        runs.push(run);
        Self {
            runs,
            floor: self.floor,
        }
    }
}

/// The disclosed content identity of every cell at one commit.
pub(crate) struct Versions {
    base: CommitId,
    histories: BTreeMap<Option<Group>, Arc<History>>,
}

impl Versions {
    pub(crate) fn fresh(base: CommitId) -> Self {
        Self {
            base,
            histories: BTreeMap::new(),
        }
    }

    pub(crate) fn cell(&self, cell: Cell) -> CommitId {
        self.histories
            .get(&cell.group())
            .and_then(|history| history.cell(cell))
            .unwrap_or(self.base)
    }

    /// How many cells the runs hold, a cell in two runs counted twice.
    pub(super) fn held(&self) -> usize {
        self.histories.values().map(|history| history.held()).sum()
    }

    /// These versions with every cell of `changed` moved to `commit`. A
    /// table or relation it does not name keeps its history as it is.
    pub(crate) fn advanced(&self, commit: CommitId, changed: &Changes) -> Self {
        let mut histories = self.histories.clone();
        let mut runs = BTreeMap::<_, Vec<_>>::new();
        for cell in &changed.cells {
            let run = runs.entry(cell.group()).or_default();
            run.push((*cell, commit));
        }
        for (group, run) in &runs {
            let history = histories.entry(*group).or_default();
            *history = Arc::new(history.followed(run.as_slice().into()));
        }
        for group in &changed.collapsed {
            histories.insert(Some(*group), Arc::new(History::collapsed(commit)));
        }
        let mut next = Self {
            base: self.base,
            histories,
        };
        next.make_room(commit, runs.into_keys().flatten());
        next
    }

    /// Collapses the largest of the groups `commit` changed until the
    /// histories fit or only granted ones are left. What this leaves alone
    /// fitted when last changed, so the histories never hold more than the
    /// bound and one grant for each declared table and relation.
    fn make_room(&mut self, commit: CommitId, changed: impl Iterator<Item = Group>) {
        let mut held = self.held();
        if held <= 2 * CELLS_KEPT {
            return;
        }
        let mut changed: Vec<_> = changed
            .filter_map(|group| Some((self.histories.get(&Some(group))?.held(), group)))
            .filter(|(size, _)| *size > CELLS_GRANTED)
            .collect();
        changed.sort_unstable();
        while held > 2 * CELLS_KEPT
            && let Some((size, group)) = changed.pop()
        {
            self.histories
                .insert(Some(group), Arc::new(History::collapsed(commit)));
            held -= size;
        }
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
