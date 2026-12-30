use crate::{EntityId, EntityRef, Error, MemberAddress, Value, WorthEntity, WorthSubject};
use std::any::TypeId;
mod sealed {
    // v2-guard: law-trait
    pub trait Address {}
    impl<E: crate::WorthEntity> Address for crate::EntityRef<E> {}
    impl<A: super::MemberAddress> Address for &A {}
}

/// An address admitted by this program's entity declarations.
// v2-guard: law-trait
pub trait SubjectRef<P>: sealed::Address {
    /// The declared subject this address names.
    type Subject: WorthSubject;
    #[doc(hidden)]
    fn subject(&self) -> Result<(EntityId, Option<(TypeId, Vec<Value>)>), Error>;
}
impl<P, E: WorthEntity> SubjectRef<P> for EntityRef<E>
where
    P: crate::Declares<crate::Entity, E>,
{
    type Subject = E;
    fn subject(&self) -> Result<(EntityId, Option<(TypeId, Vec<Value>)>), Error> {
        Ok((self.id(), None))
    }
}
impl<P, A: MemberAddress> SubjectRef<P> for &A
where
    P: crate::Declares<crate::Entity, A::Row>,
{
    type Subject = A::Subject;
    fn subject(&self) -> Result<(EntityId, Option<(TypeId, Vec<Value>)>), Error> {
        let (subject, owner, key) = self.address()?;
        Ok((owner, Some((subject, key))))
    }
}
