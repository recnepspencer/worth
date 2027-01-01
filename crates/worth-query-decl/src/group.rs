//! Typed addresses for ordinary and managed producer subjects.
use crate::decl::WorthEntity;
use crate::decl::WorthSubject;
use crate::field::FieldType;
use crate::{decl::ClassChild, decl::ComponentJoin, decl::GroupDecl, EntityId, EntityRef, Error};
use std::any::TypeId;
use std::cmp::Ordering;
use worth_value::Value;

impl<E: WorthEntity> WorthSubject for E {
    type Ref = EntityRef<E>;
    type Input = E;
    const GROUP: Option<GroupDecl> = None;
    fn bind(id: EntityId, _: &[Value]) -> Result<Self::Ref, Error> {
        EntityRef::new(id)
    }
}

/// The typed address excludes incarnation. A pin resolves it in its own head.
// v2-guard: law-trait
pub trait WorthGroup: Sized + WorthSubject<Ref = GroupRef<Self>, Input = Self::Row> {
    type Row: WorthEntity;
    /// Reference field used as the first component of this address.
    const VIA: u16;
    type Owner: WorthEntity;
    type Key: GroupKey;
    const NAME: &'static str;
}

/// Canonical field scalar or tuple for a managed group.
// v2-guard: law-trait
pub trait GroupKey: Clone + Ord + Send + Sync + 'static {
    fn values(&self) -> Result<Vec<Value>, Error>;
    fn from_values(values: &[Value]) -> Result<Self, Error>;
}

impl<T: FieldType + Clone + Ord + Send + Sync + 'static> GroupKey for T {
    fn values(&self) -> Result<Vec<Value>, Error> {
        Ok(vec![self.clone().to_value()?])
    }
    fn from_values(values: &[Value]) -> Result<Self, Error> {
        let [value] = values else {
            return Err(Error::invalid("group", "wrong number of group fields"));
        };
        T::from_value(value)
    }
}

/// Group key shapes that identify an entire disclosure-owner group.
// v2-guard: law-trait
pub trait OwnerGroupKey<O: WorthEntity>: GroupKey {
    fn from_owner(owner: EntityRef<O>) -> Self;
}

impl<O: WorthEntity> OwnerGroupKey<O> for EntityRef<O> {
    fn from_owner(owner: EntityRef<O>) -> Self {
        owner
    }
}

impl<O: WorthEntity> OwnerGroupKey<O> for (EntityRef<O>,) {
    fn from_owner(owner: EntityRef<O>) -> Self {
        (owner,)
    }
}

/// Anything that addresses a group of reduction `G`: `&GroupRef<G>`,
/// `GroupRef<G>`, or `EntityRef<G::Owner>` directly for owner-keyed groups.
// v2-guard: law-trait
pub trait ReductionKey<G: WorthGroup> {
    fn into_group_ref(self) -> GroupRef<G>;
}

impl<G: WorthGroup> ReductionKey<G> for &GroupRef<G> {
    fn into_group_ref(self) -> GroupRef<G> {
        self.clone()
    }
}

impl<G: WorthGroup> ReductionKey<G> for GroupRef<G> {
    fn into_group_ref(self) -> GroupRef<G> {
        self
    }
}

impl<G: WorthGroup> ReductionKey<G> for EntityRef<G::Owner>
where
    G::Key: OwnerGroupKey<G::Owner>,
{
    fn into_group_ref(self) -> GroupRef<G> {
        GroupRef::new(self, G::Key::from_owner(self))
    }
}

macro_rules! group_key {
    ($($ty:ident $field:ident),+) => {
        impl<$($ty: FieldType + Clone + Ord + Send + Sync + 'static),+> GroupKey for ($($ty,)+) {
            fn values(&self) -> Result<Vec<Value>, Error> {
                let ($($field,)+) = self;
                Ok(vec![$($field.clone().to_value()?),+])
            }
            fn from_values(values: &[Value]) -> Result<Self, Error> {
                let [$($field),+] = values else {
                    return Err(Error::invalid("group", "wrong number of group fields"));
                };
                Ok(($($ty::from_value($field)?,)+))
            }
        }
    };
}
group_key!(A a);
group_key!(A a, B b);
group_key!(A a, B b, C c);
group_key!(A a, B b, C c, D d);

pub struct GroupRef<G: WorthGroup> {
    owner: EntityRef<G::Owner>,
    key: G::Key,
}

impl<G: WorthGroup> GroupRef<G> {
    pub fn new(owner: EntityRef<G::Owner>, key: G::Key) -> Self {
        Self { owner, key }
    }
    pub fn owner(&self) -> EntityRef<G::Owner> {
        self.owner
    }
    pub fn key(&self) -> &G::Key {
        &self.key
    }
}
impl<G: WorthGroup> Clone for GroupRef<G> {
    fn clone(&self) -> Self {
        Self::new(self.owner, self.key.clone())
    }
}
impl<G: WorthGroup> Ord for GroupRef<G> {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.owner, &self.key).cmp(&(other.owner, &other.key))
    }
}
impl<G: WorthGroup> PartialOrd for GroupRef<G> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl<G: WorthGroup> PartialEq for GroupRef<G> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl<G: WorthGroup> Eq for GroupRef<G> {}

