//! Name observations route through the same resolver used to read the answer.
use crate::naming::{
    resolve_selected, EntityLineage, LineageSource, NameHolder, NameKind, OfEntity, PersistentName,
    Record,
};
use crate::{Error, ReadView, WatchFootprint};
use worth_value::PersistentNameId;

/// Collect only the records the existing resolver traverses. The private
/// posting includes a miss, since a later birth can make it visible.
struct Routing<'a> {
    view: &'a ReadView,
    watch: WatchFootprint,
}

impl LineageSource for Routing<'_> {
    type Fault = Error;
    fn record(&mut self, name: PersistentNameId) -> Result<Option<Record>, Error> {
        self.watch.name_route(crate::naming::lineage_key(name));
        let found = self.view.record(name)?;
        if let Some(record) = &found
            && let NameHolder::Entity(id) = record.state.holder()
        {
            self.watch = std::mem::take(&mut self.watch).row(
                self.view,
                id,
                crate::FieldSelection::Fields(Default::default()),
            );
        }
        Ok(found)
    }
    fn visible(&mut self, record: &Record) -> Result<bool, Error> {
        self.view.visible(record)
    }
}

impl WatchFootprint {
    pub fn watch_name(self, view: &ReadView, read: &crate::RecordedRead) -> Result<Self, Error> {
        let mut route = Routing { view, watch: self };
        if let crate::RecordedRead::Resolution(name, selection) = read {
            resolve_selected(&mut route, OfEntity::TAG, *name, selection)?;
        } else if let crate::RecordedRead::Lineage(name, _) = read {
            EntityLineage::visible(&mut route, (), PersistentName::minted(*name))?;
        } else if let crate::RecordedRead::HeldName(row) = read {
            if let Some(key) = crate::naming::holder_key(NameHolder::Entity(*row)) {
                route.watch.name_route(key);
            }
            route.watch = route.watch.row(
                view,
                *row,
                crate::FieldSelection::Fields(Default::default()),
            );
        } else {
            return Err(Error::Corrupt("expected a naming observation"));
        }
        Ok(route.watch)
    }
}
