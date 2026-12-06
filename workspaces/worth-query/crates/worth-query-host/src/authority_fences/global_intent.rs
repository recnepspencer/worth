//! Run an action scoped to a branched record through a branch session.
//!
//! ```
//! # use worth_query_decl::facade::{
//! #     application_identity::ApplicationIdentityNamespace,
//! #     application_program::ApplicationProgramDefinition,
//! #     application_schema::{fragment::*, *},
//! #     authentication::*,
//! #     *,
//! # };
//! # use worth_query_host::facade::WorthQueryHostSession;
//!
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(schema, members(Records))]
//! # pub struct Workspace;
//! # worth_query_native_scalar_bindings!(pub Codecs);
//! # impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
//! #     type Binding = WorthQueryExternalPrincipalIdentityBinding;
//! # }
//! # impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
//! #     type Binding = WorthQueryPrincipalMappingStatusBinding;
//! # }
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(fragment, bindings = Codecs, members(Mapping, Setting, Owner, SettingActions))]
//! # pub struct Records;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(MappingFacts), relations(Target), reference(Workspace, Records))]
//! # pub struct Mapping;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(SettingFacts), reference(Workspace, Records))]
//! # pub struct Setting;
//! # #[derive(WorthQueryRelation)]
//! # #[worth_query(to = Setting, from = Mapping, reference(Workspace, Records))]
//! # pub struct Target;
//! # #[derive(WorthQueryRecord)]
//! # #[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
//! # pub struct MappingRow {
//! #     #[worth_query(equality, unique, read_only)]
//! #     pub identity: WorthQueryExternalPrincipalIdentity,
//! #     #[worth_query(equality)]
//! #     pub status: WorthQueryPrincipalMappingStatus,
//! # }
//! # #[derive(WorthQueryRecord)]
//! # #[worth_query(bindings = Codecs, aspect = SettingFacts, fragment = Records, entity = Setting)]
//! # pub struct SettingRow {
//! #     #[worth_query(equality, unique, read_only)]
//! #     pub key: u64,
//! #     pub enabled: bool,
//! # }
//! # worth_query_principal_binding! {
//! #     pub Owner in Workspace, mapping Mapping => Setting {
//! #         identity: MappingRow::COL.identity, status: MappingRow::COL.status,
//! #         target: Target, principal: SettingRow::COL.key,
//! #     }
//! #     context pub Context {
//! #         idempotency: u64 = "workspace.setting.idempotency",
//! #         denial: UnitApplicationValueBinding,
//! #     }
//! # }
//! # const CHANGE: ApplicationIdentityNamespace = worth_query_identity_namespace!("workspace.setting.change");
//! # #[derive(Clone, serde::Serialize, WorthQueryAction)]
//! # #[worth_query(schema = Workspace, context = Context, namespace = CHANGE, member,
//! #     input = ChangeInput, operation = Change, binding = ChangeBinding,
//! #     result = UnitApplicationValueBinding, decision = (), principal_only,
//! #     access(read_fields: [SettingRow::COL.key]; writes: [SettingRow::COL.enabled];))]
//! # pub struct SetEnabled {
//! #     #[worth_query(scope = SettingRow::COL.key)]
//! #     pub key: u64,
//! #     pub enabled: bool,
//! # }
//!
//! # pub struct SettingActions;
//! # impl Registration<Workspace> for SettingActions {
//! #     fn register(
//! #         builder: ApplicationSchemaDeclarationBuilder<Workspace>,
//! #     ) -> Result<ApplicationSchemaDeclarationBuilder<Workspace>, ApplicationSchemaDeclarationDenial> {
//! #         let definition = Change::reference().definition().no_external_effect().no_aftermath().finish();
//! #         Ok(builder.declared_operation(definition).application_mutation_binding::<ChangeBinding>())
//! #     }
//! # }
//!
//! fn submit<P: ApplicationProgramDefinition<Workspace>>(
//!     session: &WorthQueryHostSession<'_, Workspace, P>,
//!     action: SetEnabled,
//! ) {
//!     let _ = session.run(action);
//! }
//! # Workspace::declaration().unwrap();
//! ```
//!
//! Submit a derived action scoped to a global record through the global handle.
//!
//! ```
//! # use worth_query_decl::facade::{
//! #     application_identity::ApplicationIdentityNamespace,
//! #     application_operation::ApplicationMutationIntent,
//! #     application_program::ApplicationProgramDefinition,
//! #     application_schema::{fragment::*, *},
//! #     authentication::*,
//! #     *,
//! # };
//! # use worth_query_host::facade::WorthQueryHostSession;
//!
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(schema, members(), global_fragments(Records))]
//! # pub struct Workspace;
//! # worth_query_native_scalar_bindings!(pub Codecs);
//! # impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
//! #     type Binding = WorthQueryExternalPrincipalIdentityBinding;
//! # }
//! # impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
//! #     type Binding = WorthQueryPrincipalMappingStatusBinding;
//! # }
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(fragment, truth = Global, bindings = Codecs, members(Mapping, Setting, Owner, SettingActions))]
//! # pub struct Records;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(MappingFacts), relations(Target), reference(Workspace, Records))]
//! # pub struct Mapping;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(SettingFacts), reference(Workspace, Records))]
//! # pub struct Setting;
//! # #[derive(WorthQueryRelation)]
//! # #[worth_query(to = Setting, from = Mapping, reference(Workspace, Records))]
//! # pub struct Target;
//! # #[derive(WorthQueryRecord)]
//! # #[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
//! # pub struct MappingRow {
//! #     #[worth_query(equality, unique, read_only)]
//! #     pub identity: WorthQueryExternalPrincipalIdentity,
//! #     #[worth_query(equality)]
//! #     pub status: WorthQueryPrincipalMappingStatus,
//! # }
//! # #[derive(WorthQueryRecord)]
//! # #[worth_query(bindings = Codecs, aspect = SettingFacts, fragment = Records, entity = Setting)]
//! # pub struct SettingRow {
//! #     #[worth_query(equality, unique, read_only)]
//! #     pub key: u64,
//! #     pub enabled: bool,
//! # }
//! # worth_query_principal_binding! {
//! #     pub Owner in Workspace, mapping Mapping => Setting {
//! #         identity: MappingRow::COL.identity, status: MappingRow::COL.status,
//! #         target: Target, principal: SettingRow::COL.key,
//! #     }
//! #     context pub Context {
//! #         idempotency: u64 = "workspace.setting.idempotency",
//! #         denial: UnitApplicationValueBinding,
//! #     }
//! # }
//! # const CHANGE: ApplicationIdentityNamespace = worth_query_identity_namespace!("workspace.setting.change");
//! # #[derive(Clone, serde::Serialize, WorthQueryAction)]
//! # #[worth_query(schema = Workspace, context = Context, namespace = CHANGE, member,
//! #     input = ChangeInput, operation = Change, binding = ChangeBinding,
//! #     result = UnitApplicationValueBinding, decision = (), principal_only,
//! #     access(read_fields: [SettingRow::COL.key]; writes: [SettingRow::COL.enabled];))]
//! # pub struct SetEnabled {
//! #     #[worth_query(scope = SettingRow::COL.key)]
//! #     pub key: u64,
//! #     pub enabled: bool,
//! # }
//!
//! # pub struct SettingActions;
//! # impl Registration<Workspace> for SettingActions {
//! #     fn register(
//! #         builder: ApplicationSchemaDeclarationBuilder<Workspace>,
//! #     ) -> Result<ApplicationSchemaDeclarationBuilder<Workspace>, ApplicationSchemaDeclarationDenial> {
//! #         let definition = Change::reference().definition().no_external_effect().no_aftermath().finish();
//! #         Ok(builder.declared_operation(definition).application_mutation_binding::<ChangeBinding>())
//! #     }
//! # }
//!
//! fn submit<P: ApplicationProgramDefinition<Workspace>>(
//!     session: &WorthQueryHostSession<'_, Workspace, P>,
//!     action: SetEnabled,
//! ) {
//!     let scope = action.scope_binding();
//!     let enabled = ApplicationEncodedScalarValue::try_new(action.enabled).unwrap();
//!     let global = session.global();
//!     let Ok(builder) = global.action::<ChangeBinding, _>(Setting::reference(), action, scope) else {
//!         return;
//!     };
//!     if let Ok(action) = builder.set(SettingRow::COL.enabled, enabled).build() {
//!         let _ = global.run(action);
//!     }
//! }
//! # Workspace::global_declaration().unwrap().unwrap();
//! ```
//!
//! The same derived global input cannot run through the branch session.
//!
//! ```compile_fail,E0271
//! # use worth_query_decl::facade::{
//! #     application_identity::ApplicationIdentityNamespace,
//! #     application_program::ApplicationProgramDefinition,
//! #     application_schema::{fragment::*, *},
//! #     authentication::*,
//! #     *,
//! # };
//! # use worth_query_host::facade::WorthQueryHostSession;
//!
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(schema, members(), global_fragments(Records))]
//! # pub struct Workspace;
//! # worth_query_native_scalar_bindings!(pub Codecs);
//! # impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
//! #     type Binding = WorthQueryExternalPrincipalIdentityBinding;
//! # }
//! # impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
//! #     type Binding = WorthQueryPrincipalMappingStatusBinding;
//! # }
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(fragment, truth = Global, bindings = Codecs, members(Mapping, Setting, Owner, SettingActions))]
//! # pub struct Records;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(MappingFacts), relations(Target), reference(Workspace, Records))]
//! # pub struct Mapping;
//! # #[derive(WorthQuerySchema)]
//! # #[worth_query(entity, aspects(SettingFacts), reference(Workspace, Records))]
//! # pub struct Setting;
//! # #[derive(WorthQueryRelation)]
//! # #[worth_query(to = Setting, from = Mapping, reference(Workspace, Records))]
//! # pub struct Target;
//! # #[derive(WorthQueryRecord)]
//! # #[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
//! # pub struct MappingRow {
//! #     #[worth_query(equality, unique, read_only)]
//! #     pub identity: WorthQueryExternalPrincipalIdentity,
//! #     #[worth_query(equality)]
//! #     pub status: WorthQueryPrincipalMappingStatus,
//! # }
//! # #[derive(WorthQueryRecord)]
//! # #[worth_query(bindings = Codecs, aspect = SettingFacts, fragment = Records, entity = Setting)]
//! # pub struct SettingRow {
//! #     #[worth_query(equality, unique, read_only)]
//! #     pub key: u64,
//! #     pub enabled: bool,
//! # }
//! # worth_query_principal_binding! {
//! #     pub Owner in Workspace, mapping Mapping => Setting {
//! #         identity: MappingRow::COL.identity, status: MappingRow::COL.status,
//! #         target: Target, principal: SettingRow::COL.key,
//! #     }
//! #     context pub Context {
//! #         idempotency: u64 = "workspace.setting.idempotency",
//! #         denial: UnitApplicationValueBinding,
//! #     }
//! # }
//! # const CHANGE: ApplicationIdentityNamespace = worth_query_identity_namespace!("workspace.setting.change");
//! # #[derive(Clone, serde::Serialize, WorthQueryAction)]
//! # #[worth_query(schema = Workspace, context = Context, namespace = CHANGE, member,
//! #     input = ChangeInput, operation = Change, binding = ChangeBinding,
//! #     result = UnitApplicationValueBinding, decision = (), principal_only,
//! #     access(read_fields: [SettingRow::COL.key]; writes: [SettingRow::COL.enabled];))]
//! # pub struct SetEnabled {
//! #     #[worth_query(scope = SettingRow::COL.key)]
//! #     pub key: u64,
//! #     pub enabled: bool,
//! # }
//!
//! # pub struct SettingActions;
//! # impl Registration<Workspace> for SettingActions {
//! #     fn register(
//! #         builder: ApplicationSchemaDeclarationBuilder<Workspace>,
//! #     ) -> Result<ApplicationSchemaDeclarationBuilder<Workspace>, ApplicationSchemaDeclarationDenial> {
//! #         let definition = Change::reference().definition().no_external_effect().no_aftermath().finish();
//! #         Ok(builder.declared_operation(definition).application_mutation_binding::<ChangeBinding>())
//! #     }
//! # }
//!
//! fn submit<P: ApplicationProgramDefinition<Workspace>>(
//!     session: &WorthQueryHostSession<'_, Workspace, P>,
//!     action: SetEnabled,
//! ) {
//!     let _ = session.run(action);
//! }
//! ```
