//! Global onboarding and status commands lowered by the registry declaration.

#[doc(hidden)]
#[macro_export]
macro_rules! __worth_query_principal_registry_actions {
    ($Schema:ident, $Context:ident,
     $Principal:ident, [$($PrincipalKey:tt)+], [$($principal_id:tt)+],
     $Directory:ident, [$($DirectoryKey:tt)+], [$($directory_id:tt)+],
     [$($directory_scope:tt)+], $Onboarding:ident) => {
        const ONBOARD_NAMESPACE: $crate::facade::declaration::application_identity::ApplicationIdentityNamespace =
            $crate::facade::worth_query_identity_namespace!("worth.principal_registry.onboard.v1");
        const STATUS_NAMESPACE: $crate::facade::declaration::application_identity::ApplicationIdentityNamespace =
            $crate::facade::worth_query_identity_namespace!("worth.principal_registry.status.v1");

        /// Onboards an identity as a new principal in this directory.
        #[derive(Clone, Debug, ::serde::Serialize, ::serde::Deserialize, $crate::facade::WorthQueryAction)]
        #[worth_query(
            schema = $Schema, context = $Context, namespace = ONBOARD_NAMESPACE,
            input = OnboardPrincipalInput, operation = OnboardPrincipalOperation,
            binding = OnboardPrincipalBinding, delivery = PrincipalOnboarded,
            result = UnitApplicationValueBinding, decision = (),
            authorize($Onboarding),
            access(
                read_entities: [$Directory, PrincipalAccount, $Principal];
                read_fields: [$($directory_id)+,
                    PrincipalAccountRow::COL.external_identity, $($principal_id)+];
                writes: [PrincipalAccountRow::COL.external_identity, PrincipalAccountRow::COL.status,
                    $($principal_id)+];
                creates: [PrincipalAccount, $Principal];
                links: [PrincipalAccountTarget, PrincipalDirectory];
            )
        )]
        pub struct OnboardPrincipal {
            #[worth_query(scope = $($directory_scope)+)]
            pub directory: <$($DirectoryKey)+ as RecordSelection>::Value,
            pub identity: WorthQueryExternalPrincipalIdentity,
            pub principal: <$($PrincipalKey)+ as RecordSelection>::Value,
        }

        impl OnboardPrincipal {
            /// Build the command for submission to this Home's global session.
            pub fn action<P>(
                self,
                global: &$crate::SessionGlobal<'_, '_, $Schema, P>,
            ) -> Result<$crate::GlobalAction<$Schema, OnboardPrincipalBinding>, $crate::SessionGlobalDenial> {
                use $crate::facade::declaration::application_operation::ApplicationMutationFieldScope;
                let scope = ApplicationMutationFieldScope::new(
                    $($directory_scope)+,
                    Self::worth_query_scope(&self),
                );
                let identity = self.identity.clone();
                let principal = ::core::clone::Clone::clone(&self.principal);
                global.onboard_principal::<OnboardPrincipalBinding, _>(
                    self, scope, PrincipalDirectory::reference(), identity, principal,
                )
            }
        }

        /// Enables or disables the account of this identity in this directory.
        #[derive(Clone, Debug, ::serde::Serialize, ::serde::Deserialize, $crate::facade::WorthQueryAction)]
        #[worth_query(
            schema = $Schema, context = $Context, namespace = STATUS_NAMESPACE,
            input = SetPrincipalStatusInput, operation = SetPrincipalStatusOperation,
            binding = SetPrincipalStatusBinding, delivery = PrincipalStatusSet,
            result = UnitApplicationValueBinding, decision = (),
            authorize($Onboarding),
            access(
                read_entities: [$Directory, PrincipalAccount, $Principal];
                read_fields: [$($directory_id)+,
                    PrincipalAccountRow::COL.external_identity, PrincipalAccountRow::COL.status];
                read_relations: [PrincipalAccountTarget, PrincipalDirectory];
                writes: [PrincipalAccountRow::COL.status];
            )
        )]
        pub struct SetPrincipalStatus {
            #[worth_query(scope = $($directory_scope)+)]
            pub directory: <$($DirectoryKey)+ as RecordSelection>::Value,
            pub identity: WorthQueryExternalPrincipalIdentity,
            pub enabled: bool,
        }

        impl SetPrincipalStatus {
            /// Build the command for submission to this Home's global session.
            pub fn action<P>(
                self,
                global: &$crate::SessionGlobal<'_, '_, $Schema, P>,
            ) -> Result<$crate::GlobalAction<$Schema, SetPrincipalStatusBinding>, $crate::SessionGlobalDenial> {
                use $crate::facade::declaration::application_operation::ApplicationMutationFieldScope;
                let scope = ApplicationMutationFieldScope::new(
                    $($directory_scope)+,
                    Self::worth_query_scope(&self),
                );
                let identity = self.identity.clone();
                let enabled = self.enabled;
                global.set_principal_status::<SetPrincipalStatusBinding, _>(
                    self, scope, PrincipalDirectory::reference(), identity, enabled,
                )
            }
        }
    };
}
