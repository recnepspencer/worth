//! Derive syntax over Query's public declaration and host projection traits.
//!
//! Applications use these derives through `worth_query_decl::facade` and
//! `worth_query_host::facade`, never by depending on this crate. Every derive
//! expands into the same public trait impls and declaration macros a
//! hand-written declaration uses, so derived and hand-written members mix
//! freely in one schema. Expansions name `::worth_query_decl` and, for
//! projections, `::worth_query_host`; an application depends on both.
//!
//! - `WorthQuerySchema`: one marker's schema role (`schema`, `fragment`,
//!   `entity` or `relation`).
//! - `WorthQueryRelation`: a standalone relation marker, its integrity
//!   constants, and its optional `reference()` constructor.
//! - `WorthQueryRecord`: an aspect marker, its `Record` shape, optional
//!   column selection aliases, and zero-string field selectors, from one row
//!   struct.
//! - `WorthQueryProjection`: the slot markers, their portable identities, the
//!   query result shape and the projection, from one result row struct.
//! - `WorthQuery`: the query marker, input binding, named parameters, scope
//!   extractor, query binding, and optional definition defaults, from one
//!   request struct.
//! - `WorthQueryAction`: the input binding, typed input-field accessors,
//!   operation, mutation binding and optional source-completion delivery, from
//!   one input struct.
//! - `WorthQueryNameRole`: a persistent-name scheme's roles, their
//!   dependencies and their canonical order, from one enum.
//! - `ApplicationNameDiscriminator`: a persistent-name discriminator's
//!   canonical encoding, from one struct or enum.
//! - `WorthQueryVocabulary`: a closed enum's durable codes and identity
//!   scalar binding.
//! - `WorthQueryAbilities`: one ability marker per variant, scoped to one
//!   entity, for role-matrix installation.
//! - `WorthQueryRecurringRule`: a desktop recurring rule's fire operation,
//!   invoker and conditional binding, from one unit marker.
//!
//! Identities derive from an `ApplicationIdentityNamespace`; its role
//! overrides, explicit `name`, `column` and `slot` keys keep existing wire
//! identities. Malformed attributes fail with an error at the offending key.
#![forbid(unsafe_code)]

use proc_macro::TokenStream;

mod abilities;
#[cfg(test)]
mod abilities_tests;
mod action;
mod action_group;
mod binary_value;
mod case;
mod component_set;
mod context;
mod cross_branch_projection;
#[cfg(test)]
mod derive_contract_tests;
mod derived;
mod derived_relation;
mod edit;
mod facade_paths;
mod feature;
mod feature_dependency;
mod finite_case;
mod grammar;
mod home_program;
mod hygiene;
mod identifier_token;
mod identity_member;
mod invariant;
mod managed_index;
mod memo_footprint;
mod name_discriminator;
mod name_role;
mod one_of;
mod producer;
mod program;
mod projected_domain;
mod projection;
mod query;
mod read_operation;
mod reading;
mod record;
mod recurring_rule;
mod relation;
mod resource;
mod schema;
mod vocabulary;
#[cfg(test)]
mod vocabulary_tests;

/// Declares a versioned, fixed-width, metered `BinaryValueDelegate`,
/// `ApplicationScalarValueBinding`, `ApplicationReadableScalarValueBinding`,
/// `WorthQueryDefaultValueBinding`, and `WorthBinaryWireField` from a struct.
/// For variable-length binary record columns, see the `binary: Delegate`
/// pattern in the `worth_query_decl::worth_query_value_binding!` rustdoc.
#[proc_macro_derive(WorthBinaryValue, attributes(worth_binary, worth_query))]
pub fn derive_worth_binary_value(input: TokenStream) -> TokenStream {
    expand(input, binary_value::expand)
}

