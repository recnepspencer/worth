//! Move-only authorization for one exact product-branch commit transition.

use std::marker::PhantomData;

use crate::domain_computation::primary_graph::{
    WorthQueryAdmittedApplicationOperation, WorthQueryApplicationBranchCommitCoordination,
};

pub struct WorthQueryApplicationCommitAuthorization<
    'serialization,
    'admission,
    Schema,
    Operation,
    Input,
    Scope,
> {
    admission: &'admission WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
    _coordination: PhantomData<&'serialization ()>,
}

impl<'serialization, 'admission, Schema, Operation, Input, Scope>
    WorthQueryApplicationCommitAuthorization<
        'serialization,
        'admission,
        Schema,
        Operation,
        Input,
        Scope,
    >
{
    pub fn mint(
        _coordination: &'serialization WorthQueryApplicationBranchCommitCoordination<'_>,
        admission: &'admission WorthQueryAdmittedApplicationOperation<
            Schema,
            Operation,
            Input,
            Scope,
        >,
    ) -> Self {
        Self {
            admission,
            _coordination: PhantomData,
        }
    }

    pub fn govern<Subject, Outcome>(
        self,
        subject: Subject,
        transition: impl FnOnce(Subject) -> Outcome,
    ) -> Result<
        Outcome,
        (
            Subject,
            crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial,
        ),
    > {
        if let Err(denial) = self.admission.validate_current_authority() {
            return Err((subject, denial));
        }
        Ok(transition(subject))
    }

    /// Runs a read-only inspection under this authorization without spending
    /// it, behind the same current-authority check as [`Self::govern`]. A
    /// recorded idempotency outcome is inspected this way before the one
    /// governed commit transition of the same held coordination.
    pub fn inspect<Outcome>(
        &self,
        inspection: impl FnOnce() -> Outcome,
    ) -> Result<
        Outcome,
        crate::domain_computation::authorization::WorthQueryOperationAuthorizationDenial,
    > {
        self.admission.validate_current_authority()?;
        Ok(inspection())
    }
}

pub mod court_doors_for_test;
