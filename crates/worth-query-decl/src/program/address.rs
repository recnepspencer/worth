use crate::decl::WorthEntity;
use crate::decl::WorthSubject;
use crate::{group::MemberAddress, EntityId, EntityRef, Error};
use std::any::TypeId;
use worth_value::Value;
mod sealed {
    // v2-guard: law-trait
    pub trait Address {}
    // v2-guard: law-trait
    pub trait Declared<P, K> {}
    impl<P, A: super::SubjectAddress> Declared<P, crate::program::Entity> for A where
        P: crate::program::Declares<
            crate::program::Entity,
            <A::Subject as crate::decl::WorthSubject>::Input,
        >
    {
    }
    // Producer callbacks are scoped by Uses/UsesEarlier, independent of the
    // installing program. The output's associated subject fixes the address.
    impl<A: super::SubjectAddress, W: crate::program::SettledProducer<Subject = A::Subject>>
        Declared<W, crate::program::Producer> for A
    {
    }
    impl<E: crate::decl::WorthEntity> Address for crate::EntityRef<E> {}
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

/// An address admitted by a program's entity list or a settled producer's subject.
// v2-guard: law-trait
pub trait SubjectRef<P, K = crate::program::Entity>:
    SubjectAddress + sealed::Declared<P, K>
{
}
impl<P, K, A: SubjectAddress + sealed::Declared<P, K>> SubjectRef<P, K> for A {}
