//! Open append handles, so a WAL append does not reopen its segment.

use std::collections::BTreeMap;
use std::fs::File;
use std::sync::{Arc, Mutex, MutexGuard};

/// The most handles kept open at once; the least recently used is closed.
const CAPACITY: usize = 16;

/// One open artifact and the length this handle has written it to.
pub(crate) struct AppendHandle {
    pub(crate) file: File,
    pub(crate) len: u64,
}

/// A bounded cache of open append handles, keyed by artifact name.
///
/// Every operation that moves or cuts an artifact (`atomic_replace`,
/// `truncate`, `remove`) forgets its handle first, so a cached length never
/// outlives the bytes it described.
#[derive(Default)]
pub(super) struct ArtifactAppendHandleCache {
    inner: Mutex<Handles>,
}

#[derive(Default)]
struct Handles {
    open: BTreeMap<String, (u64, Arc<Mutex<AppendHandle>>)>,
    clock: u64,
}

impl ArtifactAppendHandleCache {
    fn handles(&self) -> MutexGuard<'_, Handles> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The cached handle for `name`, opening it with `open` on a miss.
    pub(super) fn get_or_open(
        &self,
        name: &str,
        open: impl FnOnce() -> std::io::Result<AppendHandle>,
    ) -> std::io::Result<Arc<Mutex<AppendHandle>>> {
        let mut handles = self.handles();
        handles.clock += 1;
        let now = handles.clock;
        if let Some((used, handle)) = handles.open.get_mut(name) {
            *used = now;
            return Ok(handle.clone());
        }
        let handle = Arc::new(Mutex::new(open()?));
        if handles.open.len() >= CAPACITY {
            let oldest = handles
                .open
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(name, _)| name.clone());
            if let Some(oldest) = oldest {
                handles.open.remove(&oldest);
            }
        }
        handles.open.insert(name.to_owned(), (now, handle.clone()));
        Ok(handle)
    }

    /// The cached handle for `name`, if one is open.
    pub(crate) fn get(&self, name: &str) -> Option<Arc<Mutex<AppendHandle>>> {
        self.handles()
            .open
            .get(name)
            .map(|(_, handle)| handle.clone())
    }

    pub(crate) fn forget(&self, name: &str) {
        self.handles().open.remove(name);
    }
}
