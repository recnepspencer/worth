//! The truth selected by a fragment's placement in an application.

mod private {
    pub trait Sealed {}
    pub trait Placement {}
}

/// The storage and visibility class of application records.
pub trait TruthClass: private::Sealed + 'static {}

/// Data whose state is local to one branch.
pub struct Branched;

/// Live data shared by every branch in a Home.
pub struct Global;

impl private::Sealed for Branched {}
impl private::Sealed for Global {}
impl TruthClass for Branched {}
impl TruthClass for Global {}

/// The truth class an action can write through its scope.
#[diagnostic::on_unimplemented(message = "the column and action have different truth classes")]
pub trait WriteInTruth<Scope: TruthClass>: TruthClass {}
impl<T: TruthClass> WriteInTruth<T> for T {}

/// A branched entity whose owning fragment is supplied by its membership.
pub struct Inherited;

/// An entity with a named fragment reference.
pub struct DeclaredIn<F>(std::marker::PhantomData<fn() -> F>);

impl private::Placement for Inherited {}
impl<F> private::Placement for DeclaredIn<F> {}

#[doc(hidden)]
pub trait EntityPlacement: private::Placement + 'static {}
impl EntityPlacement for Inherited {}
impl<F: super::Fragment> EntityPlacement for DeclaredIn<F> {}

#[doc(hidden)]
pub trait MemberIn<Truth: TruthClass>: EntityPlacement {}
impl MemberIn<Branched> for Inherited {}
impl<F, T> MemberIn<T> for DeclaredIn<F>
where
    F: super::Fragment<Truth = T>,
    T: TruthClass,
{
}

/// A native edge's endpoints live in the same relational world. A global
/// target carries its placement so that a branched declaration cannot satisfy it.
#[doc(hidden)]
pub trait NativeRelationTarget<Truth: TruthClass>: EntityPlacement {}
impl NativeRelationTarget<Branched> for Inherited {}
impl<F, T> NativeRelationTarget<T> for DeclaredIn<F>
where
    F: super::Fragment<Truth = T>,
    T: TruthClass,
{
}
