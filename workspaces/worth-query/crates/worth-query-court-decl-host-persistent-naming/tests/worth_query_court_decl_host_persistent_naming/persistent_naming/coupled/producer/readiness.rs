//! The ordinary readiness route each installed producer phase requires: the
//! output member's value field, read through a canonical detail query.
macro_rules! readiness {
    ($identity:literal) => {
        use worth_query_host::facade::domain;
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub struct ReadyDomain;
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub struct ReadyOperation;
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub struct ReadyFamily;
        worth_query_host::facade::worth_query_conditional_node!(pub ReadyNode in ReadyDomain, ReadyOperation, ReadyFamily => operation $identity);
        /// The readiness of producer `P`, the one installed for this phase.
        pub struct Readiness<P = Producer>(std::marker::PhantomData<P>);
        type Contract = WorthQueryOutputReadinessContract<ReadyDomain, ReadyOperation, ReadyFamily>;
        fn value() -> MemberValue {
            worth_query_decl::facade::application_schema::fragment::select_field(Storage, Member, MemberFacts, "MemberValue")
        }
        fn readiness_contract(
            declaration: &ErasedApplicationSchemaDeclaration,
        ) -> Result<Contract, WorthQueryOutputReadinessContractDenial> {
            WorthQueryOutputReadinessContractBuilder::for_field(
                declaration,
                value(),
                domain::WorthQueryDomainOperationIdentity::new($identity, 1),
                $identity,
                super::readiness::query(),
                domain::WorthQueryOperationProjectionRole::new("derived").unwrap(),
                domain::WorthQueryExecutionStrategyName::new($identity).unwrap(),
                $identity,
            )?
            .field_dependency(
                declaration,
                value(),
                WorthQueryReadinessFieldUse::DeliveryAndEligibility,
            )?
            .build_typed()
        }
        fn conditional_binding(
            contract: &Contract,
        ) -> domain::WorthQueryApplicationConditionalOperationBinding<
            Schema,
            Operation,
            Input,
            ReadyDomain,
            ReadyOperation,
            ReadyFamily,
        > {
            domain::WorthQueryApplicationConditionalOperationBinding::declare(
                Operation::reference(),
                contract.definition().reference(),
            )
        }
        impl<P> WorthQueryApplicationConditionalBinding<Schema> for Readiness<P>
        where
            P: WorthQueryApplicationProducerBinding<Schema>,
        {
            type Configuration = ();
            type Installed = ();
            type Operation = Operation;
            const IDENTITY: &'static str = $identity;
            const REQUIRED_PRODUCERS: &'static [&'static str] = &[$identity];
            fn package_contract(
                declaration: &ErasedApplicationSchemaDeclaration,
            ) -> Result<
                WorthQueryApplicationConditionalPackageContract,
                WorthQueryOutputReadinessContractDenial,
            > {
                let contract = readiness_contract(declaration)?;
                let binding = conditional_binding(&contract);
                Ok(contract.into_package_contract(binding.portable().clone()))
            }
            fn install(
                _: (),
                _: &WorthQueryApplicationConditionalProducerAccess<'_, Schema>,
                installation: &mut WorthQueryConditionalApplicationRuntimeInstallation<Schema>,
            ) -> Result<(), WorthQueryConditionalRuntimeInstallationDenial> {
                let contract = readiness_contract(Schema::declaration().unwrap().erased()).unwrap();
                let binding = conditional_binding(&contract);
                let operation = installation
                    .installed_schema()
                    .installed_operation(Operation::reference())
                    .unwrap();
                let node = installation
                    .installed_packages()
                    .bind_conditional_application_operation(operation, &binding)
                    .unwrap()
                    .bind_node(ReadyNode::reference())
                    .unwrap();
                let ordinal = contract
                    .delivery_ordinal(installation.installed_schema(), node.declaration(), value())
                    .unwrap();
                installation.bind_output_readiness::<P, _, _, _, _, _, _>(node, ordinal)
            }
        }
    };
}

/// The canonical readiness read of a member's value.
pub(super) fn query() -> worth_query_decl::facade::canonicalization::CanonicalQueryBundle {
    use worth_query_decl::facade::{
        authoring::*, binding::QueryBindingDescriptor, canonicalization::canonicalize_request,
    };
    let query = DetailQueryBuilder::new(RootEntityKey::new("Member").unwrap())
        .project(AspectFieldSelector::new("MemberFacts", "MemberValue").unwrap())
        .build()
        .unwrap()
        .into_raw();
    let shape = DetailResultShapeBuilder::new()
        .field(AuthoredResultShapeField::new("MemberFacts", "MemberValue", "value").unwrap())
        .build()
        .unwrap()
        .into_raw();
    canonicalize_request(
        AuthoredQueryBundleRequest::for_ordinary_read(query, shape, QueryBindingDescriptor::new())
            .unwrap(),
    )
    .unwrap()
}
