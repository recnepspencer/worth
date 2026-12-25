//! How a key, value or summary goes onto a page: a `worth-value` wire form
//! for its bytes, and the store links it carries pushed in visiting order.

use std::vec;

use worth_id::{usize_to_u64, CommitId, EntityId, ScopeKey, Stamp};
use worth_ptree::{Aabb, BoxSummary, Count, CountAndMaxStamp, GridKey, PTree, Summary};
use worth_store::PageRef;
use worth_value::WorthBinaryValue;

use super::{PagedTreeStore, Pages};
use crate::Error;

/// A type a [`PagedTreeStore`] can put on a page.
///
/// [`wire`](Self::wire) turns the value into its column wire form and
/// pushes every store link it holds onto `out`, in one fixed order;
/// [`unwire`](Self::unwire) rebuilds the value, taking its links from
/// `incoming` in that same order. A value holding a tree or a spilled part
/// persists it while wiring, so the page that holds the value links it.
///
/// Law: `unwire(wire(v), links)` rebuilds `v` from exactly the links
/// `wire` pushed, and refuses a link list of any other length.
// v2-guard: law-trait
pub trait PageCodec: Sized {
    type Wire: WorthBinaryValue;

    /// Summaries of trees with repetitive, wide records opt into bounded
    /// single-slot compression when the raw node would overflow.
    const PACK_OVERFLOW: bool = false;

    /// Cross-check redundant metadata before constructing a cold link.
    fn validate_length(&self, _len: usize) -> Result<(), Error> {
        Ok(())
    }

    fn wire(&self, out: &mut Outgoing<'_>) -> Result<Self::Wire, Error>;

    fn unwire(wire: Self::Wire, incoming: &mut Incoming<'_>) -> Result<Self, Error>;
}

/// The links of a page being written.
pub struct Outgoing<'a> {
    pages: &'a Pages,
    links: Vec<PageRef>,
}

impl<'a> Outgoing<'a> {
    pub fn new(pages: &'a Pages) -> Self {
        Self {
            pages,
            links: Vec::new(),
        }
    }

    pub(crate) fn pages(&self) -> &'a Pages {
        self.pages
    }

    pub(crate) fn link(&mut self, page: PageRef) {
        self.links.push(page);
    }

    pub fn into_links(self) -> Vec<PageRef> {
        self.links
    }
}

/// The links of a page being read, consumed in the order they were written.
pub struct Incoming<'a> {
    pages: &'a Pages,
    links: vec::IntoIter<PageRef>,
}

impl<'a> Incoming<'a> {
    pub fn new(pages: &'a Pages, links: Vec<PageRef>) -> Self {
        Self {
            pages,
            links: links.into_iter(),
        }
    }

    pub(crate) fn pages(&self) -> &'a Pages {
        self.pages
    }

    pub(crate) fn link(&mut self) -> Result<PageRef, Error> {
        self.links
            .next()
            .ok_or(Error::Corrupt("page has fewer links than its body names"))
    }

    /// Refuses a page with links its body never named.
    pub fn finish(mut self) -> Result<(), Error> {
        match self.links.next() {
            None => Ok(()),
            Some(_) => Err(Error::Corrupt("page has more links than its body names")),
        }
    }
}

/// Values whose wire form is themselves and that link nothing.
macro_rules! plain {
    ($($ty:ty),* $(,)?) => {$(
        impl PageCodec for $ty {
            type Wire = $ty;

            fn wire(&self, _: &mut Outgoing<'_>) -> Result<$ty, Error> {
                Ok(self.clone())
            }

            fn unwire(wire: $ty, _: &mut Incoming<'_>) -> Result<Self, Error> {
                Ok(wire)
            }
        }
    )*};
}

plain!(
    worth_value::FootprintLane,
    worth_value::FootprintBounds,
    u32,
    u64,
    i64,
    EntityId,
    Option<EntityId>,
    Vec<u8>,
    String,
    [u64; 3]
);

impl<K, V, S> PagedTreeStore<K, V, S> {
    pub(crate) fn pages(&self) -> &Pages {
        &self.pages
    }
}

impl PageCodec for () {
    type Wire = u8;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<u8, Error> {
        Ok(0)
    }

    fn unwire(wire: u8, _: &mut Incoming<'_>) -> Result<Self, Error> {
        match wire {
            0 => Ok(()),
            _ => Err(Error::Corrupt("unit value tag")),
        }
    }
}

impl<A: PageCodec, B: PageCodec> PageCodec for (A, B) {
    type Wire = (A::Wire, B::Wire);

    fn wire(&self, out: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((self.0.wire(out)?, self.1.wire(out)?))
    }

