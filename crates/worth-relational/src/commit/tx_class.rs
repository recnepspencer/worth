//! Creating the rows of a co-disclosure class where its placement laws put
//! them: an owner row alone in a cluster derived from its own identity,
//! and a child row in its owner's cluster and scope, pointing at it
//! through the class's `via`. A placer that creates class rows only here
//! never meets the laws' refusals.

use worth_id::{usize_to_u64, Derivation, Domain, EntityId, ScopeKey, TableId};
use worth_value::GraphBreach;

use super::Tx;
use crate::rows::{in_range, require, sources, RESERVED_CLUSTERS};
use crate::Error;

/// The cluster owner row `entity` is created in: derived from its identity
/// alone, in the upper half of the application clusters, where no
/// [`cluster_of`](crate::cluster_of) of a scope below 2^62 lands. Two
/// owners meeting in one cluster are refused by the class laws, never
/// disclosed together.
fn owner_cluster(entity: EntityId) -> u64 {
    let word = Derivation::new(Domain::OwnerCluster)
        .fixed(&entity.to_le_bytes())
        .word();
    let half = RESERVED_CLUSTERS / 2;
    half + word % half
}

const MAX_CLASS_MOVE_CHILDREN: u64 = 512;

impl Tx {
    /// Bound all incoming class relations together before staging any writes.
    pub(super) fn move_members(
        &mut self,
        entity: EntityId,
        moving: bool,
    ) -> Result<Vec<EntityId>, Error> {
        let classes = self.schema.classes();
        if classes.child(entity.table()).is_some() {
            return Err(Error::Law {
                law: GraphBreach::CrossContext,
                entity,
            });
        }
        if !moving {
            return Ok(Vec::new());
        }
        let mut members = vec![entity];
        for via in classes.vias_into(entity.table()) {
            let count = self.rows.count(&in_range(entity, via))?;
            if count > MAX_CLASS_MOVE_CHILDREN - usize_to_u64(members.len() - 1) {
                return Err(Error::Law {
                    law: GraphBreach::Cardinality,
                    entity,
                });
            }
            members.extend(sources(&mut self.rows, entity, via)?);
        }
        Ok(members)
    }

    /// Creates a row of `table`, the owner table of a co-disclosure class,
    /// in `scope`, in the cluster [`owner_cluster`] derives for it.
    pub fn create_owner(&mut self, table: TableId, scope: ScopeKey) -> Result<EntityId, Error> {
        let classes = self.schema.classes();
        if classes.class_of(table) != Some(table) {
            return Err(Error::Schema(
                "a row created as an owner is of a table some class is disclosed with",
            ));
        }
        let entity = self.mint(table);
        self.insert(entity, owner_cluster(entity), scope)?;
        Ok(entity)
    }

    /// Creates a row of child table `table` disclosed with `owner`: in its
    /// owner's cluster and scope, pointing at it through the class's `via`.
    pub fn create_child(&mut self, table: TableId, owner: EntityId) -> Result<EntityId, Error> {
        let class =
            (self.schema.classes().child(table)).filter(|class| class.owner == owner.table());
        let Some(class) = class else {
            return Err(Error::Schema(
                "a row created as a child is of a table disclosed with its owner's table",
            ));
        };
        let placement = require(&mut self.rows, owner)?;
        let entity = self.mint(table);
        self.insert(entity, placement.cluster, placement.scope)?;
        self.relate(class.via, entity, owner)?;
        Ok(entity)
    }
}
