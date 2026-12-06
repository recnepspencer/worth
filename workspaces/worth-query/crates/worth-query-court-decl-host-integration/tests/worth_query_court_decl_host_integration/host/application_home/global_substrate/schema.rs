use worth_query_decl::facade::{
    application_schema::{fragment::Scalar, *},
    authentication::*,
    worth_query_native_scalar_bindings, WorthQuerySchema,
};

// Matching Native resource and grant names make a branch lookup a credible
// competing authority for the same subject and key.
pub(super) mod branched;
pub(super) mod global;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.query.global.settings",
    name = "global_settings",
    members(super::world::SettingsContribution),
    global_fragments(global::GlobalRecords)
)]
pub struct SettingsSchema;

worth_query_native_scalar_bindings!(pub Codecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}
