//! Which subject addresses a program admits.
use crate::{EntityId, EntityRef, Error, GroupKey, GroupRef, Value, WorthEntity, WorthGroup};

mod sealed {
    // v2-guard: law-trait
    pub trait Address {}
    impl<E: crate::WorthEntity> Address for crate::EntityRef<E> {}
    impl<G: crate::WorthGroup> Address for &crate::GroupRef<G> {}
}

/// An address admitted by this program's entity declarations.
// v2-guard: law-trait
pub trait SubjectRef<P>: sealed::Address {
    #[doc(hidden)]
    fn subject(&self) -> Result<(EntityId, Option<(&'static str, Vec<Value>)>), Error>;
}
impl<P, E: WorthEntity> SubjectRef<P> for EntityRef<E>
where
    P: crate::Declares<crate::Entity, E>,
{
    fn subject(&self) -> Result<(EntityId, Option<(&'static str, Vec<Value>)>), Error> {
        Ok((self.id(), None))
    }
}
impl<P, G: WorthGroup> SubjectRef<P> for &GroupRef<G>
where
    P: crate::Declares<crate::Entity, G::Row>,
{
    fn subject(&self) -> Result<(EntityId, Option<(&'static str, Vec<Value>)>), Error> {
        Ok((self.owner().id(), Some((G::NAME, self.key().values()?))))
    }
}
