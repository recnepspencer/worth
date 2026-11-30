//! Conflicts a merge session hands out, and the resolutions each admits.

use crate::{CorrectiveEdit, MergeDenial};
use std::convert::Infallible;
use std::marker::PhantomData;

/// One owned conflict, and the resolutions its kind allows.
pub enum UnresolvedConflict<Schema> {
    Field(FieldConflict<Schema>),
    Set(SetConflict<Schema>),
    Naming(NamingConflict<Schema>),
    EndpointRetired(EndpointConflict<Schema>),
    Invariant(InvariantConflict<Schema>),
    Lifecycle(LifecycleConflict<Schema>),
    Capability(CapabilityConflict<Schema>),
}

macro_rules! issued_for_schema {
    ($($(#[$meta:meta])* $name:ident)*) => {
        $(
            $(#[$meta])*
            pub struct $name<Schema> {
                issued: Infallible,
                schema: PhantomData<Schema>,
            }
        )*
    };
}

issued_for_schema! {
    /// Both sides set one field differently.
    FieldConflict
    /// One side added a member the other removed.
    SetConflict
    /// Both sides decided one persistent name's lineage.
    NamingConflict
    /// A surviving reference points at a retired endpoint.
    EndpointConflict
    /// The merged state violates an invariant.
    InvariantConflict
    /// One side modified what the other retired.
    LifecycleConflict
    /// The resolver lacks a required ability.
    CapabilityConflict
}

macro_rules! resolution_for_schema {
    ($($name:ident)*) => {
        $(
            /// A resolution issued by the conflict it answers.
            pub struct $name<Schema> {
                _issued: Infallible,
                schema: PhantomData<Schema>,
            }
        )*
    };
}

resolution_for_schema! {
    FieldResolution
    SetResolution
    NamingResolution
    EndpointResolution
    InvariantResolution
    LifecycleResolution
}

/// Which lineage a naming conflict keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamingResolutionPosture {
    KeepMainlineLineage,
    KeepSourceLineage,
}

impl<Schema> FieldConflict<Schema> {
    pub fn take_mainline(self) -> FieldResolution<Schema> {
        match self.issued {}
    }

    pub fn take_source(self) -> FieldResolution<Schema> {
        match self.issued {}
    }
}

impl<Schema> SetConflict<Schema> {
    pub fn keep_member(self) -> SetResolution<Schema> {
        match self.issued {}
    }

    pub fn drop_member(self) -> SetResolution<Schema> {
        match self.issued {}
    }
}

impl<Schema> NamingConflict<Schema> {
    pub fn adopt_posture(self, _posture: NamingResolutionPosture) -> NamingResolution<Schema> {
        match self.issued {}
    }
}

impl<Schema> EndpointConflict<Schema> {
    pub fn drop_dangling_reference(self) -> EndpointResolution<Schema> {
        match self.issued {}
    }
}

impl<Schema> InvariantConflict<Schema> {
    pub fn apply_corrective_edit<E: CorrectiveEdit<Schema>>(
        self,
        _edit: E,
    ) -> InvariantResolution<Schema> {
        match self.issued {}
    }
}

impl<Schema> LifecycleConflict<Schema> {
    pub fn keep_modified(self) -> LifecycleResolution<Schema> {
        match self.issued {}
    }

    pub fn keep_retired(self) -> LifecycleResolution<Schema> {
        match self.issued {}
    }
}

impl<Schema> CapabilityConflict<Schema> {
    /// A missing ability is refused, never resolved.
    pub fn into_denial(self) -> MergeDenial {
        match self.issued {}
    }
}
