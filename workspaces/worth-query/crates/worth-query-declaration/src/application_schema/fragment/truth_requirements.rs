//! Check truth after resolving declaration witnesses so errors report the conflicting class.
use super::truth::{MemberIn, NativeRelationTarget};
use super::{Branched, Entity, Fragment, TruthClass};
use std::marker::PhantomData;

pub trait ValidInTruth<T: TruthClass> {}

impl<T: TruthClass> ValidInTruth<T> for () {}
impl ValidInTruth<Branched> for Branched {}

pub struct NestedFragment<F>(PhantomData<fn() -> F>);
impl<T: TruthClass, F: Fragment<Truth = T>> ValidInTruth<T> for NestedFragment<F> {}

pub struct EntityMember<E>(PhantomData<fn() -> E>);
impl<T: TruthClass, E: Entity> ValidInTruth<T> for EntityMember<E> where E::Placement: MemberIn<T> {}

pub struct RelationTarget<E>(PhantomData<fn() -> E>);
impl<T: TruthClass, E: Entity> ValidInTruth<T> for RelationTarget<E> where
    E::Placement: NativeRelationTarget<T>
{
}
