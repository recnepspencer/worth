//! A three-level page tree written the way a path-copying store writes:
//! replacing a leaf writes a new leaf, a new inner page and a new root, and
//! shares every other page with the version before it.

use std::sync::Arc;

use dst_court::Rng;
use worth_store::{Error, PageRef, RootPin, Store};

use super::{crashed, Crashed};

const INNERS: usize = 3;
/// Leaves under each inner page.
const LEAVES: usize = 4;

/// One page as it was written.
#[derive(Clone)]
struct Page {
    at: PageRef,
    bytes: Arc<[u8]>,
    children: Vec<PageRef>,
}

impl Page {
    fn write(store: &Store, bytes: Vec<u8>, children: Vec<PageRef>) -> Result<Self, Error> {
        Ok(Self {
            at: store.pages().write(&bytes, &children)?,
            bytes: bytes.into(),
            children,
        })
    }

    fn leaf(store: &Store, rng: &mut Rng) -> Result<Self, Error> {
        let len = rng.range(200, 3_500);
        Self::write(store, rng.bytes(len as usize), Vec::new())
    }

    fn above(store: &Store, rng: &mut Rng, children: &[Page]) -> Result<Self, Error> {
        let children = children.iter().map(|page| page.at).collect();
        Self::write(store, rng.bytes(64), children)
    }
}

/// Every page of one version, the root first.
#[derive(Clone)]
pub(super) struct Snapshot(Vec<Page>);

impl Snapshot {
    pub(super) fn root(&self) -> PageRef {
        self.0[0].at
    }

    pub(super) fn pages(&self) -> impl Iterator<Item = PageRef> + '_ {
        self.0.iter().map(|page| page.at)
    }

    pub(super) fn page_bytes(&self) -> impl Iterator<Item = (PageRef, Arc<[u8]>)> + '_ {
        self.0.iter().map(|page| (page.at, page.bytes.clone()))
    }

    /// The store answers every page of this version with the bytes and the
    /// links it was written with.
    pub(super) fn check(&self, store: &Store, pin: &RootPin) -> Result<(), Crashed> {
        for Page {
            at,
            bytes,
            children,
        } in &self.0
        {
            let read = crashed(pin.read(*at), "a pinned read")?;
            assert!(read == *bytes, "{at:?} reads other bytes under its pin");
            let links = crashed(store.pages().children(*at), "a pinned page's links")?;
            assert_eq!(links, *children, "{at:?} links elsewhere under its pin");
        }
        Ok(())
    }
}

/// The newest version, whose pages the next write shares.
pub(super) struct Tree {
    root: Page,
    inners: Vec<Page>,
    leaves: Vec<Page>,
}

impl Tree {
    /// A first version, written page by page.
    pub(super) fn grown(store: &Store, rng: &mut Rng) -> Result<Self, Error> {
        let leaves = (0..INNERS * LEAVES)
            .map(|_| Page::leaf(store, rng))
            .collect::<Result<Vec<_>, _>>()?;
        let inners = leaves
            .chunks(LEAVES)
            .map(|leaves| Page::above(store, rng, leaves))
            .collect::<Result<Vec<_>, _>>()?;
        let root = Page::above(store, rng, &inners)?;
        Ok(Self {
            root,
            inners,
            leaves,
        })
    }

    /// The version a cold open recovered.
    pub(super) fn opened(Snapshot(mut pages): Snapshot) -> Self {
        let leaves = pages.split_off(1 + INNERS);
        let inners = pages.split_off(1);
        Self {
            root: pages.remove(0),
            inners,
            leaves,
        }
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        let root = std::iter::once(&self.root);
        Snapshot(
            root.chain(&self.inners)
                .chain(&self.leaves)
                .cloned()
                .collect(),
        )
    }

    /// Replaces a few leaves of one inner page, and answers the new pages.
    pub(super) fn replace(&mut self, store: &Store, rng: &mut Rng) -> Result<Vec<PageRef>, Error> {
        let inner = rng.index(INNERS);
        let leaves = inner * LEAVES..(inner + 1) * LEAVES;
        let mut fresh = Vec::new();
        for _ in 0..rng.range(1, 3) {
            let leaf = Page::leaf(store, rng)?;
            fresh.push(leaf.at);
            self.leaves[leaves.start + rng.index(LEAVES)] = leaf;
        }
        self.inners[inner] = Page::above(store, rng, &self.leaves[leaves])?;
        self.root = Page::above(store, rng, &self.inners)?;
        fresh.extend([self.inners[inner].at, self.root.at]);
        Ok(fresh)
    }
}
