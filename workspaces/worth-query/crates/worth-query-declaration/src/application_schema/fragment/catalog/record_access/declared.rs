//! Access grants that name only a declared aspect or one-of group.
use super::{RecordAccess, RecordAccessKind};
use crate::application_schema::fragment::{
    declared_aspect, DeclaredAspect, DeclaredOneOf, Fragment, In, Record,
};
use crate::application_schema::{
    ApplicationOperationRef, ApplicationSchemaDeclarationBuilder as Builder,
    OperationRemovesAspects,
};

impl<S> Builder<S> {
    /// Reads one declared record, including the case-presence guard of a case.
    pub fn operation_read_declared_record<O, I, A, EP, AP>(
        self,
        operation: ApplicationOperationRef<S, O, I>,
    ) -> Self
    where
        A: DeclaredAspect
            + In<<A::Fragment as Fragment>::Members, (EP, AP), (A::Fragment, A::Entity)>,
    {
        self.record_access(RecordAccess::of::<A::Fragment, A::Entity, A>(
            operation.name(),
            false,
        ))
    }

    /// Writes one declared record. A case write includes clearing its siblings.
    pub fn operation_write_declared_record<O, I, A, EP, AP>(
        self,
        operation: ApplicationOperationRef<S, O, I>,
    ) -> Self
    where
        A: DeclaredAspect
            + In<<A::Fragment as Fragment>::Members, (EP, AP), (A::Fragment, A::Entity)>,
        <A::Fragment as Fragment>::Bindings: Record<A::Row>,
    {
        self.record_access(RecordAccess::of::<A::Fragment, A::Entity, A>(
            operation.name(),
            true,
        ))
    }

    /// Removes one declared aspect as a unit.
    pub fn operation_remove_declared_aspect<O, I, A, EP, AP>(
        self,
        operation: ApplicationOperationRef<S, O, I>,
    ) -> Self
    where
        A: DeclaredAspect
            + OperationRemovesAspects<O>
            + In<<A::Fragment as Fragment>::Members, (EP, AP), (A::Fragment, A::Entity)>,
    {
        self.operation_remove_aspect(operation, declared_aspect::<A, EP, AP>())
    }

    /// Reads every case of a declared one-of, including each presence guard.
    pub fn operation_read_one_of<O, I, G, EP, GP>(
        self,
        operation: ApplicationOperationRef<S, O, I>,
    ) -> Self
    where
        G: DeclaredOneOf
            + In<<G::Fragment as Fragment>::Members, (EP, GP), (G::Fragment, G::Entity)>,
    {
        self.record_access(RecordAccess::of::<G::Fragment, G::Entity, G>(
            operation.name(),
            false,
        ))
    }

    /// Writes any case of a declared one-of and clears every other case.
    pub fn operation_write_one_of<O, I, G, EP, GP>(
        self,
        operation: ApplicationOperationRef<S, O, I>,
    ) -> Self
    where
        G: DeclaredOneOf
            + In<<G::Fragment as Fragment>::Members, (EP, GP), (G::Fragment, G::Entity)>,
    {
        self.record_access(RecordAccess::of::<G::Fragment, G::Entity, G>(
            operation.name(),
            true,
        ))
    }

    /// Grants removal of every case in a declared one-of group.
    pub fn operation_remove_one_of<O, I, G, EP, GP>(
        self,
        operation: ApplicationOperationRef<S, O, I>,
    ) -> Self
    where
        G: DeclaredOneOf
            + In<<G::Fragment as Fragment>::Members, (EP, GP), (G::Fragment, G::Entity)>,
    {
        let mut access = RecordAccess::of::<G::Fragment, G::Entity, G>(operation.name(), false);
        access.kind = RecordAccessKind::RemoveGroup;
        self.record_access(access)
    }

    fn record_access(mut self, access: RecordAccess) -> Self {
        self.member_provenance.fragments.access.push(access);
        self
    }
}
