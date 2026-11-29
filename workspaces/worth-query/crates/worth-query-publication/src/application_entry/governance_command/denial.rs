pub(in crate::application_entry) use worth_query_declaration::facade::application_schema::ApplicationValueEncodeDenial;
pub(in crate::application_entry) use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementDenial,
    primary_graph::{
        WorthQueryApplicationAttemptDenial, WorthQueryApplicationCommitDenial,
        WorthQueryApplicationIdempotencyResolutionDenial, WorthQueryOperationAuthorizationDenial,
        WorthQueryOperationProjectionDenial, WorthQueryPrincipalResolutionDenial,
        WorthQueryProductBranchAdmissionDenial,
    },
};
pub(in crate::application_entry) use worth_query_installation::facade::{
    WorthQueryApplicationCapabilityInstallationDenial,
    WorthQueryApplicationOperationInstallationDenial, WorthQueryPrincipalBindingInstallationDenial,
};

pub(in crate::application_entry) enum GovernanceCommandDenial {
    Program(WorthQueryApplicationCommitDenial),
    ProgramMismatch,
    PrincipalBindingInstallation(WorthQueryPrincipalBindingInstallationDenial),
    IdentityEncoding(ApplicationValueEncodeDenial),
    CapabilityInstallation(WorthQueryApplicationCapabilityInstallationDenial),
    OperationInstallation(WorthQueryApplicationOperationInstallationDenial),
    ProductSelection(WorthQueryProductBranchAdmissionDenial),
    PrincipalResolution(WorthQueryPrincipalResolutionDenial),
    Authorization(WorthQueryOperationAuthorizationDenial),
}

pub(in crate::application_entry) enum GovernanceProjectionDenial<D> {
    Projection(WorthQueryOperationProjectionDenial),
    Decision(D),
    Attempt(WorthQueryApplicationAttemptDenial),
}

// The public command types retain distinct denial and lifecycle custody contracts.
macro_rules! governance_command_contract {
    (
        $(#[$denial_doc:meta])* $denial:ident,
        transition: $($transition:ident)?,
        replay: $($replay:ident)?
        $(; $(#[$failure_doc:meta])* $failure:ident($field:ident: $fact:ty))?
    ) => {
        $(#[$denial_doc])*
        #[derive(Debug)]
        pub enum $denial<DecisionDenial> {
            /// The host call refused execution custody before reading.
            ExecutionRequest(WorthQueryAdvancementDenial),
            Program(WorthQueryApplicationCommitDenial),
            ProgramMismatch,
            PrincipalBindingInstallation(WorthQueryPrincipalBindingInstallationDenial),
            /// The idempotency key, the input or the principal identity could not be
            /// canonically encoded; the payload names the binding whose value was rejected.
            IdentityEncoding(ApplicationValueEncodeDenial),
            CapabilityInstallation(WorthQueryApplicationCapabilityInstallationDenial),
            OperationInstallation(WorthQueryApplicationOperationInstallationDenial),
            ProductSelection(WorthQueryProductBranchAdmissionDenial),
            PrincipalResolution(WorthQueryPrincipalResolutionDenial),
            Authorization(WorthQueryOperationAuthorizationDenial),
            $($transition(WorthQueryOperationAuthorizationDenial),)?
            Projection(WorthQueryOperationProjectionDenial),
            Decision(DecisionDenial),
            Attempt(WorthQueryApplicationAttemptDenial),
            $($replay(WorthQueryApplicationIdempotencyResolutionDenial),)?
        }

        $(
            $(#[$failure_doc])*
            #[derive(Debug)]
            pub struct $failure<DecisionDenial> {
                denial: $denial<DecisionDenial>,
                $field: Option<$fact>,
            }

            impl<DecisionDenial> $failure<DecisionDenial> {
                fn retained(
                    denial: $denial<DecisionDenial>,
                    $field: $fact,
                ) -> Self {
                    Self {
                        denial,
                        $field: Some($field),
                    }
                }

                fn consumed(denial: $denial<DecisionDenial>) -> Self {
                    Self {
                        denial,
                        $field: None,
                    }
                }

                pub fn into_parts(
                    self,
                ) -> (
                    $denial<DecisionDenial>,
                    Option<$fact>,
                ) {
                    (self.denial, self.$field)
                }
            }
        )?

        impl<D> From<GovernanceCommandDenial> for $denial<D> {
            fn from(cause: GovernanceCommandDenial) -> Self {
                match cause {
                    GovernanceCommandDenial::Program(cause) => Self::Program(cause),
                    GovernanceCommandDenial::ProgramMismatch => Self::ProgramMismatch,
                    GovernanceCommandDenial::PrincipalBindingInstallation(cause) => {
                        Self::PrincipalBindingInstallation(cause)
                    }
                    GovernanceCommandDenial::IdentityEncoding(cause) => {
                        Self::IdentityEncoding(cause)
                    }
                    GovernanceCommandDenial::CapabilityInstallation(cause) => {
                        Self::CapabilityInstallation(cause)
                    }
                    GovernanceCommandDenial::OperationInstallation(cause) => {
                        Self::OperationInstallation(cause)
                    }
                    GovernanceCommandDenial::ProductSelection(cause) => {
                        Self::ProductSelection(cause)
                    }
                    GovernanceCommandDenial::PrincipalResolution(cause) => {
                        Self::PrincipalResolution(cause)
                    }
                    GovernanceCommandDenial::Authorization(cause) => Self::Authorization(cause),
                }
            }
        }

        impl<D> From<GovernanceProjectionDenial<D>> for $denial<D> {
            fn from(cause: GovernanceProjectionDenial<D>) -> Self {
                match cause {
                    GovernanceProjectionDenial::Projection(cause) => Self::Projection(cause),
                    GovernanceProjectionDenial::Decision(cause) => Self::Decision(cause),
                    GovernanceProjectionDenial::Attempt(cause) => Self::Attempt(cause),
                }
            }
        }
    };
}
pub(in crate::application_entry) use governance_command_contract;