mod sealed {
    // v2-guard: law-trait
    pub trait Members {}
    impl<G: super::WorthGroup> Members for super::GroupRef<G> {}
    impl<C: super::WorthComponents> Members for super::ComponentRef<C> {}
    // v2-guard: law-trait
    pub trait End<M> {}
    impl<M: crate::decl::WorthEntity> End<M> for crate::EntityRef<M> {}
    impl<M: crate::decl::WorthEntity> End<M> for Option<crate::EntityRef<M>> {}
}

/// A weak, owner-local partition over the mobile rows of one child table.
// v2-guard: law-trait
pub trait WorthComponents:
    Sized + WorthSubject<Ref = ComponentRef<Self>, Input = Self::Member>
{
    type Member: ClassChild<Owner = Self::Owner>;
    type Owner: WorthEntity;
    const NAME: &'static str;
}

/// The canonical address in a head. The least mobile member is the label.
/// A change of label retires the old address.
pub struct ComponentRef<C: WorthComponents> {
    owner: EntityRef<C::Owner>,
    label: EntityRef<C::Member>,
}

impl<C: WorthComponents> ComponentRef<C> {
    pub fn owner(&self) -> EntityRef<C::Owner> {
        self.owner
    }
    pub fn label(&self) -> EntityRef<C::Member> {
        self.label
    }

    #[doc(hidden)]
    pub fn bind(owner: EntityId, key: &[Value]) -> Result<Self, Error> {
        let [Value::Entity(label)] = key else {
            return Err(Error::invalid(C::NAME, "invalid component label"));
        };
        Ok(Self {
            owner: EntityRef::new(owner)?,
            label: EntityRef::new(*label)?,
        })
    }
}
impl<C: WorthComponents> Copy for ComponentRef<C> {}
impl<C: WorthComponents> Clone for ComponentRef<C> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<C: WorthComponents> std::fmt::Debug for ComponentRef<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple(C::NAME)
            .field(&self.owner.id())
            .field(&self.label.id())
            .finish()
    }
}
impl<C: WorthComponents> Ord for ComponentRef<C> {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.owner, self.label).cmp(&(other.owner, other.label))
    }
}
impl<C: WorthComponents> PartialOrd for ComponentRef<C> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl<C: WorthComponents> PartialEq for ComponentRef<C> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl<C: WorthComponents> Eq for ComponentRef<C> {}

/// A managed address accepted by a producer's membership read.
// v2-guard: law-trait
pub trait MemberAddress: sealed::Members {
    /// The declared subject this address names.
    type Subject: WorthSubject;
    type Row: ClassChild;
    #[doc(hidden)]
    fn address(&self) -> Result<(TypeId, EntityId, Vec<Value>), Error>;
}

impl<G: WorthGroup> MemberAddress for GroupRef<G>
where
    G::Row: ClassChild<Owner = G::Owner>,
{
    type Subject = G;
    type Row = G::Row;
    fn address(&self) -> Result<(TypeId, EntityId, Vec<Value>), Error> {
        Ok((TypeId::of::<G>(), self.owner.id(), self.key.values()?))
    }
}
impl<C: WorthComponents> MemberAddress for ComponentRef<C> {
    type Subject = C;
    type Row = C::Member;
    fn address(&self) -> Result<(TypeId, EntityId, Vec<Value>), Error> {
        Ok((
            TypeId::of::<C>(),
            self.owner.id(),
            vec![Value::Entity(self.label.id())],
        ))
    }
}

#[doc(hidden)]
// v2-guard: law-trait
pub trait ComponentEnd<M>: FieldType + sealed::End<M> {}
impl<M: WorthEntity> ComponentEnd<M> for EntityRef<M> {}
impl<M: WorthEntity> ComponentEnd<M> for Option<EntityRef<M>> {}

impl ComponentJoin {
    #[doc(hidden)]
    pub const fn relation<M: ClassChild, R: crate::decl::WorthRelation<From = M, To = M>>() -> Self
    {
        let relation = R::RELATION;
        assert!(
            !relation.is_identifiable(),
            "use a co-disclosed link row for identifiable incidence"
        );
        let mut laws = relation.graph_laws();
        let mut local = false;
        while let [law, rest @ ..] = laws {
            if matches!(law, worth_value::GraphLaw::SamePartition) {
                local = true;
            }
            laws = rest;
        }
        assert!(local, "component relations require same_partition");
        Self::Relation(relation)
    }

    #[doc(hidden)]
    pub const fn link<
        M: ClassChild,
        L: ClassChild<Owner = M::Owner>,
        A: ComponentEnd<M>,
        B: ComponentEnd<M>,
    >(
        from: crate::row::FieldRef<L, A>,
        to: crate::row::FieldRef<L, B>,
        participates: Option<u16>,
    ) -> Self {
        assert!(
            from.position() != to.position(),
            "a link requires two distinct fields"
        );
        Self::Link {
            row: L::ENTITY,
            from: from.position(),
            to: to.position(),
            participates,
        }
    }
}
