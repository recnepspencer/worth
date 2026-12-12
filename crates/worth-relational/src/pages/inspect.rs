use super::{node, PageCodec, Pages};
use crate::Error;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use worth_id::usize_to_u64;
use worth_ptree::{Link, NodeBody, Summary};
use worth_store::{PageRef, PagedNodeStore};

pub(super) struct Audit {
    pub(super) blobs: Option<worth_store::BlobStore>,
    active: AtomicBool,
    remaining: AtomicU64,
}

impl Pages {
    pub(crate) fn inspect_root<K, V, S>(&self, root: Option<PageRef>) -> Result<(), Error>
    where
        K: PageCodec + Ord + Clone,
        V: PageCodec,
        S: PageCodec + Summary<K, V> + PartialEq,
    {
        if self.inspecting()
            && let Some(page) = root
        {
            let (node, _) = node::load::<K, V, S>(self, page)?;
            tree::<K, V, S>(self, page, node.len(), node.summary())?;
        }
        Ok(())
    }

    pub(crate) fn inspection(
        store: PagedNodeStore,
        entries: u64,
        blobs: Option<worth_store::BlobStore>,
    ) -> Self {
        let mut pages = Self::new(store);
        pages.audit = Some(Arc::new(Audit {
            blobs,
            active: AtomicBool::new(true),
            remaining: AtomicU64::new(entries),
        }));
        pages
    }

    pub(super) fn inspecting(&self) -> bool {
        self.audit
            .as_ref()
            .is_some_and(|audit| audit.active.load(Ordering::Relaxed))
    }

    pub(crate) fn finish_inspection(&self, limit: u64) -> Result<u64, Error> {
        let audit = self
            .audit
            .as_ref()
            .ok_or(Error::Corrupt("missing inspection"))?;
        audit.active.store(false, Ordering::Relaxed);
        Ok(limit - audit.remaining.load(Ordering::Relaxed))
    }
}

pub(super) fn tree<K, V, S>(
    pages: &Pages,
    root: PageRef,
    len: usize,
    summary: &S,
) -> Result<(), Error>
where
    K: PageCodec + Ord + Clone,
    V: PageCodec,
    S: PageCodec + Summary<K, V> + PartialEq,
{
    let audit = pages
        .audit
        .as_ref()
        .ok_or(Error::Corrupt("missing inspection"))?;
    audit
        .remaining
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |remaining| {
            remaining.checked_sub(usize_to_u64(len))
        })
        .map_err(|_| {
            Error::Store(worth_store::Error::TooLarge {
                bytes: usize_to_u64(len),
                limit: audit.remaining.load(Ordering::Relaxed),
            })
        })?;
    let mut stack = vec![(root, len, summary.clone(), None, 0usize)];
    let mut previous = None;
    let mut height = None;
    while let Some((page, expected, measure, first, depth)) = stack.pop() {
        let (node, _) = node::load::<K, V, S>(pages, page)?;
        if expected == 0 || node.len() != expected || node.summary() != &measure {
            return Err(Error::Corrupt("checkpoint subtree measure"));
        }
        let actual = match node.body() {
            NodeBody::Leaf(entries) => {
                if height.replace(depth).is_some_and(|old| old != depth) {
                    return Err(Error::Corrupt("unequal tree heights"));
                }
                let (key, _) = entries.first().ok_or(Error::Corrupt("empty leaf"))?;
                if previous.as_ref().is_some_and(|last| last >= key) {
                    return Err(Error::Corrupt("overlapping tree children"));
                }
                previous = entries.last().map(|(key, _)| key.clone());
                key
            }
            NodeBody::Branch(children) => {
                for child in children.iter().rev() {
                    let Link::Cold(handle) = child.link() else {
                        return Err(Error::Corrupt("resident checkpoint child"));
                    };
                    stack.push((
                        *handle,
                        child.len(),
                        child.summary().clone(),
                        Some(child.first().clone()),
                        depth + 1,
                    ));
                }
                children
                    .first()
                    .ok_or(Error::Corrupt("empty branch"))?
                    .first()
            }
        };
        if first.as_ref().is_some_and(|key| key != actual) {
            return Err(Error::Corrupt("checkpoint separator"));
        }
    }
    Ok(())
}
