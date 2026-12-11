//! Co-disclosure classes for suite schemas: a child table disclosed with
//! an owner table through one relation, with one owner row per cluster
//! holding every child row of that cluster.

use worth_authz::{RebacPolicy, RelationKind};
use worth_id::{EntityId, ScopeKey, TableId};
use worth_relational::{Error, RelationDecl, SchemaBuilder, Tx};
use worth_value::{DeleteRule, GraphLaw};

/// `child` rows disclosed with the `owner` row they point at through
/// relation `via`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Class {
    pub(crate) child: TableId,
    pub(crate) owner: TableId,
    pub(crate) via: u32,
}

impl Class {
    /// Declares the class on `schema`, with its `via` relation. The owner
    /// table is declared by the caller.
    pub(crate) fn declare(self, schema: SchemaBuilder) -> SchemaBuilder {
        schema
            .relation(self.relation())
            .disclosed_with(self.child, self.owner, self.via)
    }

    /// The `via` relation: at most one owner per child, in the child's
    /// cluster, deleting the children with their owner.
    pub(crate) fn relation(self) -> RelationDecl {
        let laws = [
            GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            GraphLaw::SamePartition,
            GraphLaw::OnDelete(DeleteRule::Cascade),
        ];
        RelationDecl::new(self.via, self.child, self.owner).laws(&laws)
    }

    /// `policy`, inheriting the owner's rights through `via`.
    pub(crate) fn inherited(self, policy: RebacPolicy) -> RebacPolicy {
        policy.inherit_through(RelationKind::new(self.via))
    }

    /// The owner row of `cluster`.
    pub(crate) fn owner_of(self, cluster: u64) -> EntityId {
        EntityId::new(self.owner, cluster, 0)
    }

    /// A new child row in `cluster` and `scope`, under the cluster's owner.
    pub(crate) fn create(
        self,
        tx: &mut Tx,
        cluster: u64,
        scope: ScopeKey,
    ) -> Result<EntityId, Error> {
        let child = tx.create(self.child, cluster, scope)?;
        self.adopt(tx, child, cluster, scope)?;
        Ok(child)
    }

    /// Puts `child`, placed in `cluster` and `scope`, under the cluster's
    /// owner, which it places first when the cluster has none yet.
    pub(crate) fn adopt(
        self,
        tx: &mut Tx,
        child: EntityId,
        cluster: u64,
        scope: ScopeKey,
    ) -> Result<(), Error> {
        let owner = self.owner_of(cluster);
        if !tx.exists(owner)? {
            tx.insert(owner, cluster, scope)?;
        }
        tx.relate(self.via, child, owner)
    }
}
