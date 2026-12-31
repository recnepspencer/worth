// Expansions name `::worth_query_decl`, which no doctest of this crate can
// link; the example below is compiled verbatim by `worth_query_decl` instead.
#![cfg(not(doctest))]
//! Direct-emitting declaration derives, `worth_part!` and `worth_program!`.
//!
//! Applications use these through `worth_query_decl`, which re-exports each
//! macro beside the trait it implements; every expansion names
//! `::worth_query_decl` and emits a compact `const` descriptor plus thin
//! trait impls over that crate's concrete helpers. Nothing expands to
//! `macro_rules!`, and every refusal names the exact fix: raw `f64`, `f32`,
//! `String` and `Vec<u8>` fields, producers without subjects, untagged
//! or zero-sized binary values, and programs without an authorization.
//!
//! This crate cannot depend on `worth_query_decl`, so the example below is
//! compiled as `worth_query_decl`'s root example, which the declaration
//! suite proves byte-identical to it; doctest collection skips this crate.
//!
//! ```
//! use worth_query_decl::{BoundedString, BranchAuthorization, Counter, EntityRef, worth_program};
//! use worth_query_decl::{ProgramDecl, RebacPolicy, WorthAction, WorthEntity};
//! #[derive(WorthEntity)]
//! #[worth(name = "acme.owner")]
//! pub struct Owner { pub name: BoundedString<64> }
//! #[derive(WorthEntity)]
//! #[worth(name = "acme.account", unique(owner, code))]
//! pub struct Account { #[worth(weak_ref = "original holder")] pub owner: EntityRef<Owner>, pub code: BoundedString<16>, pub balance: Counter }
//! #[derive(WorthAction)]
//! #[worth(name = "acme.open", writes(Account))]
//! pub struct Open { pub owner: EntityRef<Owner>, pub code: BoundedString<16> }
//! worth_program! {
//!     pub struct Acme;
//!     name: "acme.ledger", entities: [Owner, Account], actions: [Open],
//!     authorization: BranchAuthorization::all_from(RebacPolicy::new()),
//! }
//! let program = ProgramDecl::of::<Acme>()?;
//! assert_eq!(program.schema("acme.account").map(|s| s.fields().len()), Some(3));
//! assert_eq!(Account::BALANCE.name(), "balance");
//! # Ok::<(), worth_query_decl::Error>(())
//! ```

#![forbid(unsafe_code)]

mod abilities;
mod ability_expr;
mod action;
mod answer;
mod attr;
mod binary;
mod branch;
mod class;
mod codec;
mod evolution;
mod field_index;
mod fields;
mod fold;
#[proc_macro_derive(WorthFold, attributes(worth))]
pub fn worth_fold(input: TokenStream) -> TokenStream {
    listed(input, "folds", fold::derive)
}
mod group;
#[proc_macro_derive(WorthComponents, attributes(worth))]
pub fn worth_components(input: TokenStream) -> TokenStream {
    emit(group::components(parse_macro_input!(input as DeriveInput)))
}
#[proc_macro_derive(WorthGroup, attributes(worth))]
pub fn worth_group(input: TokenStream) -> TokenStream {
    emit(group::derive(parse_macro_input!(input as DeriveInput)))
}
mod reduction;
#[proc_macro_derive(WorthReduction, attributes(worth))]
pub fn worth_reduction(input: TokenStream) -> TokenStream {
    listed(input, "reductions", reduction::derive)
}
mod index;
mod key;
mod naming;
mod observed;
mod opaque;
mod pairs;
mod paths;
mod producer;
mod program;
mod projection;
mod query;
mod reach;
mod reads;
mod refusal;

/// A domain refusal with bounded binary evidence and a message per variant.
/// `#[worth(structural)]` admits it to the checks of a structural class,
/// which then holds no opaque evidence.
#[proc_macro_derive(ProducerRefusal, attributes(worth))]
pub fn producer_refusal(input: TokenStream) -> TokenStream {
    emit(refusal::derive(parse_macro_input!(input as DeriveInput)))
}
mod record;

/// A bounded reachability query over one precedence family.
#[proc_macro_derive(WorthReach, attributes(worth))]
pub fn worth_reach(input: TokenStream) -> TokenStream {
    listed(input, "reaches", reach::derive)
}
mod parts;
mod question;
mod relation;
mod schema;
mod scheme;
mod settled_row;

