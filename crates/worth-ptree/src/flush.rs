//! The checkpoint pass: persist every node built since the last flush,
//! children before parents, and never visit what is already persisted.

use crate::node::{Body, Child, Link, Node};
use crate::store::NodeStore;
use crate::summary::Summary;
use crate::tree::{PTree, Root};

impl<K, V, S, N> PTree<K, V, S, N>
where
    K: Ord + Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S> + Clone,
{
    /// The same tree with every resident node persisted, bottom-up, so its
    /// root and every link below it are store handles. Subtrees already
    /// persisted are neither loaded nor visited, so a flush costs one
    /// `persist` per node built since the last flush. Trees flushed in one
    /// pass of the store share that cost: see [`NodeStore::once`]. A failure
    /// leaves this root resident. With [`Self::evict_on_flush`], the
    /// original and its clones can also go cold when the store installs
    /// their protected reader.
    pub fn flush(&self) -> Result<Self, N::Error> {
        let Some(root) = &self.root else {
            return Ok(self.clone());
        };
        if self.root_handle().is_some() {
            return Ok(self.clone());
        }
        let handle = persisted(&root.link(), &self.store, root)?;
        root.schedule(&self.store, &handle, None);
        if self.root_handle().is_some() {
            return Ok(self.clone());
        }
        Ok(Self::from_cold_root(
            self.store.clone(),
            handle,
            root.len,
            root.summary.clone(),
        ))
    }
}

/// The handle `link` is persisted behind, persisting it and its resident
/// descendants first if it is resident.
fn persisted<K, V, S, N>(
    link: &Link<K, V, S, N::Handle>,
    store: &N,
    root: &Root<K, V, S, N>,
) -> Result<N::Handle, N::Error>
where
    K: Clone,
    V: Clone,
    S: Summary<K, V>,
    N: NodeStore<K, V, S>,
{
    let node = match link {
        Link::Cold(handle) => return Ok(handle.clone()),
        Link::Resident(node) => node,
    };
    if let Some(page) = node.page() {
        return Ok(page);
    }
    store.once(node.id(), root.evicts(), || {
        let handle = match &node.body {
            Body::Branch(children)
                if children
                    .iter()
                    .any(|child| matches!(child.link, Link::Resident(_))) =>
            {
                let children = children
                    .iter()
                    .map(|child| {
                        let handle = persisted(&child.link, store, root)?;
                        Ok(Child::cold(
                            child.first().clone(),
                            child.len(),
                            child.summary().clone(),
                            handle,
                        ))
                    })
                    .collect::<Result<Vec<_>, N::Error>>()?;
                store.persist(&Node::new(Body::Branch(children)))
            }
            Body::Branch(_) | Body::Leaf(_) => store.persist(node),
        }?;
        // One tree's root can be another's child, so a root is offered too.
        root.schedule(store, &handle, Some(node));
        Ok(handle)
    })
}
