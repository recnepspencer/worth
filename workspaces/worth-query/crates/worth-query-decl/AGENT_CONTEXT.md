# worth-query-decl

Generated from the machine-owned Road 1 boundary model. Do not edit by hand.
Canonical machine constitution: `tools/boundary-check/config/road1.toml`

- Constitutional class: `framework/query-audience`
- Domain noun: `declaration`
- Crate root: `workspaces/worth-query/crates/worth-query-decl`
- Road 1 exemplar role: Query declaration audience facade over `worth-query-declaration`
- Deferred next homes:

- Public surface: facade-only
- Declared facade exports (glob routes remain explicit): `ApplicationNameDiscriminator, BlobField, BlobPutOptions, CanonicalF32, CanonicalF64, CanonicalQueryArtifact, InlineBytes, MemoFootprint, OccurrencePath, WorthBinaryValue, WorthCrossBranchProjection, WorthManagedIndex, WorthQuery, WorthQueryAbilities, WorthQueryAction, WorthQueryComponentSet, WorthQueryContext, WorthQueryDerived, WorthQueryDerivedRelation, WorthQueryEdit, WorthQueryFeature, WorthQueryFeatureDependsOn, WorthQueryFiniteCase, WorthQueryInvariant, WorthQueryName, WorthQueryNameRole, WorthQueryOneOf, WorthQueryProducer, WorthQueryProgram, WorthQueryProjectedDomain, WorthQueryProjection, WorthQueryReading, WorthQueryRecord, WorthQueryRelation, WorthQueryResource, WorthQueryRow, WorthQueryScalar, WorthQuerySchema, WorthQueryVocabulary, __worth_query_access_write_markers, application_aftermath, application_capability, application_identity, application_naming, application_operation, application_program, application_query, application_resource, application_schema, authentication, authoring, binding, blobs, branch, canonicalization, conditional, cross_branch_projection, diagnostics, expressions, identity, identity_authority, portable_identity, program_transition, worth_query_ability, worth_query_access_fragment, worth_query_actions, worth_query_application_query, worth_query_authentication_audience, worth_query_authentication_method, worth_query_binary_bindings, worth_query_capability, worth_query_capability_context, worth_query_capability_context_entity_slot, worth_query_capability_provenance, worth_query_conditional_node, worth_query_default_build_id, worth_query_disclosure_classification, worth_query_effect, worth_query_feature_spec, worth_query_identity, worth_query_identity_member, worth_query_identity_namespace, worth_query_mutation_binding, worth_query_name_discriminator, worth_query_native_scalar_bindings, worth_query_one_of_cases, worth_query_operation, worth_query_operation_creates, worth_query_operation_deletes, worth_query_operation_emits, worth_query_operation_expects_fact, worth_query_operation_expects_version, worth_query_operation_links, worth_query_operation_reads, worth_query_operation_removes_aspects, worth_query_operation_unlinks, worth_query_operation_writes, worth_query_policy, worth_query_portable_type, worth_query_principal_binding, worth_query_principal_issuer, worth_query_program_transition, worth_query_query_binding, worth_query_standing_grants, worth_query_structured_value_binding, worth_query_value_binding, worth_query_workflow, worth_query_workflow_controls, worth_query_workflow_read_binding`
- Owned internal modules: `none`
- Allowed in-tree dependency bands: `none`

Boundary guidance (the compiler and retained checks own enforcement):
- Framework Query audience facade (`declaration`); legal consuming bands: entry, cert.
- May depend only on its configured authority packages: `worth-query-declaration`; must not depend on other audience facades.
- Leaf re-export surface only; guidance: declaration artifacts and handles.

Skeleton fence:
- Framework audience facade: re-export-only; no seed-skeleton allowlist.