/// Declares a unit struct's `ApplicationManagedIndexBinding<Schema>` with
/// checked binary-source-tree defaults and optional stock or custom provider wiring.
/// A stock `kind` refines with one row function: `refinement = Some(exact_fn)`.
/// A custom `kind` names its provider's declared refinement meaning instead.
/// `summary = Type` declares the summary every typed fold of the index returns.
#[proc_macro_derive(WorthManagedIndex, attributes(worth_index, worth_query))]
pub fn derive_worth_managed_index(input: TokenStream) -> TokenStream {
    expand(input, managed_index::expand)
}

/// Declares a unit struct's schema role: `schema` (an installation root),
/// `fragment`, `entity` or `relation`.
#[proc_macro_derive(WorthQuerySchema, attributes(worth_query))]
pub fn derive_worth_query_schema(input: TokenStream) -> TokenStream {
    expand(input, schema::expand)
}

/// Declares a unit struct's `Relation` trait, integrity constants and optional
/// `reference()` constructor.
#[proc_macro_derive(WorthQueryRelation, attributes(worth_query))]
pub fn derive_worth_query_relation(input: TokenStream) -> TokenStream {
    expand(input, relation::expand)
}

/// Declares an aspect, its record shape and its column selections from one
/// row struct.
#[proc_macro_derive(WorthQueryRecord, attributes(worth_query))]
pub fn derive_worth_query_record(input: TokenStream) -> TokenStream {
    expand(input, record::expand)
}

/// Declares an exclusive aspect group from the enum's record cases.
#[proc_macro_derive(WorthQueryOneOf, attributes(worth_query))]
pub fn derive_worth_query_one_of(input: TokenStream) -> TokenStream {
    expand(input, one_of::expand)
}

/// Declares the schema and explicit global ability for a cross-branch projection.
#[proc_macro_derive(WorthCrossBranchProjection, attributes(worth_query))]
pub fn derive_worth_cross_branch_projection(input: TokenStream) -> TokenStream {
    expand(input, cross_branch_projection::expand)
}

/// Declares a query result row's slots, result shape and projection.
#[proc_macro_derive(WorthQueryProjection, attributes(worth_query))]
pub fn derive_worth_query_projection(input: TokenStream) -> TokenStream {
    expand(input, projection::expand)
}

/// Alias for [`WorthQueryProjection`]: declares a typed query result row's
/// slots, result shape, projection, and self-binding for `result = Row`.
#[proc_macro_derive(WorthQueryRow, attributes(worth_query))]
pub fn derive_worth_query_row(input: TokenStream) -> TokenStream {
    expand(input, projection::expand)
}

/// Declares a typed application query, its parameter references, its request
/// binding and optional definition defaults from one request struct.
/// Choose `ability = Ability::reference()` (or `authorization = ..`) for a
/// governed query or `public = true` for public access. Use
/// `live = whole_result` to subscribe to the complete result.
#[proc_macro_derive(WorthQuery, attributes(worth_query))]
pub fn derive_worth_query(input: TokenStream) -> TokenStream {
    expand(input, query::expand)
}

/// Declares a mutation action from its input struct.
/// For `Foo`, the generated companions default to `FooInput`, `FooOp`,
/// `FooBinding` and `FooDelivery`. The result defaults to
/// `UnitApplicationValueBinding`. Each name can be set explicitly.
///
/// Use a relation field as `access(writes: [SelectionType => selection()];)`
/// and include the relation in `read_relations`. The derive supplies the
/// write marker and registers the selected field.
///
/// Use record bundles to grant scalar initialization and updates together.
/// A handler can initialize a key with `EntryRow::COL.key` and upsert mutable
/// fields using `EntryRow::WRITABLE_COLS`. The action scope sets the truth class
/// for both grants.
///
/// ```ignore
/// #[worth_query(access(
///     creates: [Entry];
///     init_records: [EntryRow];
///     write_records: [EntryRow];
/// ))]
/// ```
#[proc_macro_derive(WorthQueryAction, attributes(worth_query, worth_query_action_defaults))]
pub fn derive_worth_query_action(input: TokenStream) -> TokenStream {
    expand(input, action::expand)
}

