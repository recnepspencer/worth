//! Projected naming dependencies and the derived Session naming contract.

/// Naming evidence required by a projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectionNameRequirement {
    None,
    Entity,
    Group,
}

impl ProjectionNameRequirement {
    pub const fn reads_names(self) -> bool {
        !matches!(self, Self::None)
    }

    pub const fn reads_groups(self) -> bool {
        matches!(self, Self::Group)
    }
}

/// A row whose derived projection reads persistent names.
pub trait ProjectsPersistentNames: sealed::Named {}
impl<Row: sealed::Named> ProjectsPersistentNames for Row {}

mod sealed {
    pub trait Named {}
    impl<Row: super::DerivedProjectionNames> Named for Row where Row::Names: super::NamedProjection {}
}

trait NamedProjection {}
impl NamedProjection for DerivedEntityNames {}
impl NamedProjection for DerivedGroupNames {}

/// Type-level naming evidence emitted by `WorthQueryProjection`.
#[doc(hidden)]
pub trait DerivedProjectionNames {
    type Names: ProjectionNames;
}

/// Type-level union of naming dependencies across projected relations.
#[doc(hidden)]
pub trait ProjectionNames {
    const REQUIREMENT: ProjectionNameRequirement;
    type Including<Child: ProjectionNames>: ProjectionNames;
    type WithEntity: ProjectionNames;
}

#[doc(hidden)]
pub struct DerivedNoNames;

#[doc(hidden)]
pub struct DerivedEntityNames;

#[doc(hidden)]
pub struct DerivedGroupNames;

impl ProjectionNames for DerivedNoNames {
    const REQUIREMENT: ProjectionNameRequirement = ProjectionNameRequirement::None;
    type Including<Child: ProjectionNames> = Child;
    type WithEntity = DerivedEntityNames;
}

impl ProjectionNames for DerivedEntityNames {
    const REQUIREMENT: ProjectionNameRequirement = ProjectionNameRequirement::Entity;
    type Including<Child: ProjectionNames> = Child::WithEntity;
    type WithEntity = Self;
}

impl ProjectionNames for DerivedGroupNames {
    const REQUIREMENT: ProjectionNameRequirement = ProjectionNameRequirement::Group;
    type Including<Child: ProjectionNames> = Self;
    type WithEntity = Self;
}