#[proc_macro_derive(WorthKey, attributes(worth))]
pub fn worth_key(input: TokenStream) -> TokenStream {
    emit(key::derive(parse_macro_input!(input as DeriveInput)))
}

#[proc_macro_derive(WorthPathProducer, attributes(worth))]
pub fn worth_path_producer(input: TokenStream) -> TokenStream {
    listed(input, "path_producers", paths::derive)
}

/// A join of two indexes (`left`, `right`) that settles one `row` per pair
/// of entries that meet.
#[proc_macro_derive(WorthPairProducer, attributes(worth))]
pub fn worth_pair_producer(input: TokenStream) -> TokenStream {
    listed(input, "pair_producers", pairs::derive)
}

/// A row only settlement writes, keyed by the root of a path or by both
/// ends of a pair. Its one gated field, if any, is a `Detailed<T>`.
#[proc_macro_derive(WorthSettledRow, attributes(worth))]
pub fn worth_settled_row(input: TokenStream) -> TokenStream {
    listed(input, "settled", settled_row::derive)
}
mod view;

use proc_macro::TokenStream;
use syn::{parse_macro_input, DeriveInput};

/// Record a derive's authoring list for diagnostics. Membership is still
/// proven independently by the program's sealed declaration table.
fn listed(
    input: TokenStream,
    list: &'static str,
    expand: impl FnOnce(DeriveInput) -> syn::Result<proc_macro2::TokenStream>,
) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let ident = input.ident.clone();
    let hint = format!("move {ident} to {list}:");
    emit(expand(input).map(|tokens| {
        quote::quote! {
            #tokens
            impl ::worth_query_decl::__macro::DeclarationList for #ident {
                const LIST: (&'static str, &'static str) = (#list, #hint);
            }
        }
    }))
}

fn emit(result: syn::Result<proc_macro2::TokenStream>) -> TokenStream {
    result.unwrap_or_else(syn::Error::into_compile_error).into()
}

/// The canonical column codec and `(namespace, version, schema_digest)`
/// fingerprint of a struct or `#[repr(u8 | u16)]` enum with explicit tags.
#[proc_macro_derive(WorthBinaryValue, attributes(worth))]
pub fn worth_binary_value(input: TokenStream) -> TokenStream {
    emit(binary::derive(parse_macro_input!(input as DeriveInput)))
}

/// A bounded, volatile observation with a canonical binary payload.
#[proc_macro_derive(WorthObservedChannel, attributes(worth))]
pub fn worth_observed_channel(input: TokenStream) -> TokenStream {
    listed(input, "observed", observed::derive)
}

/// A stored entity with typed fields.
#[proc_macro_derive(WorthEntity, attributes(worth))]
pub fn worth_entity(input: TokenStream) -> TokenStream {
    listed(input, "entities", schema::derive)
}

/// A relation with explicit from and to entity types.
#[proc_macro_derive(WorthRelation, attributes(worth))]
pub fn worth_relation(input: TokenStream) -> TokenStream {
    listed(input, "relations", relation::derive)
}

/// An aspect of an entity (`aspect_of = E`) or a keyed record.
#[proc_macro_derive(WorthRecord, attributes(worth))]
pub fn worth_record(input: TokenStream) -> TokenStream {
    listed(input, "records", record::derive)
}

/// A typed action and the rows it writes. Entity approvals pair
/// `quorum = RULE` with `approves = CaseProducer`. A contribution
/// reviewed for publication uses `branch_quorum = RULE`.
#[proc_macro_derive(WorthAction, attributes(worth))]
pub fn worth_action(input: TokenStream) -> TokenStream {
    listed(input, "actions", action::derive)
}

/// A typed projection: `#[worth(of = Entity)]` over a subset of the
/// entity's fields, each of the same name and type.
#[proc_macro_derive(WorthProjection, attributes(worth))]
pub fn worth_projection(input: TokenStream) -> TokenStream {
    emit(projection::derive(parse_macro_input!(input as DeriveInput)))
}

/// A query over one entity; its fields are parameters.
#[proc_macro_derive(WorthQuery, attributes(worth))]
pub fn worth_query(input: TokenStream) -> TokenStream {
    listed(input, "queries", query::derive)
}

/// Commit-settled work over a declared subject.
#[proc_macro_derive(WorthProducer, attributes(worth))]
pub fn worth_producer(input: TokenStream) -> TokenStream {
    listed(input, "producers", |input| {
        producer::derive(input, producer::Mode::Settled)
    })
}

