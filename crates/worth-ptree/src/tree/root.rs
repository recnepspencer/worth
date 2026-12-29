//! An immutable root may outlive the checkpoint that persisted it. Readers
//! pin a dirty page or borrow a fixed link. Once the store protects the page,
//! all clones can release the dirty tree together, including old snapshots.

use super::pins::{Pin, Pins};
use std::ops::Deref;
use std::sync::{Arc, OnceLock, Weak};

use crate::node::{Child, Link, Node};
use crate::store::NodeStore;

type Page<K, V, S, N> = Link<K, V, S, <N as NodeStore<K, V, S>>::Handle>;
type Schedule<K, V, S, N> = fn(&N, Eviction<K, V, S, N>);

/// A persisted root or child awaiting protection. Dropping this request
/// (e.g. on a failed checkpoint) leaves the original snapshot resident.
/// A pending request owns neither the tree nor the store.
pub struct Eviction<K, V, S, N: NodeStore<K, V, S>> {
    target: Target<K, V, S, N>,
    handle: N::Handle,
}

enum Target<K, V, S, N: NodeStore<K, V, S>> {
    Root(Weak<Retained<K, V, S, N>>),
    Subtree(Weak<Node<K, V, S, N::Handle>>),
}

impl<K, V, S, N: NodeStore<K, V, S>> Eviction<K, V, S, N> {
    /// The page the reader must protect, including every reachable page.
    pub fn handle(&self) -> &N::Handle {
        &self.handle
    }

    /// Switch snapshots to the protected reader. Descendants inherited
    /// by concurrent edits retain only the guard and their own handle.
    pub fn install(self, reader: N, guard: impl Send + Sync + 'static)
    where
        N::Handle: Send + Sync + 'static,
    {
        let root = match self.target {
            Target::Root(root) => root,
            Target::Subtree(node) => {
                if let Some(node) = node.upgrade() {
                    node.publish(self.handle, guard);
                }
                return;
            }
        };
        if let Some(root) = root.upgrade()
            && root.cold.set((Link::Cold(self.handle), reader)).is_ok()
        {
            root.dirty.release();
        }
    }
}

pub(crate) enum ReadLink<'a, T> {
    Borrowed(&'a T),
    Pinned(Arc<Pin<T>>),
}

impl<T> Deref for ReadLink<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        match self {
            Self::Borrowed(link) => link,
            Self::Pinned(pin) => pin,
        }
    }
}

pub(crate) struct Root<K, V, S, N: NodeStore<K, V, S>> {
    pub(crate) len: usize,
    pub(crate) summary: S,
    link: RootLink<K, V, S, N>,
}

enum RootLink<K, V, S, N: NodeStore<K, V, S>> {
    Direct(Page<K, V, S, N>),
    Shared(Arc<Retained<K, V, S, N>>),
}

struct Retained<K, V, S, N: NodeStore<K, V, S>> {
    dirty: Pins<Page<K, V, S, N>>,
    cold: OnceLock<(Page<K, V, S, N>, N)>,
    schedule: Schedule<K, V, S, N>,
}

impl<K, V, S: Clone, N: NodeStore<K, V, S>> Clone for Root<K, V, S, N> {
    fn clone(&self) -> Self {
        let link = match &self.link {
            RootLink::Direct(link) => RootLink::Direct(link.clone()),
            RootLink::Shared(shared) => RootLink::Shared(shared.clone()),
        };
        Self {
            len: self.len,
            summary: self.summary.clone(),
            link,
        }
    }
}

impl<K, V, S, N: NodeStore<K, V, S>> From<Child<K, V, S, N::Handle>> for Root<K, V, S, N> {
    fn from(child: Child<K, V, S, N::Handle>) -> Self {
        let (len, summary, link) = child.into_parts();
        Self {
            len,
            summary,
            link: RootLink::Direct(link),
        }
    }
}

impl<K, V, S, N: NodeStore<K, V, S>> Root<K, V, S, N> {
    pub(super) fn cold(handle: N::Handle, len: usize, summary: S) -> Self {
        Self {
            len,
            summary,
            link: RootLink::Direct(Link::Cold(handle)),
        }
    }

    pub(super) fn retain(&mut self, schedule: Schedule<K, V, S, N>) {
        if let RootLink::Direct(Link::Resident(node)) = &self.link {
            self.link = RootLink::Shared(Arc::new(Retained {
                dirty: Pins::new(Link::Resident(node.clone())),
                cold: OnceLock::new(),
                schedule,
            }));
        }
    }

    pub(crate) fn fixed(&self) -> Option<&Page<K, V, S, N>> {
        match &self.link {
            RootLink::Direct(link) => Some(link),
            RootLink::Shared(shared) => shared.cold.get().map(|(link, _)| link),
        }
    }

    pub(crate) fn link(&self) -> ReadLink<'_, Page<K, V, S, N>> {
        match &self.link {
            RootLink::Direct(link) => ReadLink::Borrowed(link),
            RootLink::Shared(shared) => {
                if let Some((link, _)) = shared.cold.get() {
                    return ReadLink::Borrowed(link);
                }
                // Publication precedes releasing the pins. If eviction won
                // between these two reads, the protected link is ready.
                match shared.dirty.acquire() {
                    Some(pin) => ReadLink::Pinned(pin),
                    None => ReadLink::Borrowed(&shared.cold.wait().0),
                }
            }
        }
    }

    pub(crate) fn protected(&self) -> Option<&N> {
        match &self.link {
            RootLink::Direct(_) => None,
            RootLink::Shared(shared) => shared.cold.get().map(|(_, store)| store),
        }
    }

    /// Whether a flush of this root offers evictions.
    pub(crate) fn evicts(&self) -> bool {
        matches!(self.link, RootLink::Shared(_))
    }

    pub(crate) fn schedule(
        &self,
        store: &N,
        handle: &N::Handle,
        subtree: Option<&Arc<Node<K, V, S, N::Handle>>>,
    ) {
        if let RootLink::Shared(shared) = &self.link {
            (shared.schedule)(
                store,
                Eviction {
                    target: match subtree {
                        Some(node) => Target::Subtree(Arc::downgrade(node)),
                        None => Target::Root(Arc::downgrade(shared)),
                    },
                    handle: handle.clone(),
                },
            );
        }
    }
}
