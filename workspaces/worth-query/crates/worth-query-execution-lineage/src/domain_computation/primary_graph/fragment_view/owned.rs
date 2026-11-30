//! Owned children through the original native `(owner, key)` reads.
use super::super::invariant_projection::operation_reader::decision_plan::owned_children::{
    OwnedChildKey, OwnedRelationNames,
};
use super::{FragmentDenial, ObservedEntity, ReadPort, Reading, View};
use std::marker::PhantomData;
use worth_query_declaration::facade::application_schema::fragment::{
    Entity, Fragment, FragmentDefinition, In, RelationFrom, Scalar,
};

impl<F: Fragment, Port: ReadPort + ?Sized> View<'_, F, Reading<'_, Port>> {
    /// Read the child holding `key` under `owner`, in work logarithmic in the
    /// owner's children. The decision depends on that one point whether it was
    /// present or absent: a sibling key never makes it stale, and a child later
    /// taking an absent key always does. The operation must declare reads of
    /// the relation and of its key column.
    #[inline(always)]
    pub fn owned_child_by_key<R, Key, EP, RP>(
        &mut self,
        owner: &ObservedEntity<R::To>,
        _: R,
        key: &Key,
    ) -> Result<Option<ObservedEntity<R::From>>, FragmentDenial>
    where
        R: RelationFrom + In<F::Members, (EP, RP), (F, R::From)>,
        Key: 'static,
        F::Bindings: Scalar<Key>,
    {
        let relation = installed::<R>(self.definition)?;
        let key = OwnedChildKey::encoded::<<F::Bindings as Scalar<Key>>::Binding>(key);
        let child = self
            .access
            .port
            .owned_child_by_key(&owner.erased, relation, key)?;
        Ok(child.map(observed))
    }

    /// Read every child of `owner` in `(key, child identity)` order, the same
    /// across warm edits and a cold reopen. The decision depends on the whole
    /// membership and on each member's key. The operation must declare reads of
    /// the relation and of its key column.
    #[inline(always)]
    pub fn owned_children<R, EP, RP>(
        &mut self,
        owner: &ObservedEntity<R::To>,
        _: R,
    ) -> Result<Vec<ObservedEntity<R::From>>, FragmentDenial>
    where
        R: RelationFrom + In<F::Members, (EP, RP), (F, R::From)>,
    {
        let relation = installed::<R>(self.definition)?;
        let children = self.access.port.owned_children(&owner.erased, relation)?;
        Ok(children.into_iter().map(observed).collect())
    }
}

fn installed<R: RelationFrom>(
    definition: &FragmentDefinition,
) -> Result<OwnedRelationNames<'_>, FragmentDenial> {
    let relation =
        definition
            .relation::<R::From, R>()
            .ok_or(FragmentDenial::MemberNotInstalled {
                entity: R::From::NAME,
                member: R::NAME,
            })?;
    Ok(OwnedRelationNames {
        relation: &relation.name,
        child: &relation.from,
        owner: &relation.to,
    })
}

fn observed<E>(erased: super::ErasedObserved) -> ObservedEntity<E> {
    ObservedEntity {
        erased,
        marker: PhantomData,
    }
}
