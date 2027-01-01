//! Structural diff: two trees walked side by side in key order, every
//! subtree they share skipped unloaded by link identity — never by summary,
//! since two different subtrees may summarize alike, and a delete never
//! raises a newest stamp.

use std::cmp::Ordering;
use std::sync::Arc;

use crate::node::{Body, Child, Link, Node};
use crate::store::NodeStore;
use crate::summary::Summary;
use crate::tree::PTree;

impl<K, V, S, N: NodeStore<K, V, S>> PTree<K, V, S, N>
where
    N::Handle: PartialEq,
{
    /// Whether both snapshots share the same root, without loading a page.
    /// Separate stores must agree on the namespace of cold handles.
    pub fn shares_root(&self, other: &Self) -> bool {
        match (&self.root, &other.root) {
            (None, None) => true,
            (Some(a), Some(b)) => same(
                &a.link(),
                &b.link(),
                self.store.shares_handles(&other.store),
            ),
            _ => false,
        }
    }
}

impl<K, V, S, N> PTree<K, V, S, N>
where
    K: Ord + Clone,
    V: Clone + PartialEq,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
    N::Handle: PartialEq,
{
    /// Calls `each` with every key whose entry differs from `self` to
    /// `after`, in key order: `(key, Some(old), None)` for a removed entry,
    /// `(key, None, Some(new))` for an inserted one and `(key, Some(old),
    /// Some(new))` for an updated one. A subtree both trees link — the same
    /// resident node or the same store handle — is skipped without being
    /// loaded, so diffing a tree against an edit of it enters O(k log N)
    /// nodes for k changed keys. Handles are compared only
    /// when both stores confirm a shared page namespace.
    /// Returns how many nodes it entered; a load or visitor failure ends the diff with
    /// that error.
    pub fn diff(
        &self,
        after: &Self,
        mut each: impl FnMut(&K, Option<&V>, Option<&V>) -> Result<(), N::Error>,
    ) -> Result<usize, N::Error> {
        self.walk_diff(after, None, &mut each)
    }

    /// Like [`Self::diff`], restricted to keys accepted by `intersects`.
    /// An inclusive interval may be rejected only when no key in it is
    /// wanted. A missing upper bound means the interval is unbounded.
    pub fn diff_intersecting(
        &self,
        after: &Self,
        intersects: impl Fn(&K, Option<&K>) -> bool,
        mut each: impl FnMut(&K, Option<&V>, Option<&V>) -> Result<(), N::Error>,
    ) -> Result<usize, N::Error> {
        self.walk_diff(after, Some(&intersects), &mut each)
    }

    /// [`Self::diff`]'s walk, compiled once per tree type.
    fn walk_diff(
        &self,
        after: &Self,
        intersects: Option<&dyn Fn(&K, Option<&K>) -> bool>,
        each: &mut dyn FnMut(&K, Option<&V>, Option<&V>) -> Result<(), N::Error>,
    ) -> Result<usize, N::Error> {
        let shared = self.store.shares_handles(&after.store);
        let mut old = Side::new(&self.store);
        let mut new = Side::new(&after.store);
        let left = self.root.as_ref().map(|root| root.link());
        let right = after.root.as_ref().map(|root| root.link());
        if let (Some(a), Some(b)) = (&left, &right)
            && same(a, b, shared)
        {
            return Ok(0);
        }
        old.enter_root(left.as_deref())?;
        new.enter_root(right.as_deref())?;
        loop {
            if let Some(include) = intersects {
                old.skip_disjoint(include);
                new.skip_disjoint(include);
            }
            match decide(old.front(), new.front(), shared) {
                Step::Done => return Ok(old.entered + new.entered),
                Step::Skip => {
                    old.advance();
                    new.advance();
                }
                Step::ExpandOld => old.expand()?,
                Step::ExpandNew => new.expand()?,
                Step::ExpandBoth => {
                    old.expand()?;
                    new.expand()?;
                }
                Step::Removed => {
                    if let Front::Entry(key, value) = old.front() {
                        each(key, Some(value), None)?;
                    }
                    old.advance();
                }
                Step::Inserted => {
                    if let Front::Entry(key, value) = new.front() {
                        each(key, None, Some(value))?;
                    }
                    new.advance();
                }
                Step::Matched => {
                    if let (Front::Entry(key, before), Front::Entry(_, now)) =
                        (old.front(), new.front())
                        && before != now
                    {
                        each(key, Some(before), Some(now))?;
                    }
                    old.advance();
                    new.advance();
                }
            }
        }
    }
}

/// Whether two links name one subtree: one resident node, or one handle.
fn same<K, V, S, H: PartialEq>(
    left: &Link<K, V, S, H>,
    right: &Link<K, V, S, H>,
    shared: bool,
) -> bool {
    match (left, right) {
        (Link::Resident(left), Link::Resident(right)) => Arc::ptr_eq(left, right),
        (Link::Cold(left), Link::Cold(right)) => shared && left == right,
        (Link::Resident(node), Link::Cold(page)) | (Link::Cold(page), Link::Resident(node)) => {
            shared && node.page().as_ref() == Some(page)
        }
    }
}

