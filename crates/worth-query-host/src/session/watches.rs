//! A session sees only its own handles. A weak reference to the cursor's
//! current footprint survives a refold and expires on close or drop.

use std::sync::{Arc, Mutex, Weak};

use worth_query_decl::lowering::{Declares, Entity, FieldRef, FieldType, WorthEntity};
use worth_relational::{Reader, WatchFootprint};

use super::Session;
use crate::Error;

/// One live handle, numbered locally in its opening session.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct LiveId(u64);

#[derive(Default)]
pub(crate) struct Watches {
    next: u64,
    sweep_in: usize,
    page: Weak<super::SharedPage>,
    open: Vec<(LiveId, Reader, Weak<Mutex<WatchFootprint>>)>,
}

impl Watches {
    pub(crate) fn shared_page(&mut self) -> Arc<super::SharedPage> {
        self.page.upgrade().unwrap_or_else(|| {
            let page = Arc::default();
            self.page = Arc::downgrade(&page);
            page
        })
    }

    pub(crate) fn track(&mut self, reader: Reader, watch: &Arc<Mutex<WatchFootprint>>) -> LiveId {
        // After a sweep, allow one opening per survivor before the next.
        if self.sweep_in == 0 {
            self.open.retain(|(_, _, held)| held.strong_count() > 0);
            self.sweep_in = self.open.len();
        } else {
            self.sweep_in -= 1;
        }
        let id = LiveId(self.next);
        self.next += 1;
        self.open.push((id, reader, Arc::downgrade(watch)));
        id
    }
}

impl<P> Session<P> {
    /// Open live queries of this session and purpose watching `field`,
    /// in opening order. This tests the declared footprint, independent
    /// of whether any row currently matches the query.
    #[inline]
    pub fn live_impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<Vec<LiveId>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.inner.live_impact::<E, T, I>(field)
    }
}

impl crate::session::SessionCore {
    fn live_impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<Vec<LiveId>, Error> {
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
