//! Principal-local authorization for the fixture operations listed at registration.
macro_rules! fixture_owner_authorization {
    ($registration:ident for $schema:ident in $fragment:ident, $principal:ident
        $(where $field:path => $id:expr)?; $($operation:path),+ $(,)?) => {
        pub struct $registration;
        $(
            impl worth_query_decl::facade::application_schema::OperationRequiresAbility<$operation>
                for $registration {}
        )+
        impl worth_query_decl::facade::application_schema::fragment::Registration<$schema>
            for $registration
        {
            fn register(
                builder: worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder<$schema>,
            ) -> Result<
                worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder<$schema>,
                worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationDenial,
            > {
                use worth_query_decl::facade::application_schema::*;
                let principal: ApplicationEntityRef<$schema, $principal> =
                    fragment::entity($fragment, $principal);
                let path = ApplicationAuthorizationPathBuilder::from_principal(principal);
                $(
                    let path = path.where_equal(
                        $field(),
                        ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new($id)
                            .expect("fixture owner identity encodes"),
                    ).expect("fixture owner identity is an equality field");
                )?
                let ability = ApplicationAbilityRef::<$schema, Self, $principal>::from_schema_identifiers(
                    "RunFixtureOperations", principal.name(),
                );
                let policy = ApplicationPolicyRef::<$schema, Self>::from_schema_identifier(
                    "FixtureOwnerPolicy",
                );
                Ok(builder.policy(policy).ability(ability)
                    .ability_policy(ability, policy, [path.allow(principal)])
                    $(.operation_requires_ability(<$operation>::reference(), ability))+)
            }
        }
    };
}
