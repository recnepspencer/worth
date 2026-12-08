//! A secret column supports ordinary summary projection.
//!
//! ```
//! use worth_query_decl::facade::*;
//! use worth_query_decl::facade::application_schema::fragment::SecretField;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(schema, members(Records))]
//! pub struct Vault;
//! worth_query_native_scalar_bindings!(pub Codecs);
//! #[derive(WorthQuerySchema)]
//! #[worth_query(fragment, bindings = Codecs, members(Credential))]
//! pub struct Records;
//! #[derive(WorthQuerySchema)]
//! #[worth_query(entity, aspects(CredentialFacts), reference(Vault, Records))]
//! pub struct Credential;
//! worth_query_ability!(pub ReadSecret scoped_to Credential, in Vault);
//! #[derive(WorthQueryRecord)]
//! #[worth_query(bindings = Codecs, aspect = CredentialFacts, fragment = Records, entity = Credential)]
//! pub struct CredentialRow {
//!     #[worth_query(secret, kms_scope = "vault.credentials", read_secret_ability = ReadSecret)]
//!     pub token: SecretField<String>,
//! }
//! let _ = CredentialRow::COL.token;
//! ```
//!
//! A secret column cannot have an equality index.
//!
//! ```compile_fail
//! # use worth_query_decl::facade::*;
//! # use worth_query_decl::facade::application_schema::fragment::SecretField;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(schema, members(Records))]
//! # pub struct Vault;
//! # worth_query_native_scalar_bindings!(pub Codecs);
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(fragment, bindings = Codecs, members(Credential))]
//! # pub struct Records;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(CredentialFacts), reference(Vault, Records))]
//! # pub struct Credential;
//! # worth_query_ability!(pub ReadSecret scoped_to Credential, in Vault);
//! #[derive(WorthQueryRecord)]
//! #[worth_query(bindings = Codecs, aspect = CredentialFacts, fragment = Records, entity = Credential)]
//! pub struct CredentialRow {
//!     #[worth_query(secret, kms_scope = "vault.credentials", read_secret_ability = ReadSecret, equality)]
//!     pub token: SecretField<String>,
//! }
//! ```
//!
//! A secret column cannot be unique.
//!
//! ```compile_fail
//! # use worth_query_decl::facade::*;
//! # use worth_query_decl::facade::application_schema::fragment::SecretField;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(schema, members(Records))]
//! # pub struct Vault;
//! # worth_query_native_scalar_bindings!(pub Codecs);
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(fragment, bindings = Codecs, members(Credential))]
//! # pub struct Records;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(CredentialFacts), reference(Vault, Records))]
//! # pub struct Credential;
//! # worth_query_ability!(pub ReadSecret scoped_to Credential, in Vault);
//! #[derive(WorthQueryRecord)]
//! #[worth_query(bindings = Codecs, aspect = CredentialFacts, fragment = Records, entity = Credential)]
//! pub struct CredentialRow {
//!     #[worth_query(secret, kms_scope = "vault.credentials", read_secret_ability = ReadSecret, unique)]
//!     pub token: SecretField<String>,
//! }
//! ```
//!
//! The summary can be read by an ordinary query.
//!
//! ```
//! # use worth_query_decl::facade::*;
//! # use worth_query_decl::facade::application_schema::{fragment::*, UnitApplicationValueBinding};
//! # use worth_query_decl::facade::authentication::*;
//! # const VAULT: application_identity::ApplicationIdentityNamespace = worth_query_identity_namespace!("example.secret-fence");
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(schema, members(Records))]
//! # pub struct Vault;
//! # worth_query_native_scalar_bindings!(pub Codecs);
//! # impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
//! #     type Binding = WorthQueryExternalPrincipalIdentityBinding;
//! #     const WRITABLE: bool = false;
//! # }
//! # impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
//! #     type Binding = WorthQueryPrincipalMappingStatusBinding;
//! # }
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(fragment, bindings = Codecs, members(Credential, Mapping))]
//! # pub struct Records;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(CredentialFacts), reference(Vault, Records))]
//! # pub struct Credential;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(MappingFacts), relations(MapsTo), reference(Vault, Records))]
//! # pub struct Mapping;
//! # #[derive(WorthQueryRelation)]
//! # #[worth_query(from = Mapping, to = Credential, reference(Vault, Records))]
//! # pub struct MapsTo;
//! # #[derive(WorthQueryRecord)]
//! # #[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
//! # pub struct MappingRow {
//! #     #[worth_query(equality)] pub identity: WorthQueryExternalPrincipalIdentity,
//! #     pub status: WorthQueryPrincipalMappingStatus,
//! # }
//! # worth_query_ability!(pub ReadSecret scoped_to Credential, in Vault);
//! # #[derive(WorthQueryRecord)]
//! # #[worth_query(bindings = Codecs, aspect = CredentialFacts, fragment = Records, entity = Credential)]
//! # pub struct CredentialRow {
//! #     #[worth_query(equality, unique, read_only)] pub id: u64,
//! #     #[worth_query(secret, kms_scope = "vault.credentials", read_secret_ability = ReadSecret)]
//! #     pub token: SecretField<String>,
//! # }
//! # worth_query_principal_binding! {
//! #     pub Reader in Vault, mapping Mapping => Credential {
//! #         identity: MappingRow::COL.identity, status: MappingRow::COL.status,
//! #         target: MapsTo, principal: CredentialRow::COL.id,
//! #     }
//! #     context pub Context { idempotency: u64 = "example.idempotency", denial: UnitApplicationValueBinding, }
//! # }
//! # #[derive(Clone, Debug, WorthQueryRow)]
//! # #[worth_query(schema = Vault, root = Credential, namespace = VAULT, member)]
//! # pub struct Summary {
//! #     #[worth_query(field = CredentialRow::COL.token)]
//! #     pub token: SecretField<String>,
//! # }
//! # #[derive(Clone, Debug, WorthQuery)]
//! # #[worth_query(schema = Vault, context = Context, namespace = VAULT, member,
//! #     root = Credential, scope = CredentialRow::COL.id, result = Summary, public = true, limits = 1)]
//! # pub struct ReadToken { #[worth_query(scope)] pub id: u64 }
//! let _ = ReadTokenQuery::definition();
//! ```
//!
//! Secret summaries cannot be used to order query rows.
//!
//! ```compile_fail,E0080
//! # use worth_query_decl::facade::*;
//! # use worth_query_decl::facade::application_schema::{fragment::*, UnitApplicationValueBinding};
//! # use worth_query_decl::facade::authentication::*;
//! # const VAULT: application_identity::ApplicationIdentityNamespace = worth_query_identity_namespace!("example.secret-fence");
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(schema, members(Records))]
//! # pub struct Vault;
//! # worth_query_native_scalar_bindings!(pub Codecs);
//! # impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
//! #     type Binding = WorthQueryExternalPrincipalIdentityBinding;
//! #     const WRITABLE: bool = false;
//! # }
//! # impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
//! #     type Binding = WorthQueryPrincipalMappingStatusBinding;
//! # }
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(fragment, bindings = Codecs, members(Credential, Mapping))]
//! # pub struct Records;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(CredentialFacts), reference(Vault, Records))]
//! # pub struct Credential;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(MappingFacts), relations(MapsTo), reference(Vault, Records))]
//! # pub struct Mapping;
//! # #[derive(WorthQueryRelation)]
//! # #[worth_query(from = Mapping, to = Credential, reference(Vault, Records))]
//! # pub struct MapsTo;
//! # #[derive(WorthQueryRecord)]
//! # #[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
//! # pub struct MappingRow {
//! #     #[worth_query(equality)] pub identity: WorthQueryExternalPrincipalIdentity,
//! #     pub status: WorthQueryPrincipalMappingStatus,
//! # }
//! # worth_query_ability!(pub ReadSecret scoped_to Credential, in Vault);
//! # #[derive(WorthQueryRecord)]
//! # #[worth_query(bindings = Codecs, aspect = CredentialFacts, fragment = Records, entity = Credential)]
//! # pub struct CredentialRow {
//! #     #[worth_query(equality, unique, read_only)] pub id: u64,
//! #     #[worth_query(secret, kms_scope = "vault.credentials", read_secret_ability = ReadSecret)]
//! #     pub token: SecretField<String>,
//! # }
//! # worth_query_principal_binding! {
//! #     pub Reader in Vault, mapping Mapping => Credential {
//! #         identity: MappingRow::COL.identity, status: MappingRow::COL.status,
//! #         target: MapsTo, principal: CredentialRow::COL.id,
//! #     }
//! #     context pub Context { idempotency: u64 = "example.idempotency", denial: UnitApplicationValueBinding, }
//! # }
//! # #[derive(Clone, Debug, WorthQueryRow)]
//! # #[worth_query(schema = Vault, root = Credential, namespace = VAULT, member)]
//! # pub struct Summary {
//! #     #[worth_query(field = CredentialRow::COL.token)]
//! #     pub token: SecretField<String>,
//! # }
//! # #[derive(Clone, Debug, WorthQuery)]
//! # #[worth_query(schema = Vault, context = Context, namespace = VAULT, member,
//! #     root = Credential, scope = CredentialRow::COL.id, result = Summary, public = true, limits = 1)]
//! # pub struct ReadToken { #[worth_query(scope)] pub id: u64 }
//! use application_query::ApplicationQueryOrderingDirection::Ascending;
//! let _ = ReadTokenQuery::definition().order_by(Summary::token(), Ascending);
//! ```
//!
//! Secret summaries cannot be extracted as managed-index sources.
//!
//! ```compile_fail,E0080
//! # use worth_query_decl::facade::*;
//! # use worth_query_decl::facade::application_schema::{fragment::*, UnitApplicationValueBinding};
//! # use worth_query_decl::facade::authentication::*;
//! # const VAULT: application_identity::ApplicationIdentityNamespace = worth_query_identity_namespace!("example.secret-fence");
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(schema, members(Records))]
//! # pub struct Vault;
//! # worth_query_native_scalar_bindings!(pub Codecs);
//! # impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
//! #     type Binding = WorthQueryExternalPrincipalIdentityBinding;
//! #     const WRITABLE: bool = false;
//! # }
//! # impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
//! #     type Binding = WorthQueryPrincipalMappingStatusBinding;
//! # }
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(fragment, bindings = Codecs, members(Credential, Mapping))]
//! # pub struct Records;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(CredentialFacts), reference(Vault, Records))]
//! # pub struct Credential;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(MappingFacts), relations(MapsTo), reference(Vault, Records))]
//! # pub struct Mapping;
//! # #[derive(WorthQueryRelation)]
//! # #[worth_query(from = Mapping, to = Credential, reference(Vault, Records))]
//! # pub struct MapsTo;
//! # #[derive(WorthQueryRecord)]
//! # #[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
//! # pub struct MappingRow {
//! #     #[worth_query(equality)] pub identity: WorthQueryExternalPrincipalIdentity,
//! #     pub status: WorthQueryPrincipalMappingStatus,
//! # }
//! # worth_query_ability!(pub ReadSecret scoped_to Credential, in Vault);
//! # #[derive(WorthQueryRecord)]
//! # #[worth_query(bindings = Codecs, aspect = CredentialFacts, fragment = Records, entity = Credential)]
//! # pub struct CredentialRow {
//! #     #[worth_query(equality, unique, read_only)] pub id: u64,
//! #     #[worth_query(secret, kms_scope = "vault.credentials", read_secret_ability = ReadSecret)]
//! #     pub token: SecretField<String>,
//! # }
//! # worth_query_principal_binding! {
//! #     pub Reader in Vault, mapping Mapping => Credential {
//! #         identity: MappingRow::COL.identity, status: MappingRow::COL.status,
//! #         target: MapsTo, principal: CredentialRow::COL.id,
//! #     }
//! #     context pub Context { idempotency: u64 = "example.idempotency", denial: UnitApplicationValueBinding, }
//! # }
//! # #[derive(Clone, Debug, WorthQueryRow)]
//! # #[worth_query(schema = Vault, root = Credential, namespace = VAULT, member)]
//! # pub struct Summary {
//! #     #[worth_query(field = CredentialRow::COL.token)]
//! #     pub token: SecretField<String>,
//! # }
//! # #[derive(Clone, Debug, WorthQuery)]
//! # #[worth_query(schema = Vault, context = Context, namespace = VAULT, member,
//! #     root = Credential, scope = CredentialRow::COL.id, result = Summary, public = true, limits = 1)]
//! # pub struct ReadToken { #[worth_query(scope)] pub id: u64 }
//! use application_query::ApplicationManagedIndexDefinition;
//! #[derive(WorthManagedIndex)]
//! #[worth_query(schema = Vault, entity = Credential, source = ReadTokenBinding, probe = u64)]
//! pub struct CredentialIndex;
//! let _ = ApplicationManagedIndexDefinition::<Vault, CredentialIndex>::new();
//! ```
//!
