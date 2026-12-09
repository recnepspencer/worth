//! A paged node store for every tree of a corpus. Persisting copies a node
//! into an owned page holding its entries or its children's first keys,
//! lengths, summaries and page ids; loading rebuilds a fresh node through
//! `Node::leaf` / `Node::branch`, so a flushed tree shares nothing with what
//! wrote it. Calls are counted and loads can be made to fail.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use worth_authz::{CorpusEntry, CorpusStats, DocumentKey, PostingKey};
use worth_id::{EntityId, ScopeKey};
use worth_ptree::{Child, Count, Link, Node, NodeBody, NodeStore, Summary};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PageId(usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fault {
    /// A failure armed by the test.
    Injected,
    /// `persist` was handed a node with an unpersisted child.
    ResidentChild,
    /// A page did not rebuild into a node.
    Malformed,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Counts {
    pub loads: u64,
    pub persists: u64,
}

enum Page<K, V, S> {
    Leaf(Vec<(K, V)>),
    Branch(Vec<(K, usize, S, PageId)>),
}

pub struct Table<K, V, S>(Vec<Page<K, V, S>>);

impl<K, V, S> Default for Table<K, V, S> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

/// One table per corpus tree, so pages stay typed without erasure.
#[derive(Default)]
pub struct Pages {
    documents: Table<DocumentKey, CorpusEntry, CorpusStats>,
    postings: Table<PostingKey, u32, Count>,
    located: Table<EntityId, ScopeKey, Count>,
    scopes: Table<ScopeKey, u64, Count>,
    counts: Counts,
    loads_left: Option<u64>,
}

/// Which table holds the pages of a `K -> V` tree summarized by `S`.
pub trait Tabled<K, V, S> {
    fn table(&mut self) -> &mut Table<K, V, S>;
}

macro_rules! tabled {
    ($field:ident: $k:ty, $v:ty, $s:ty) => {
        impl Tabled<$k, $v, $s> for Pages {
            fn table(&mut self) -> &mut Table<$k, $v, $s> {
                &mut self.$field
            }
        }
    };
}

tabled!(documents: DocumentKey, CorpusEntry, CorpusStats);
tabled!(postings: PostingKey, u32, Count);
tabled!(located: EntityId, ScopeKey, Count);
tabled!(scopes: ScopeKey, u64, Count);

/// Clones share one set of pages.
#[derive(Clone, Default)]
pub struct PageStore(Rc<RefCell<Pages>>);

impl PageStore {
    pub fn counts(&self) -> Counts {
        self.0.borrow().counts
    }

    /// Lets `loads` more loads succeed, then fails every later one.
    pub fn fail_loads_after(&self, loads: u64) {
        self.0.borrow_mut().loads_left = Some(loads);
    }

    pub fn heal(&self) {
        self.0.borrow_mut().loads_left = None;
    }
}

impl<K, V, S> NodeStore<K, V, S> for PageStore
where
    Pages: Tabled<K, V, S>,
    K: Ord + Clone,
    V: Clone,
    S: Summary<K, V> + Clone,
{
    type Handle = PageId;
    type Error = Fault;

    fn load(&self, handle: &PageId) -> Result<Arc<Node<K, V, S, PageId>>, Fault> {
        let mut pages = self.0.borrow_mut();
        match &mut pages.loads_left {
            Some(0) => return Err(Fault::Injected),
            Some(left) => *left -= 1,
            None => {}
        }
        pages.counts.loads += 1;
        let node = match &pages.table().0[handle.0] {
            Page::Leaf(entries) => Node::leaf(entries.clone()),
            Page::Branch(children) => Node::branch(
                children
                    .iter()
                    .map(|(first, len, summary, page)| {
                        Child::cold(first.clone(), *len, summary.clone(), *page)
                    })
                    .collect(),
            ),
        };
        node.map(Arc::new).map_err(|_| Fault::Malformed)
    }

    fn persist(&self, node: &Node<K, V, S, PageId>) -> Result<PageId, Fault> {
        let page = match node.body() {
            NodeBody::Leaf(entries) => Page::Leaf(entries.to_vec()),
            NodeBody::Branch(children) => Page::Branch(
                children
                    .iter()
                    .map(|child| match child.link() {
                        Link::Cold(page) => Ok((
                            child.first().clone(),
                            child.len(),
                            child.summary().clone(),
                            *page,
                        )),
                        Link::Resident(_) => Err(Fault::ResidentChild),
                    })
                    .collect::<Result<_, _>>()?,
            ),
        };
        let mut pages = self.0.borrow_mut();
        pages.counts.persists += 1;
        let table = pages.table();
        table.0.push(page);
        Ok(PageId(table.0.len() - 1))
    }
}