/// Shares schema, context, namespace and scope defaults across action structs.
///
/// Write comma-separated defaults followed by a semicolon and structs deriving
/// [`WorthQueryAction`]. Each action declares `decision`, `access(...)`, and
/// either `authorize(...)` or `principal_only`.
#[proc_macro]
pub fn worth_query_actions(input: TokenStream) -> TokenStream {
    syn::parse_macro_input!(input as action_group::ActionGroup)
        .expand()
        .into()
}

/// Declares a persistent-name scheme's roles from an enum and orders it by
/// canonical role order, then numeric index.
#[proc_macro_derive(WorthQueryNameRole, attributes(worth_query, depends_on))]
pub fn derive_worth_query_name_role(input: TokenStream) -> TokenStream {
    expand(input, name_role::expand)
}

/// Declares a persistent-name discriminator's canonical encoding from its
/// fields or variants.
#[proc_macro_derive(ApplicationNameDiscriminator, attributes(worth_query))]
pub fn derive_application_name_discriminator(input: TokenStream) -> TokenStream {
    expand(input, name_discriminator::expand)
}

/// Declares a closed, code-identified enum's identity scalar binding and its
/// `ApplicationValueVocabulary`, from explicit variant codes.
#[proc_macro_derive(WorthQueryVocabulary, attributes(worth_query))]
pub fn derive_worth_query_vocabulary(input: TokenStream) -> TokenStream {
    expand(input, vocabulary::expand)
}

/// Declares a scalar backed by explicit durable vocabulary codes.
#[proc_macro_derive(WorthQueryScalar, attributes(worth_query))]
pub fn derive_worth_query_scalar(input: TokenStream) -> TokenStream {
    expand(input, vocabulary::expand_scalar)
}

/// Declares one ability marker per unit variant, all scoped to one entity, and
/// the enum's `ApplicationAbilityVocabulary`.
#[proc_macro_derive(WorthQueryAbilities, attributes(worth_query))]
pub fn derive_worth_query_abilities(input: TokenStream) -> TokenStream {
    expand(input, abilities::expand)
}

/// Expands the corresponding typed declaration contract.
#[proc_macro_derive(WorthQueryResource, attributes(worth_query))]
pub fn derive_resource(input: TokenStream) -> TokenStream {
    expand(input, resource::expand)
}

/// Declares an executable reading and, unless `operation` names one, its
/// `{Name}Read` operation observing exactly `reads(..)`. With `root` and
/// `context` a session reads it; `memoize(capacity = N, bytes = B)` keeps its answers.
/// Use `reads(authorize(Ability), content_fields(content_field(Column, Format)))`
/// to declare ability requirements and typed content access in that operation.
/// Use `scope_path(..)` to evaluate those abilities at a related entity, and
/// `relation_fields(..)` to admit exact relation payload columns.
/// If the operation is ability-governed, add `disclosure_scope_key = principal`
/// to the `memoize(...)` attribute.
#[proc_macro_derive(WorthQueryReading, attributes(worth_query))]
pub fn derive_reading(input: TokenStream) -> TokenStream {
    expand(input, reading::expand)
}

/// Sums the owned heap backing of a struct's fields or an enum's active variant.
#[proc_macro_derive(MemoFootprint)]
pub fn derive_memo_footprint(input: TokenStream) -> TokenStream {
    expand(input, memo_footprint::expand)
}

/// Declares a family of features refreshed in the order of their `acyclic`
/// `depends_on` relation, and its `{Name}Links` operation observing them.
#[proc_macro_derive(WorthQueryFeatureDependsOn, attributes(worth_query))]
pub fn derive_feature_depends_on(input: TokenStream) -> TokenStream {
    expand(input, feature_dependency::expand)
}

/// Expands the corresponding typed declaration contract.
#[proc_macro_derive(WorthQueryDerivedRelation, attributes(worth_query))]
pub fn derive_derived_relation(input: TokenStream) -> TokenStream {
    expand(input, derived_relation::expand)
}

