use crate::{group::MemberAddress, EntityId, EntityRef, Error, WorthEntity, WorthSubject};
use std::any::TypeId;
use worth_value::Value;
mod sealed {
    // v2-guard: law-trait
    pub trait Address {}
    // v2-guard: law-trait
    pub trait Declared<P> {}
    impl<P, A: super::SubjectAddress> Declared<P> for A where
        P: crate::Declares<crate::Entity, <A::Subject as crate::WorthSubject>::Input>
    {
    }
    impl<E: crate::WorthEntity> Address for crate::EntityRef<E> {}
    impl<A: super::MemberAddress> Address for &A {}
}

/// A typed address for a producer input, independent of the calling program.
// v2-guard: law-trait
pub trait SubjectAddress: sealed::Address {
    /// The declared subject this address names.
    type Subject: WorthSubject;
    #[doc(hidden)]
    fn subject(&self) -> Result<(EntityId, Option<(TypeId, Vec<Value>)>), Error>;
}
impl<E: WorthEntity> SubjectAddress for EntityRef<E> {
    type Subject = E;
    fn subject(&self) -> Result<(EntityId, Option<(TypeId, Vec<Value>)>), Error> {
        Ok((self.id(), None))
    }
}
impl<A: MemberAddress> SubjectAddress for &A {
    type Subject = A::Subject;
    fn subject(&self) -> Result<(EntityId, Option<(TypeId, Vec<Value>)>), Error> {
        let (subject, owner, key) = self.address()?;
        Ok((owner, Some((subject, key))))
    }
}

/// An address admitted by this program's entity declarations.
// v2-guard: law-trait
pub trait SubjectRef<P>: SubjectAddress + sealed::Declared<P> {}
impl<P, A: SubjectAddress + sealed::Declared<P>> SubjectRef<P> for A {}
