//! The full structural invariant of a flushed tree, checked recursively
//! through the store: the conditions the Verus chunk plan and height
//! ceiling assume, and the cached child metadata reads rely on.
use std::fmt::Debug;
use std::sync::Arc;

use worth_ptree::{Child, Link, Node, NodeBody, NodeStore, PTree, Summary};

use crate::page_codec::Codec;
use crate::paged_store::{PageId, PageStore};

const MIN_WIDTH: usize = 16;
const MAX_WIDTH: usize = 32;

/// What one subtree holds, as the walk found it.
struct Found<K, S> {
    first: K,
    last: K,
    len: usize,
    summary: S,
    height: usize,
}

/// Checks every node of `tree`, which must be flushed into its store, and
/// returns its height. Panics naming the first broken invariant.
pub fn assert_shape<K, V, S>(tree: &PTree<K, V, S, PageStore<K, V, S>>) -> usize
where
    K: Codec + Ord + Clone + Debug,
    V: Codec + Clone,
    S: Codec + Summary<K, V> + PartialEq + Debug,
{
    let Some(root) = tree.root_handle() else {
        assert!(tree.is_empty(), "an unflushed tree cannot be checked");
        return 0;
    };
    let found = walk(tree.store(), *root, true);
    assert_eq!(found.len, tree.len(), "the root length is the entry count");
    assert_eq!(
        found.summary,
        tree.summary(),
        "the root summary is the fold"
    );
    let bits = (usize::BITS - tree.len().leading_zeros()) as usize;
    assert!(
        found.height <= bits,
        "height {} for {} entries",
        found.height,
        tree.len()
    );
    if found.height > 1 {
        let least = (2..found.height).fold(2 * MIN_WIDTH, |least, _| least * MIN_WIDTH);
        assert!(
            tree.len() >= least,
            "{} entries cannot fill height {}",
            tree.len(),
            found.height
        );
    }
    found.height
}

fn walk<K, V, S>(store: &PageStore<K, V, S>, page: PageId, root: bool) -> Found<K, S>
where
    K: Codec + Ord + Clone + Debug,
    V: Codec + Clone,
    S: Codec + Summary<K, V> + PartialEq + Debug,
{
    let node: Arc<Node<K, V, S, PageId>> = store.load(&page).expect("every page loads");
    let width = match node.body() {
        NodeBody::Leaf(entries) => entries.len(),
        NodeBody::Branch(children) => children.len(),
    };
    let bounds = if root {
        1..=MAX_WIDTH
    } else {
        MIN_WIDTH..=MAX_WIDTH
    };
    assert!(
        bounds.contains(&width),
        "{page:?} holds {width} items, outside {bounds:?}"
    );
    match node.body() {
        NodeBody::Leaf(entries) => leaf(page, entries),
        NodeBody::Branch(children) => branch(store, page, &node, children),
    }
}

fn leaf<K: Ord + Clone, V, S: Summary<K, V>>(page: PageId, entries: &[(K, V)]) -> Found<K, S> {
    assert!(
        entries.windows(2).all(|pair| pair[0].0 < pair[1].0),
        "{page:?} keys ascend"
    );
    Found {
        first: entries[0].0.clone(),
        last: entries[entries.len() - 1].0.clone(),
        len: entries.len(),
        summary: entries.iter().fold(S::empty(), |summary, (key, value)| {
            summary.combine(&S::entry(key, value))
        }),
        height: 1,
    }
}

fn branch<K, V, S>(
    store: &PageStore<K, V, S>,
    page: PageId,
    node: &Node<K, V, S, PageId>,
    children: &[Child<K, V, S, PageId>],
) -> Found<K, S>
where
    K: Codec + Ord + Clone + Debug,
    V: Codec + Clone,
    S: Codec + Summary<K, V> + PartialEq + Debug,
{
    let mut below: Vec<Found<K, S>> = Vec::new();
    for child in children {
        let Link::Cold(handle) = child.link() else {
            panic!("{page:?} links an unflushed child");
        };
        let found = walk(store, *handle, false);
        assert_eq!(
            child.first(),
            &found.first,
            "{page:?} caches its child's first key"
        );
        assert_eq!(child.len(), found.len, "{page:?} caches its child's length");
        assert_eq!(
            child.summary(),
            &found.summary,
            "{page:?} caches its child's summary"
        );
        if let Some(previous) = below.last() {
            assert!(
                previous.last < found.first,
                "{page:?} children ascend without overlap"
            );
            assert_eq!(
                previous.height, found.height,
                "{page:?} leaves lie at one depth"
            );
        }
        below.push(found);
    }
    let summary = below
        .iter()
        .fold(S::empty(), |summary, found| summary.combine(&found.summary));
    assert_eq!(
        &summary,
        node.summary(),
        "{page:?} summary is its children's fold"
    );
    Found {
        first: below[0].first.clone(),
        last: below[below.len() - 1].last.clone(),
        len: below.iter().map(|found| found.len).sum(),
        summary,
        height: below[0].height + 1,
    }
}
