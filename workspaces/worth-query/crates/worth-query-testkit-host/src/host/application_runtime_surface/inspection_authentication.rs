//! Actual admitted authentication for the Host identity fixture.
use std::time::Duration;
use worth_query_decl::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_host::facade::{
    admission::authenticated_principal::*, domain::WorthQueryInstalledApplicationSchema,
};

worth_query_decl::facade::worth_query_authentication_audience!(HostAudience);
worth_query_decl::facade::worth_query_principal_issuer!(IssuerExampleIssuer);
worth_query_decl::facade::worth_query_authentication_method!(TestMethod);

pub fn authenticate<Schema: worth_query_decl::facade::application_schema::ApplicationSchema>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    scope: &WorthQueryRequestScope,
) -> WorthQueryAuthenticatedExternalPrincipal<Schema> {
    authenticate_with_lifetime(schema, scope, Duration::from_secs(3600))
}

pub fn authenticate_with_lifetime<
    Schema: worth_query_decl::facade::application_schema::ApplicationSchema,
>(
    schema: &WorthQueryInstalledApplicationSchema<Schema>,
    scope: &WorthQueryRequestScope,
    lifetime: Duration,
) -> WorthQueryAuthenticatedExternalPrincipal<Schema> {
    let principal = WorthQueryLocalProcessPrincipal::new(
        WorthQueryExternalPrincipalIdentity::new(IssuerExampleIssuer, "subject").unwrap(),
        HostAudience,
        TestMethod,
        lifetime,
    )
    .unwrap();
    admit_authentication_adapter(
        schema,
        WorthQueryAuthenticationAdapterAdmission::new(
            WorthQueryAuthenticationAudience::of(HostAudience),
            WorthQueryAuthenticationMethod::of(TestMethod),
            scope.clock().clone(),
        ),
        principal,
    )
    .unwrap()
    .authenticate_local(scope)
    .unwrap()
}