/// What one side offers next: an entry, a whole child subtree, or nothing.
enum Front<'a, K, V, S, H> {
    Entry(&'a K, &'a V),
    Sub(&'a Child<K, V, S, H>),
    End,
}

/// What the walk does with the two fronts.
enum Step {
    Done,
    Skip,
    ExpandOld,
    ExpandNew,
    ExpandBoth,
    Removed,
    Inserted,
    Matched,
}

/// The step for two fronts. A shared subtree is skipped; otherwise the
/// subtree starting first, or covering more when both start at one key,
/// is opened, so subtrees shared at one height meet before either side
/// descends below them. An entry before the other side's next subtree is
/// unmatched there, since every key that side still holds is at or after
/// that subtree's first key.
fn decide<K: Ord, V, S, H: PartialEq>(
    old: Front<'_, K, V, S, H>,
    new: Front<'_, K, V, S, H>,
    shared: bool,
) -> Step {
    match (old, new) {
        (Front::End, Front::End) => Step::Done,
        (Front::Sub(left), Front::Sub(right)) if same(left.link(), right.link(), shared) => {
            Step::Skip
        }
        (Front::Sub(left), Front::Sub(right)) => match left.first().cmp(right.first()) {
            Ordering::Less => Step::ExpandOld,
            Ordering::Greater => Step::ExpandNew,
            Ordering::Equal => match left.len().cmp(&right.len()) {
                Ordering::Greater => Step::ExpandOld,
                Ordering::Less => Step::ExpandNew,
                Ordering::Equal => Step::ExpandBoth,
            },
        },
        (Front::Sub(left), Front::Entry(key, _)) if key < left.first() => Step::Inserted,
        (Front::Sub(_), Front::Entry(..) | Front::End) => Step::ExpandOld,
        (Front::Entry(key, _), Front::Sub(right)) if key < right.first() => Step::Removed,
        (Front::Entry(..) | Front::End, Front::Sub(_)) => Step::ExpandNew,
        (Front::Entry(left, _), Front::Entry(right, _)) => match left.cmp(right) {
            Ordering::Less => Step::Removed,
            Ordering::Greater => Step::Inserted,
            Ordering::Equal => Step::Matched,
        },
        (Front::Entry(..), Front::End) => Step::Removed,
        (Front::End, Front::Entry(..)) => Step::Inserted,
    }
}

/// One tree's position: the path of opened nodes, each with the index of
/// the item it offers next.
struct Side<'t, K, V, S, N: NodeStore<K, V, S>> {
    store: &'t N,
    stack: Vec<(Arc<Node<K, V, S, N::Handle>>, usize)>,
    entered: usize,
}

impl<'t, K, V, S, N: NodeStore<K, V, S>> Side<'t, K, V, S, N> {
    fn new(store: &'t N) -> Self {
        Self {
            store,
            stack: Vec::new(),
            entered: 0,
        }
    }

    fn enter_root(&mut self, root: Option<&Link<K, V, S, N::Handle>>) -> Result<(), N::Error> {
        if let Some(link) = root {
            self.enter(link)?;
        }
        Ok(())
    }

    fn enter(&mut self, link: &Link<K, V, S, N::Handle>) -> Result<(), N::Error> {
        let node = link.shared(self.store)?;
        self.entered += 1;
        self.stack.push((node, 0));
        self.settle();
        Ok(())
    }

    /// Drops every opened node whose items are all read.
    fn settle(&mut self) {
        while let Some((node, at)) = self.stack.last() {
            if *at < node.width() {
                return;
            }
            self.stack.pop();
        }
    }

    fn front(&self) -> Front<'_, K, V, S, N::Handle> {
        let Some((node, at)) = self.stack.last() else {
            return Front::End;
        };
        let front = match &node.body {
            Body::Leaf(entries) => entries
                .get(*at)
                .map(|(key, value)| Front::Entry(key, value)),
            Body::Branch(children) => children.get(*at).map(Front::Sub),
        };
        front.unwrap_or(Front::End)
    }

    /// The next sibling, possibly of an ancestor, bounds every key
    /// under the front child. Ancestors already point past that child.
    fn skip_disjoint(&mut self, include: &dyn Fn(&K, Option<&K>) -> bool) {
        loop {
            let keep = match self.front() {
                Front::End => return,
                Front::Entry(key, _) => include(key, Some(key)),
                Front::Sub(child) => {
                    let high =
                        self.stack
                            .iter()
                            .rev()
                            .enumerate()
                            .find_map(|(depth, (node, at))| {
                                let Body::Branch(children) = &node.body else {
                                    return None;
                                };
                                children.get(at + usize::from(depth == 0)).map(Child::first)
                            });
                    include(child.first(), high)
                }
            };
            if keep {
                return;
            }
            self.advance();
        }
    }

    /// Moves past the front item.
    fn advance(&mut self) {
        if let Some((_, at)) = self.stack.last_mut() {
            *at += 1;
        }
        self.settle();
    }

    /// Opens the front subtree in place of itself.
    fn expand(&mut self) -> Result<(), N::Error> {
        let link = match self.front() {
            Front::Sub(child) => child.link().clone(),
            Front::Entry(..) | Front::End => return Ok(()),
        };
        if let Some((_, at)) = self.stack.last_mut() {
            *at += 1;
        }
        self.enter(&link)
    }
}
