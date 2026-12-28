//! A typed projection of live memo admissions. Neither durability nor
//! validity lives here: only a validated admission can open its slot.
//! The last reference to the admission retires every typed projection.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Default)]
pub struct MemoResidency(Mutex<Vec<Box<dyn FnOnce() + Send + Sync>>>);

impl Drop for MemoResidency {
    fn drop(&mut self) {
        for release in self
            .0
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
        {
            release();
        }
    }
}

type Key = ([u8; 32], worth_id::CommitId);
type Slot<T> = (std::sync::Weak<MemoResidency>, Arc<Mutex<Option<Arc<T>>>>);

/// Typed storage for immutable outputs. Keep one per output type and share
/// it across readers. A slot never outlives its resident memo.
pub struct SharedOutputs<T>(Arc<Mutex<BTreeMap<Key, Vec<Slot<T>>>>>);

impl<T> Default for SharedOutputs<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl MemoResidency {
    /// Only an identical admission can reuse a projection. In particular
    /// a reopened home can hold the same binding at the same commit.
    pub fn resolve<T: Send + Sync + 'static, E>(
        self: &Arc<Self>,
        outputs: &SharedOutputs<T>,
        key: Key,
        decode: impl FnOnce() -> Result<T, E>,
    ) -> Result<Arc<T>, E> {
        let slot = self.slot(outputs, key);
        let mut value = slot.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(output) = &*value {
            return Ok(output.clone());
        }
        let output = Arc::new(decode()?);
        *value = Some(output.clone());
        Ok(output)
    }

    fn slot<T: Send + Sync + 'static>(
        self: &Arc<Self>,
        outputs: &SharedOutputs<T>,
        key: Key,
    ) -> Arc<Mutex<Option<Arc<T>>>> {
        let mut table = outputs.0.lock().unwrap_or_else(PoisonError::into_inner);
        let bucket = table.entry(key).or_default();
        let id = Arc::downgrade(self);
        let slot = if let Some((_, slot)) = bucket.iter().find(|(owner, _)| owner.ptr_eq(&id)) {
            slot.clone()
        } else {
            let weak = Arc::downgrade(&outputs.0);
            let slot = Arc::default();
            bucket.push((id.clone(), Arc::clone(&slot)));
            let release = move || {
                let Some(table) = weak.upgrade() else { return };
                let mut table = table.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(bucket) = table.get_mut(&key)
                    && let Some(i) = bucket.iter().position(|(owner, _)| owner.ptr_eq(&id))
                {
                    let removed = bucket.swap_remove(i);
                    if bucket.is_empty() {
                        table.remove(&key);
                    }
                    drop(table);
                    drop(removed);
                }
            };
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(Box::new(release));
            slot
        };
        drop(table);
        slot
    }
}
