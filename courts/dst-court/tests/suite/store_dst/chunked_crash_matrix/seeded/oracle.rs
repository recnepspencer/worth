//! The seeded home's oracle: the home holds exactly the model, and a
//! commit whose acknowledgement was lost landed whole or not at all.

use super::{Model, World};
use worth_query_host::SnapshotRead;

impl World {
    /// Whether the home holds what `after` adds to the model, deciding a
    /// commit whose acknowledgement was lost; a commit holds all of it or
    /// none.
    pub(super) fn holds(&self, after: &Model) -> bool {
        let session = self.home().session(self.who).expect("a session");
        let pinned = session.pin().expect("a pin");
        let exists = |id| pinned.exists(id).expect("existence");
        let plates = &after.plates[self.model.plates.len()..];
        let landed = plates.iter().filter(|(id, _)| exists(*id)).count();
        assert!(
            landed == 0 || landed == plates.len(),
            "a commit lands whole"
        );
        if !plates.is_empty() {
            return landed > 0;
        }
        if after.deleted.len() > self.model.deleted.len() {
            return !pinned
                .exists(*after.deleted.last().expect("the world recorded one"))
                .expect("existence");
        }
        if after.solids.len() > self.model.solids.len() {
            return pinned
                .exists(after.solids.last().expect("the world recorded one").0)
                .expect("existence");
        }
        let reshelled = after
            .solids
            .iter()
            .zip(&self.model.solids)
            .find(|(a, b)| a.1 != b.1);
        reshelled.is_some_and(|((id, row), _)| pinned.row(*id).expect("the row") == *row)
    }

    /// The home holds exactly the model.
    pub(super) fn check(&self) {
        let session = self.home().session(self.who).expect("a session");
        let pinned = session.pin().expect("a pin");
        for (id, row) in &self.model.plates {
            assert_eq!(&pinned.row(*id).expect("the row"), row);
        }
        for (id, row) in &self.model.solids {
            assert_eq!(&pinned.row(*id).expect("the row"), row);
        }
        for id in &self.model.deleted {
            assert!(
                !pinned.exists(*id).expect("existence"),
                "a deleted solid stays deleted"
            );
        }
    }
}
