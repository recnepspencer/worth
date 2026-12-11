//! A session sees only its own handles. A weak reference to the cursor's
//! current footprint survives a refold and expires on close or drop.

use std::sync::{Arc, Mutex, Weak};

use worth_query_decl::{Declares, FieldRef, FieldType, WorthEntity};
use worth_relational::{Reader, WatchFootprint};

use super::Session;
use crate::Error;

/// One live handle, numbered locally in its opening session.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct LiveId(u64);

#[derive(Default)]
pub(super) struct Watches {
    next: u64,
    open: Vec<(LiveId, Reader, Weak<Mutex<WatchFootprint>>)>,
}

impl<P> Session<P> {
    pub(crate) fn track(&self, watch: &Arc<Mutex<WatchFootprint>>) -> Result<LiveId, Error> {
        let mut watches = self.watches.lock()?;
        watches.open.retain(|(_, _, held)| held.strong_count() > 0);
        let id = LiveId(watches.next);
        watches.next += 1;
        watches
            .open
            .push((id, self.reader(), Arc::downgrade(watch)));
        Ok(id)
    }

    /// Open live queries of this session and purpose watching `field`,
    /// in opening order. This tests the declared footprint, independent
    /// of whether any row currently matches the query.
    pub fn live_impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<Vec<LiveId>, Error>
    where
        P: Declares<E>,
    {
        self.core.open_view(self.branch()?, self.reader(), None)?;
        let table = E::ENTITY.table();
        let aspect = self.core.lowered.layout(table)?.aspect_of(field.index())?;
        let mut found = Vec::new();
        for (id, reader, held) in &self.watches.lock()?.open {
            if *reader == self.reader()
                && let Some(watch) = held.upgrade()
                && watch.lock()?.watches(table, aspect)
            {
                found.push(*id);
            }
        }
        Ok(found)
    }
}