    fn unwire((a, b): Self::Wire, incoming: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok((A::unwire(a, incoming)?, B::unwire(b, incoming)?))
    }
}

impl<A: PageCodec, B: PageCodec, C: PageCodec> PageCodec for (A, B, C) {
    type Wire = (A::Wire, (B::Wire, C::Wire));

    fn wire(&self, out: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((self.0.wire(out)?, (self.1.wire(out)?, self.2.wire(out)?)))
    }

    fn unwire((a, (b, c)): Self::Wire, incoming: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok((
            A::unwire(a, incoming)?,
            B::unwire(b, incoming)?,
            C::unwire(c, incoming)?,
        ))
    }
}

impl PageCodec for ScopeKey {
    type Wire = u64;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<u64, Error> {
        Ok(self.get())
    }

    fn unwire(wire: u64, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self::__from_raw_storage(wire))
    }
}

impl PageCodec for CommitId {
    type Wire = [u8; 32];

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<[u8; 32], Error> {
        Ok(self.to_bytes())
    }

    fn unwire(wire: [u8; 32], _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self::from_bytes(wire))
    }
}

impl PageCodec for Count {
    type Wire = u64;

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<u64, Error> {
        Ok(self.get())
    }

    fn unwire(wire: u64, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self::new(wire))
    }
}

impl PageCodec for CountAndMaxStamp {
    type Wire = (u64, Option<Stamp>);

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((self.count(), self.max_stamp()))
    }

    fn unwire((count, newest): Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self::new(count, newest))
    }
}

impl PageCodec for GridKey<EntityId> {
    type Wire = (u8, (u64, EntityId));

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((self.level(), (self.cell(), *self.id())))
    }

    fn unwire((level, (cell, id)): Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self::from_parts(level, cell, id))
    }
}

impl PageCodec for Aabb {
    type Wire = ([i64; 3], [i64; 3]);

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((self.min(), self.max()))
    }

    fn unwire((min, max): Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        Ok(Self::new(min, max)?)
    }
}

impl PageCodec for BoxSummary {
    type Wire = (u64, Option<([i64; 3], [i64; 3])>);

    fn wire(&self, _: &mut Outgoing<'_>) -> Result<Self::Wire, Error> {
        Ok((
            self.count(),
            self.bounds().map(|bounds| (bounds.min(), bounds.max())),
        ))
    }

    fn unwire((count, bounds): Self::Wire, _: &mut Incoming<'_>) -> Result<Self, Error> {
        let bounds = bounds.map(|(min, max)| Aabb::new(min, max)).transpose()?;
        Ok(Self::new(count, bounds))
    }
}

/// A tree inside a value: its length and summary, with its root page in
/// the value's links; `None` for an empty tree.
pub type TreeWire<S> = Option<(u64, S)>;

/// Persists `tree`'s resident nodes and records its root.
pub fn put_tree<K, V, S>(
    tree: &PTree<K, V, S, PagedTreeStore<K, V, S>>,
    out: &mut Outgoing<'_>,
) -> Result<TreeWire<S::Wire>, Error>
where
    K: PageCodec + Ord + Clone,
    V: PageCodec + Clone,
    S: PageCodec + Summary<K, V>,
{
    let flushed = tree.flush()?;
    let Some(root) = flushed.root_handle() else {
        return Ok(None);
    };
    out.link(*root);
    Ok(Some((
        usize_to_u64(flushed.len()),
        flushed.summary().wire(out)?,
    )))
}

/// The tree a [`put_tree`] recorded, opened on its cold root without a load.
pub fn take_tree<K, V, S>(
    wire: TreeWire<S::Wire>,
    incoming: &mut Incoming<'_>,
) -> Result<PTree<K, V, S, PagedTreeStore<K, V, S>>, Error>
where
    K: PageCodec + Ord + Clone,
    V: PageCodec + Clone,
    S: PageCodec + Summary<K, V> + PartialEq + Send + Sync + 'static,
    K: Send + Sync + 'static,
    V: Send + Sync + 'static,
{
    let store = PagedTreeStore::over(incoming.pages());
    let Some((len, summary)) = wire else {
        return Ok(PTree::new(store));
    };
    let root = incoming.link()?;
    let len = usize::try_from(len).map_err(|_| Error::Corrupt("tree length"))?;
    let summary = S::unwire(summary, incoming)?;
    summary.validate_length(len)?;
    if incoming.pages().inspecting() {
        super::inspect::tree::<K, V, S>(incoming.pages(), root, len, &summary)?;
    }
    Ok(PTree::from_cold_root(store, root, len, summary))
}
