//! A paged node store: each node becomes bytes plus child page ids (the
//! shape of `worth-store`'s `write(bytes, children)`), decoded back through
//! `Node::leaf` and `Node::branch`. A decoded-node cache it alone owns can be
//! evicted, calls are counted, and loads or persists can be made to fail.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use worth_ptree::{Child, Link, Node, NodeBody, NodeStore, Summary};

use crate::page_codec::Codec;

/// A page's id: its index in the store.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PageId(usize);

/// Why the store refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    /// A fault armed by the test.
    Injected,
    /// `persist` was handed a node with an unpersisted child.
    ResidentChild,
    /// A page did not decode into a node.
    Undecodable,
}

/// Calls the store has served.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Counts {
    pub loads: u64,
    /// Loads the cache could not serve.
    pub decodes: u64,
    pub persists: u64,
}

#[derive(Debug, Eq, PartialEq)]
struct Page {
    bytes: Vec<u8>,
    children: Vec<PageId>,
}

type Cached<K, V, S> = Arc<Node<K, V, S, PageId>>;

struct Pages<K, V, S> {
    pages: Vec<Page>,
    cache: BTreeMap<PageId, Cached<K, V, S>>,
    capacity: usize,
    counts: Counts,
    /// Loads and persists that still succeed before every later one fails.
    loads_left: Option<u64>,
    persists_left: Option<u64>,
}

/// Clones share one set of pages.
pub struct PageStore<K, V, S>(Rc<RefCell<Pages<K, V, S>>>);

impl<K, V, S> Clone for PageStore<K, V, S> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<K, V, S> Default for PageStore<K, V, S> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Pages {
            pages: Vec::new(),
            cache: BTreeMap::new(),
            capacity: usize::MAX,
            counts: Counts::default(),
            loads_left: None,
            persists_left: None,
        })))
    }
}

impl<K, V, S> PageStore<K, V, S> {
    pub fn with_capacity(pages: usize) -> Self {
        assert!(pages > 0);
        let store = Self::default();
        store.0.borrow_mut().capacity = pages;
        store
    }

    pub fn counts(&self) -> Counts {
        self.0.borrow().counts
    }

    /// The counts served since `before`.
    pub fn since(&self, before: Counts) -> Counts {
        let now = self.counts();
        Counts {
            loads: now.loads - before.loads,
            decodes: now.decodes - before.decodes,
            persists: now.persists - before.persists,
        }
    }

    pub fn pages(&self) -> usize {
        self.0.borrow().pages.len()
    }

    /// Drops every decoded node the store caches.
    pub fn evict_all(&self) {
        self.0.borrow_mut().cache.clear();
    }

    /// Cached nodes someone besides the cache still holds.
    pub fn held_outside_cache(&self) -> usize {
        let pages = self.0.borrow();
        pages
            .cache
            .values()
            .filter(|node| Arc::strong_count(node) > 1)
            .count()
    }

    /// Lets `loads` more loads succeed, then fails every later one.
    pub fn fail_loads_after(&self, loads: u64) {
        self.0.borrow_mut().loads_left = Some(loads);
    }

    /// Lets `persists` more persists succeed, then fails every later one.
    pub fn fail_persists_after(&self, persists: u64) {
        self.0.borrow_mut().persists_left = Some(persists);
    }

    pub fn heal(&self) {
        let mut pages = self.0.borrow_mut();
        (pages.loads_left, pages.persists_left) = (None, None);
    }
}

/// Spends one call of an armed allowance, or refuses it.
fn admit(left: &mut Option<u64>) -> Result<(), Fault> {
    match left {
        Some(0) => Err(Fault::Injected),
        Some(left) => {
            *left -= 1;
            Ok(())
        }
        None => Ok(()),
    }
}