/// A demand calculation with a typed question.
#[proc_macro_derive(WorthRecipe, attributes(worth))]
pub fn worth_recipe(input: TokenStream) -> TokenStream {
    listed(input, "recipes", |input| {
        producer::derive(input, producer::Mode::Recipe)
    })
}

/// Evidence for an action approval, evaluated from confined reads.
#[proc_macro_derive(WorthApprovalCase, attributes(worth))]
pub fn worth_approval_case(input: TokenStream) -> TokenStream {
    emit(producer::approval(parse_macro_input!(input as DeriveInput)))
}

/// A binary question. Only an explicit subject field identifies a row.
#[proc_macro_derive(WorthQuestion, attributes(worth))]
pub fn worth_question(input: TokenStream) -> TokenStream {
    emit(question::derive(parse_macro_input!(input as DeriveInput)))
}

/// One key per row: `ordered(..)` or `interval(start, end)`.
#[proc_macro_derive(WorthManagedIndex, attributes(worth))]
pub fn worth_managed_index(input: TokenStream) -> TokenStream {
    listed(input, "indexes", index::managed)
}

/// Many keys per row: `spatial(field)`, `spatial(partition; field)`, `bm25(..)`, `each(field)` or
/// `postings(field)` with `extract = Extractor`.
#[proc_macro_derive(WorthMultikeyIndex, attributes(worth))]
pub fn worth_multikey_index(input: TokenStream) -> TokenStream {
    listed(input, "indexes", index::multikey)
}

/// A fieldless enum of naming roles with explicit tags.
#[proc_macro_derive(WorthNameRole, attributes(worth))]
pub fn worth_name_role(input: TokenStream) -> TokenStream {
    emit(naming::role(parse_macro_input!(input as DeriveInput)))
}

/// The sibling discriminator of a naming role (`role = R`), with its binary
/// codec (`name = "..."`).
#[proc_macro_derive(WorthNameDiscriminator, attributes(worth))]
pub fn worth_name_discriminator(input: TokenStream) -> TokenStream {
    emit(naming::discriminator(parse_macro_input!(
        input as DeriveInput
    )))
}

/// A plain fieldless enum of domain abilities (`name = "..."`): each
/// variant's identity is its namespace and persisted name, never a number.
#[proc_macro_derive(WorthAbilities, attributes(worth))]
pub fn worth_abilities(input: TokenStream) -> TokenStream {
    listed(input, "abilities", abilities::derive)
}

/// The protection branches of one name (`name = "..."`) or prefix
/// (`prefix = "..."`) are created with.
#[proc_macro_derive(WorthBranch, attributes(worth))]
pub fn worth_branch(input: TokenStream) -> TokenStream {
    listed(input, "branches", branch::derive)
}

/// A full-destination reference gate compiled from the program's fields.
#[proc_macro_derive(WorthReferenceGate, attributes(worth))]
pub fn worth_reference_gate(input: TokenStream) -> TokenStream {
    emit(scheme::gate(parse_macro_input!(input as DeriveInput)))
}

/// A persistent naming scheme over an entity, a relation's edges or the
/// groups a relation connects.
#[proc_macro_derive(WorthNamingScheme, attributes(worth))]
pub fn worth_naming_scheme(input: TokenStream) -> TokenStream {
    listed(input, "naming", scheme::derive)
}

/// Declares a domain's local types and optional `uses: [OtherPart, ...]`.
/// A part has no program name, version or authorization of its own.
/// Make the part as visible as the declarations it lists. Their public
/// `ListedIn` implementations name the part as their owner.
#[proc_macro]
pub fn worth_part(input: TokenStream) -> TokenStream {
    emit(program::expand(input, program::Kind::Part))
}

/// Declares a program: `pub struct P;` then `name:`, optional `version:`,
/// optional `parts: [Domain, ...]`, the declaration lists and the required
/// `authorization:`. A listed type is at least as visible as the program.
/// `face_of: Whole` and lists alone
/// declare the public face of the crate's own program `Whole`.
#[proc_macro]
pub fn worth_program(input: TokenStream) -> TokenStream {
    emit(program::expand(input, program::Kind::Whole))
}

/// A reusable set of producer inputs.
#[proc_macro_derive(WorthReads, attributes(worth))]
pub fn worth_reads(input: TokenStream) -> TokenStream {
    emit(reads::derive(parse_macro_input!(input as DeriveInput)))
}
