//! One weak row per entity in a registered query. A page retires only
//! the keys it held. Other readers and newer disclosures remain live.
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, Weak},
};
use worth_http::Error;
use worth_query_decl::EntityId;
use worth_query_host::DisclosedEntity;

type Rows<E> = BTreeMap<EntityId, Weak<DisclosedEntity<E>>>;
pub(super) type Pool<E> = Arc<Mutex<Rows<E>>>;
type PageRows<E> = Box<[Arc<DisclosedEntity<E>>]>;

pub(super) struct Baseline<E> {
    pool: Pool<E>,
    rows: Option<PageRows<E>>,
}

impl<E> Baseline<E> {
    pub(super) fn new(pool: Pool<E>) -> Self {
        Self { pool, rows: None }
    }

    pub(super) fn current(&self) -> Option<&[Arc<DisclosedEntity<E>>]> {
        self.rows.as_deref()
    }

    pub(super) fn replace(&mut self, rows: Vec<DisclosedEntity<E>>) -> Result<(), Error> {
        let mut pool = self.pool.lock().map_err(|_| Error::Transport)?;
        // Acquire the next page before releasing the old one so even the
        // sole reader can reuse unchanged rows. Equality covers every field.
        let next = rows
            .into_iter()
            .map(|row| {
                if let Some(shared) = pool.get(&row.entity()).and_then(Weak::upgrade)
                    && shared.fields().eq(row.fields())
                {
                    return shared;
                }
                let row = Arc::new(row);
                pool.insert(row.entity(), Arc::downgrade(&row));
                row
            })
            .collect();
        if let Some(old) = self.rows.replace(next) {
            release(&mut pool, old);
        }
        Ok(())
    }
}

impl<E> Drop for Baseline<E> {
    fn drop(&mut self) {
        if let Some(old) = self.rows.take() {
            let mut pool = self.pool.lock().unwrap_or_else(|e| e.into_inner());
            release(&mut pool, old);
        }
    }
}

fn release<E>(pool: &mut Rows<E>, old: PageRows<E>) {
    for row in old {
        let id = row.entity();
        drop(row);
        // A different disclosure may have replaced this key already.
        if pool.get(&id).is_some_and(|entry| entry.strong_count() == 0) {
            pool.remove(&id);
        }
    }
}