impl<K, V, S> NodeStore<K, V, S> for PageStore<K, V, S>
where
    K: Codec + Ord,
    V: Codec,
    S: Codec + Summary<K, V>,
{
    type Handle = PageId;
    type Error = Fault;

    fn shares_handles(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn load(&self, handle: &PageId) -> Result<Arc<Node<K, V, S, PageId>>, Fault> {
        let mut pages = self.0.borrow_mut();
        admit(&mut pages.loads_left)?;
        pages.counts.loads += 1;
        if let Some(node) = pages.cache.get(handle) {
            return Ok(Arc::clone(node));
        }
        pages.counts.decodes += 1;
        let page = &pages.pages[handle.0];
        let node =
            Arc::new(decode(&mut page.bytes.as_slice(), &page.children).ok_or(Fault::Undecodable)?);
        if pages.cache.len() >= pages.capacity {
            pages.cache.pop_first();
        }
        pages.cache.insert(*handle, Arc::clone(&node));
        Ok(node)
    }

    fn persist(&self, node: &Node<K, V, S, PageId>) -> Result<PageId, Fault>
    where
        K: Clone,
        V: Clone,
        S: Clone,
    {
        let mut pages = self.0.borrow_mut();
        admit(&mut pages.persists_left)?;
        let page = encode(node)?;
        pages.counts.persists += 1;
        pages.pages.push(page);
        Ok(PageId(pages.pages.len() - 1))
    }
}

fn encode<K: Codec, V: Codec, S: Codec>(node: &Node<K, V, S, PageId>) -> Result<Page, Fault> {
    let (mut bytes, mut children) = (Vec::new(), Vec::new());
    match node.body() {
        NodeBody::Leaf(entries) => {
            0u8.encode(&mut bytes);
            (entries.len() as u32).encode(&mut bytes);
            entries.iter().for_each(|entry| {
                entry.0.encode(&mut bytes);
                entry.1.encode(&mut bytes);
            });
        }
        NodeBody::Branch(links) => {
            1u8.encode(&mut bytes);
            (links.len() as u32).encode(&mut bytes);
            for child in links {
                let Link::Cold(page) = child.link() else {
                    return Err(Fault::ResidentChild);
                };
                child.first().encode(&mut bytes);
                (child.len() as u64).encode(&mut bytes);
                child.summary().encode(&mut bytes);
                children.push(*page);
            }
        }
    }
    Ok(Page { bytes, children })
}

fn decode<K, V, S>(input: &mut &[u8], children: &[PageId]) -> Option<Node<K, V, S, PageId>>
where
    K: Codec + Ord,
    V: Codec,
    S: Codec + Summary<K, V>,
{
    let (kind, width) = <(u8, u32)>::decode(input)?;
    let node = match kind {
        0 => Node::leaf(
            (0..width)
                .map(|_| <(K, V)>::decode(input))
                .collect::<Option<_>>()?,
        ),
        1 if width as usize == children.len() => Node::branch(
            children
                .iter()
                .map(|page| {
                    let (first, len) = <(K, u64)>::decode(input)?;
                    Some(Child::cold(first, len as usize, S::decode(input)?, *page))
                })
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    };
    node.ok().filter(|_| input.is_empty())
}

#[test]
fn private_edits_flush_identical_pages_and_preserve_intermediate_snapshots() {
    use worth_ptree::{Count, Edit, PTree};
    let write = |owned| {
        let store = PageStore::<u64, u64, Count>::default();
        let mut draft = PTree::new(store.clone())
            .edit_batch((0..4096).map(|n| Edit::Put(n, n)))
            .unwrap();
        let mut checkpoint = draft.clone();
        for n in 0..4096 {
            let k = n * 2053 % 4096;
            let change = if k % 3 == 0 {
                Edit::Remove(k)
            } else {
                Edit::Put(k + 1024, n)
            };
            draft = if owned {
                draft.edit_owned([change])
            } else {
                draft.edit_batch([change])
            }
            .unwrap();
            if n == 2047 {
                checkpoint = draft.clone();
            }
        }
        for version in [&draft, &checkpoint] {
            let cold = version.flush().unwrap();
            crate::tree_shape::assert_shape(&cold);
            assert!(version.iter().eq(cold.iter()));
        }
        store
    };
    let (ordinary, owned) = (write(false), write(true));
    assert_eq!(ordinary.0.borrow().pages, owned.0.borrow().pages);
}