/// Expands the corresponding typed declaration contract.
#[proc_macro_derive(WorthQueryProjectedDomain, attributes(worth_query))]
pub fn derive_projected_domain(input: TokenStream) -> TokenStream {
    expand(input, projected_domain::expand)
}

/// Expands the corresponding typed declaration contract.
#[proc_macro_derive(WorthQueryProducer, attributes(worth_query))]
pub fn derive_producer(input: TokenStream) -> TokenStream {
    expand(input, producer::expand)
}

/// Expands the corresponding typed declaration contract.
#[proc_macro_derive(WorthQueryFiniteCase, attributes(worth_query))]
pub fn derive_finite_case(input: TokenStream) -> TokenStream {
    expand(input, finite_case::expand)
}

/// Expands the corresponding typed declaration contract.
#[proc_macro_derive(WorthQueryEdit, attributes(worth_query))]
pub fn derive_edit(input: TokenStream) -> TokenStream {
    expand(input, edit::expand)
}

/// Expands the corresponding typed declaration contract.
#[proc_macro_derive(WorthQueryComponentSet, attributes(worth_query))]
pub fn derive_component_set(input: TokenStream) -> TokenStream {
    expand(input, component_set::expand)
}

/// Expands the corresponding typed declaration contract.
#[proc_macro_derive(WorthQueryFeature, attributes(worth_query))]
pub fn derive_feature(input: TokenStream) -> TokenStream {
    expand(input, feature::expand)
}

/// Declares a single-feature program and its schema for `worth_query_host::Home`.
///
/// Supply `owner`, a stable program `identity`, contribution `members`,
/// commit `rules`, and the named `feature` with its declarations. The
/// contribution and feature identities are the program identity suffixed
/// with `.contribution` and `.feature`. The feature runtime defaults when
/// its declared components do. See `HomeConfig::desktop_default`.
/// Add an optional `installable: { fn branch_authorization() -> ... { ... } }`
/// after the feature to implement any `InstallableProgram` hooks.
#[proc_macro]
pub fn worth_query_home_program(input: TokenStream) -> TokenStream {
    home_program::expand(syn::parse_macro_input!(input as home_program::HomeProgram)).into()
}

/// Expands the corresponding typed declaration contract.
#[proc_macro_derive(WorthQueryProgram, attributes(worth_query))]
pub fn derive_program(input: TokenStream) -> TokenStream {
    expand(input, program::expand)
}

/// Expands the corresponding typed declaration contract.
#[proc_macro_derive(WorthQueryDerived, attributes(worth_query))]
pub fn derive_derived(input: TokenStream) -> TokenStream {
    expand(input, derived::expand)
}

/// Expands the corresponding typed declaration contract.
#[proc_macro_derive(WorthQueryContext, attributes(worth_query))]
pub fn derive_context(input: TokenStream) -> TokenStream {
    expand(input, context::expand)
}

/// Declares a desktop recurring rule: its fire operation, invoker and
/// conditional binding, bound to one rule record (`recurring_rule.rs`).
#[doc(hidden)]
#[proc_macro]
pub fn __worth_query_access_write_markers(input: TokenStream) -> TokenStream {
    grammar::access_writes::lower_markers(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[proc_macro_derive(WorthQueryRecurringRule, attributes(worth_query))]
pub fn derive_recurring_rule(input: TokenStream) -> TokenStream {
    expand(input, recurring_rule::expand)
}

/// Declares invariant meaning with an explicit applicability contract.
/// `id` is a single identifier without dots. The provider defaults to
/// `PRIMARY_RELATIONAL_PROVIDER`, which an explicit `provider` must match.
#[proc_macro_derive(WorthQueryInvariant, attributes(worth_query))]
pub fn derive_invariant(input: TokenStream) -> TokenStream {
    expand(input, invariant::expand)
}

fn expand(
    input: TokenStream,
    derive: fn(&syn::DeriveInput) -> syn::Result<proc_macro2::TokenStream>,
) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::DeriveInput);
    derive(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
