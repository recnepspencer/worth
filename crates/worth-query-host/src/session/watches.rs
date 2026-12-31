//! Shared page handle for live queries.

use std::sync::{Arc, Mutex, Weak};

use worth_relational::{Reader, WatchFootprint};

pub(crate) use worth_query_runtime::LiveId;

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
        if self.sweep_in == 0 {
            self.open.retain(|(_, _, held)| held.strong_count() > 0);
            self.sweep_in = self.open.len();
        } else {
            self.sweep_in -= 1;
        }
        let id = LiveId::new(self.next);
        self.next += 1;
        self.open.push((id, reader, Arc::downgrade(watch)));
        id
    }

    pub(crate) fn impact(
        &self,
        reader: Reader,
        table: worth_id::TableId,
        aspect: worth_id::SchemaAspectId,
    ) -> Result<Vec<LiveId>, crate::Error> {
        let mut found = Vec::new();
        for (id, owner, held) in &self.open {
            if *owner == reader
                && let Some(watch) = held.upgrade()
                && watch.lock()?.watches(table, aspect)
            {
                found.push(*id);
            }
        }
        Ok(found)
    }
}
