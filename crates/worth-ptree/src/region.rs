//! Regions watched by identity, found by the rows that move through them.
//! The caller's [`RegionLaw`] says what a region and a row image are; the
//! index knows only how to order, summarize and prune them.

use std::fmt::Debug;

use crate::edit::Edit;
use crate::store::{HeapNodeStore, NodeStore};
use crate::summary::Summary;
use crate::tree::PTree;

/// What a watched region is and which rows lie in it.
///
/// `join` must be associative, and `may_enter` must answer true for every
/// summary above a region that [`holds`](Self::holds) the image or that
/// [`crosses`](Self::crosses) on it. A change crosses no region that holds
/// neither of its images.
// v2-guard: law-trait
pub trait RegionLaw: Clone + Debug + Eq + Send + Sync + 'static {
    /// Sort position. Regions near each other should be asked together.
    type Place: Ord + Clone + Debug + Send + Sync;
    type Region: Eq + Clone + Debug + Send + Sync;
    type Image: Eq + Clone + Debug + Send + Sync;
    /// Conservative summary of a subtree of regions.
    type Cover: Clone + Send + Sync;

    fn place(region: &Self::Region) -> Self::Place;
    fn cover(region: &Self::Region) -> Self::Cover;
    fn join(a: &Self::Cover, b: &Self::Cover) -> Self::Cover;
    /// May over-report. Must never miss.
    fn may_enter(image: &Self::Image, cover: &Self::Cover) -> bool;
    /// Exact. Whether the row at `image` lies in `region`.
    fn holds(image: &Self::Image, region: &Self::Region) -> bool;
    /// Exact. Whether replacing `before` with `after` can change the read.
    fn crosses(
        before: Option<&Self::Image>,
        after: Option<&Self::Image>,
        region: &Self::Region,
    ) -> bool;
}

/// Both images of one changed row, so no caller can name only where the
/// row went.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Crossing<L: RegionLaw> {
    pub before: Option<L::Image>,
    pub after: Option<L::Image>,
}

impl<L: RegionLaw> Crossing<L> {
    /// Whether the change can alter what a read of `region` answers.
    pub fn crosses(&self, region: &L::Region) -> bool {
        L::crosses(self.before.as_ref(), self.after.as_ref(), region)
    }

    /// Whether either image lies in `region`, moved or not.
    pub fn touches(&self, region: &L::Region) -> bool {
        self.images().any(|image| L::holds(image, region))
    }

    fn images(&self) -> impl Iterator<Item = &L::Image> {
        self.before.iter().chain(&self.after)
    }
}

/// The join of every region below a node; `None` below no region.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegionCover<L: RegionLaw>(Option<L::Cover>);

impl<L: RegionLaw> RegionCover<L> {
    /// A summary decoded from a page.
    pub fn new(cover: L::Cover) -> Self {
        Self(Some(cover))
    }

    pub fn get(&self) -> Option<&L::Cover> {
        self.0.as_ref()
    }
}

impl<L: RegionLaw, K> Summary<K, L::Region> for RegionCover<L> {
    fn empty() -> Self {
        Self(None)
    }

    fn entry(_: &K, region: &L::Region) -> Self {
        Self(Some(L::cover(region)))
    }

    fn combine(&self, right: &Self) -> Self {
        Self(match (&self.0, &right.0) {
            (Some(a), Some(b)) => Some(L::join(a, b)),
            (a, b) => a.clone().or_else(|| b.clone()),
        })
    }
}

/// A region put under an identity, or one taken away. The removal names
/// the region, whose place finds it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegionEdit<L: RegionLaw, Id> {
    Put(Id, L::Region),
    Remove(Id, L::Region),
}

type Key<L, Id> = (<L as RegionLaw>::Place, Id);
type Region<L> = <L as RegionLaw>::Region;

/// Watched regions by identity, each keyed by its place.
#[derive(Clone)]
pub struct RegionIndex<L: RegionLaw, Id, N = HeapNodeStore>
where
    N: NodeStore<Key<L, Id>, Region<L>, RegionCover<L>>,
{
    tree: PTree<Key<L, Id>, Region<L>, RegionCover<L>, N>,
}

impl<L, Id, N> RegionIndex<L, Id, N>
where
    L: RegionLaw,
    Id: Ord + Clone,
    N: NodeStore<Key<L, Id>, Region<L>, RegionCover<L>> + Clone,
{
    pub fn new(store: N) -> Self {
        Self::from_tree(PTree::new(store))
    }

    /// The index whose regions `tree` holds, such as one reopened with
    /// [`PTree::from_cold_root`].
    pub fn from_tree(tree: PTree<Key<L, Id>, Region<L>, RegionCover<L>, N>) -> Self {
        Self { tree }
    }

    /// The tree underneath, for its summary and root handle.
    pub fn tree(&self) -> &PTree<Key<L, Id>, Region<L>, RegionCover<L>, N> {
        &self.tree
    }

    pub fn len(&self) -> usize {
        self.tree.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tree.is_empty()
    }

    /// Apply in order. The last edit per (place, identity) wins.
    pub fn edit_batch(
        &self,
        edits: impl IntoIterator<Item = RegionEdit<L, Id>>,
    ) -> Result<Self, N::Error> {
        let edits = edits.into_iter().map(|edit| match edit {
            RegionEdit::Put(id, region) => Edit::Put((L::place(&region), id), region),
            RegionEdit::Remove(id, region) => Edit::Remove((L::place(&region), id)),
        });
        self.tree.edit_batch(edits).map(Self::from_tree)
    }

    /// Calls `each` once for every region whose answer `change` can alter.
    /// Returns the nodes entered.
    pub fn crossed(
        &self,
        change: &Crossing<L>,
        each: impl FnMut(&Id, &L::Region),
    ) -> Result<usize, N::Error> {
        self.asked(change, |region| change.crosses(region), each)
    }

    /// Calls `each` once for every region that holds either image, even if
    /// the image did not move. Returns the nodes entered.
    pub fn touched(
        &self,
        change: &Crossing<L>,
        each: impl FnMut(&Id, &L::Region),
    ) -> Result<usize, N::Error> {
        self.asked(change, |region| change.touches(region), each)
    }

    /// One descent for both images, so no region is offered twice.
    fn asked(
        &self,
        change: &Crossing<L>,
        exact: impl Fn(&L::Region) -> bool,
        mut each: impl FnMut(&Id, &L::Region),
    ) -> Result<usize, N::Error> {
        self.tree.visit(
            ..,
            |cover| {
                cover
                    .get()
                    .is_some_and(|cover| change.images().any(|image| L::may_enter(image, cover)))
            },
            |(_, id), region| {
                if exact(region) {
                    each(id, region);
                }
            },
        )
    }
}
