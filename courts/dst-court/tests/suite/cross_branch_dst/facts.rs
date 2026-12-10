//! What one side of a gesture holds: the rows and link edges of every
//! known item as one reader observes them from one snapshot. The
//! administrator's facts of the target are the ground truth a gesture is
//! judged by; the merger's facts of the source are what it could read
//! there.

use std::collections::{BTreeMap, BTreeSet};

use worth_query_host::{EntityId, Error, PinnedSnapshot, ReadAccess, WalkDirection};

use super::super::governed_home::{Gov, Item, Linked};
use super::world::World;

/// One reader's view of every known item from one snapshot.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Facts {
    /// Each item the reader sees, with its amount.
    pub rows: BTreeMap<EntityId, Option<i64>>,
    /// Each link edge between items the reader sees.
    pub links: BTreeSet<(EntityId, EntityId)>,
}

impl Facts {
    /// Every known item as `pin`'s reader observes it.
    pub fn read(world: &World, pin: &PinnedSnapshot<Gov>) -> Result<Self, Error> {
        let mut facts = Self::default();
        for (item, _) in &world.items {
            if !pin.exists(*item)? {
                continue;
            }
            let amount = pin.read(*item)?.value(Item::AMOUNT)?.present();
            facts.rows.insert(item.id(), amount);
            for (depth, to) in pin.walk::<Linked>(item.id(), WalkDirection::Out)? {
                if depth == 1 {
                    facts.links.insert((item.id(), to));
                }
            }
        }
        Ok(facts)
    }

    /// The items whose row differs between `self` and `after`.
    pub fn changed_rows(&self, after: &Self) -> BTreeSet<EntityId> {
        let keys = self.rows.keys().chain(after.rows.keys());
        keys.filter(|key| self.rows.get(key) != after.rows.get(key))
            .copied()
            .collect()
    }

    /// The link edges written between `self` and `after`, either way.
    pub fn changed_links(&self, after: &Self) -> BTreeSet<(EntityId, EntityId)> {
        self.links
            .symmetric_difference(&after.links)
            .copied()
            .collect()
    }
}
