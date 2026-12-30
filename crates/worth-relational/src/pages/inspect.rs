use super::{node, PageCodec, Pages};
use crate::Error;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use worth_id::usize_to_u64;
use worth_ptree::{Link, NodeBody, Summary};
use worth_store::{PageRef, PagedNodeStore};

pub(super) struct Audit {
    pub(super) blobs: Option<worth_store::BlobReadView>,
    active: AtomicBool,
    budget: Mutex<Budget>,
}

struct Budget {
    remaining: u64,
    roots: BTreeSet<(PageRef, u64)>,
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

    pub fn inspection(
        store: PagedNodeStore,
        entries: u64,
        blobs: Option<worth_store::BlobReadView>,
    ) -> Self {
        let mut pages = Self::new(store);
        pages.audit = Some(Arc::new(Audit {
            blobs,
            active: AtomicBool::new(true),
            budget: Mutex::new(Budget {
                remaining: entries,
                roots: BTreeSet::new(),
            }),
        }));
        pages
    }

    pub(crate) fn inspecting(&self) -> bool {
        self.audit
            .as_ref()
            .is_some_and(|audit| audit.active.load(Ordering::Relaxed))
    }

    pub fn finish_inspection(&self, limit: u64) -> Result<u64, Error> {
        let audit = self
            .audit
            .as_ref()
            .ok_or(Error::Corrupt("missing inspection"))?;
        audit.active.store(false, Ordering::Relaxed);
        let mut budget = audit.budget.lock().map_err(|_| Error::Poisoned)?;
        budget.roots.clear();
        Ok(limit - budget.remaining)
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
    // Reachability and schema validation decode the same cold commits again.
    // Charge a typed root once, but validate every incoming length and summary.
    let format = super::PagedTreeStore::<K, V, S>::NODE_FORMAT.wire_tag();
    let first_visit = {
        let mut budget = audit.budget.lock().map_err(|_| Error::Poisoned)?;
        let fresh = budget.roots.insert((root, format));
        if fresh {
            budget.remaining = budget
                .remaining
                .checked_sub(usize_to_u64(len))
                .ok_or(Error::Corrupt("checkpoint entry limit"))?;
        }
        fresh
    };
    let mut stack = vec![(root, len, summary.clone(), None, 0usize)];
    let mut previous = None;
    let mut height = None;
    while let Some((page, expected, measure, first, depth)) = stack.pop() {
        let (node, _) = node::load::<K, V, S>(pages, page)?;
        if expected == 0 || node.len() != expected || node.summary() != &measure {
            return Err(Error::Corrupt("checkpoint subtree measure"));
        }
        if !first_visit {
            // The immutable descendants were already checked under this codec.
            return Ok(());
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
