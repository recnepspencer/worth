//! Account record, principal binding and onboarding requirements lowered by
//! `worth_query_principal_registry!`.

#[doc(hidden)]
#[macro_export]
macro_rules! __worth_query_principal_registry_records {
    ($Schema:ident, $Context:ident, $Key:ty, $key_identity:expr, $Denial:ty,
     $Principal:ident, [$($PrincipalKey:tt)+], [$($principal_id:tt)+],
     $Directory:ident) => {
        /// Scalar bindings of the account record. The external identity is
        /// never rewritten; only the status changes.
        pub struct RegistryBindings;
        impl BindingSet for RegistryBindings {
            type Work<'a> = ValueDecodeAdmission<'a>;
            fn with_admission<T>(
                work: &mut Self::Work<'_>,
                run: impl FnOnce(&mut ValueDecodeAdmission<'_>) -> T,
            ) -> T {
                run(work)
            }
        }
        impl Scalar<WorthQueryExternalPrincipalIdentity> for RegistryBindings {
            type Binding = WorthQueryExternalPrincipalIdentityBinding;
            const WRITABLE: bool = false;
        }
        impl Scalar<WorthQueryPrincipalMappingStatus> for RegistryBindings {
            type Binding = WorthQueryPrincipalMappingStatusBinding;
            const WRITABLE: bool = true;
        }

        /// The account entity and its relation to the principal.
        #[derive(Clone, Copy)]
        pub struct RegistryRecords;
        impl Fragment for RegistryRecords {
            type Truth = worth_query_decl::facade::application_schema::fragment::Global;
            const NAME: &'static str = "worth_principal_registry_records";
            type Bindings = RegistryBindings;
            type Members = (PrincipalAccount, Extend<$Principal, (), (PrincipalDirectory,)>);
        }

        /// One external identity's account: maps it to exactly one principal.
        #[derive(Clone, Copy, $crate::facade::WorthQuerySchema)]
        #[worth_query(
            entity,
            aspects(PrincipalAccountFacts),
            relations(PrincipalAccountTarget),
            reference($Schema, RegistryRecords)
        )]
        pub struct PrincipalAccount;

        /// The principal an account maps to.
        #[derive($crate::facade::WorthQueryRelation)]
        #[worth_query(
            to = $Principal, from = PrincipalAccount, reference($Schema, RegistryRecords),
            cardinality = ApplicationRelationCardinality::exactly_one_target(),
        )]
        pub struct PrincipalAccountTarget;

        /// The one directory a registered principal belongs to: its account's
        /// status changes name that directory and are confined to it.
        #[derive($crate::facade::WorthQueryRelation)]
        #[worth_query(
            to = $Directory, from = $Principal, reference($Schema, RegistryRecords),
            cardinality = ApplicationRelationCardinality::new(None, Some(1), None, None, None, None),
            cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
        )]
        pub struct PrincipalDirectory;

        /// The account's identity is `unique`: the platform refuses a second
        /// account for one identity at commit, however the write arrives.
        #[derive($crate::facade::WorthQueryRecord)]
        #[worth_query(
            bindings = RegistryBindings,
            aspect = PrincipalAccountFacts,
            fragment = RegistryRecords,
            entity = PrincipalAccount,
        )]
        pub struct PrincipalAccountRow {
            #[worth_query(equality, unique, read_only)]
            pub external_identity: WorthQueryExternalPrincipalIdentity,
            #[worth_query(equality)]
            pub status: WorthQueryPrincipalMappingStatus,
        }

        $crate::facade::worth_query_principal_binding! {
            pub Registry in $Schema, mapping PrincipalAccount => $Principal {
                identity: PrincipalAccountRow::COL.external_identity,
                status: PrincipalAccountRow::COL.status,
                target: PrincipalAccountTarget,
                principal: $($PrincipalKey)+ = $($principal_id)+,
            }
            context pub $Context {
                idempotency: $Key = $key_identity,
                denial: $Denial,
            }
        }

        impl $crate::PrincipalModel<$Schema> for Registry {
            type Context = $Context;
        }

        /// Seeds a global account and enrolls its principal in the directory.
        pub fn seed_principal(
            state: &mut $crate::GlobalInitialState<'_, $Schema>,
            directory: &str,
            principal_key: &str,
            principal: <$($PrincipalKey)+ as RecordSelection>::Value,
            identity: WorthQueryExternalPrincipalIdentity,
            status: WorthQueryPrincipalMappingStatus,
        ) -> ::core::result::Result<(), $crate::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial> {
            use $crate::facade::primary_graph::{
                WorthQueryApplicationEntityKey as Key, WorthQueryApplicationEntitySeed as EntitySeed,
                WorthQueryApplicationRelationSeed as RelationSeed,
                WorthQueryPrimaryGraphInstallationDenial as Denial,
                WorthQueryPrimaryGraphInstallationDenialKind as DenialKind,
            };
            let invalid = |value: &str| Denial::new(DenialKind::InvalidSchemaMember, value);
            state.bind_entity(
                EntitySeed::new(PrincipalAccount::reference(), Key::new(principal_key).map_err(|_| invalid(principal_key))?)
                    .field(PrincipalAccountRow::COL.external_identity, identity)
                    .field(PrincipalAccountRow::COL.status, status),
            )?;
            state.bind_entity(
                EntitySeed::new($Principal::reference(), Key::new(principal_key).map_err(|_| invalid(principal_key))?)
                    .field($($principal_id)+, principal),
            )?;
            state.bind_relation(RelationSeed::new(
                PrincipalAccountTarget::reference(),
                ::std::format!("principal-account-{principal_key}"),
                Key::new(principal_key).map_err(|_| invalid(principal_key))?,
                Key::new(principal_key).map_err(|_| invalid(principal_key))?,
            ))?;
            state.bind_relation(RelationSeed::new(
                PrincipalDirectory::reference(),
                ::std::format!("principal-directory-{principal_key}"),
                Key::new(principal_key).map_err(|_| invalid(principal_key))?,
                Key::new(directory).map_err(|_| invalid(directory))?,
            ))
        }

        /// Onboarding and status changes require the `onboarding` ability on
        /// the directory they name.
        pub struct RegistryOnboarding;
        impl Registration<$Schema> for RegistryOnboarding {
            fn register(
                builder: ApplicationSchemaDeclarationBuilder<$Schema>,
            ) -> ::core::result::Result<
                ApplicationSchemaDeclarationBuilder<$Schema>,
                ApplicationSchemaDeclarationDenial,
            > {
                ::core::result::Result::Ok(
                    builder
                        .declared_operation(
                            OnboardPrincipalOperation::reference().definition()
                                .no_external_effect().no_aftermath().finish()
                        )
                        .declared_operation(
                            SetPrincipalStatusOperation::reference().definition()
                                .no_external_effect().no_aftermath().finish()
                        )
                        .application_mutation_binding::<OnboardPrincipalBinding>()
                        .application_mutation_binding::<SetPrincipalStatusBinding>(),
                )
            }
        }

        /// The account records, principal binding and onboarding
        /// requirements. Include this fragment in the schema's global fragments.
        #[derive(Clone, Copy)]
        pub struct RegistryMembers;
        impl Fragment for RegistryMembers {
            type Truth = worth_query_decl::facade::application_schema::fragment::Global;
            const NAME: &'static str = "worth_principal_registry_members";
            type Bindings = NoBindings;
            type Members = (RegistryRecords, Registry, RegistryOnboarding);
        }
    };
}
