// Expansions name `::worth_query_decl`, which no doctest of this crate can
// link; the example below is compiled verbatim by `worth_query_decl` instead.
#![cfg(not(doctest))]
//! Direct-emitting declaration derives, `worth_part!` and `worth_program!`.
//!
//! Applications use these through `worth_query_decl`, which re-exports each
//! macro; every expansion names `::worth_query_decl` and emits a compact
//! `const` descriptor plus thin trait impls over that crate's concrete helpers.
//! Nothing expands to `macro_rules!`, and every refusal names the exact fix.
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
//!     name: "acme.ledger",
//!     declare: [Owner, Account, Open],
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
mod declarations;
mod edits;
mod effect;
mod entry;
mod evolution;
mod field_index;
mod fields;
mod fk;
mod fold;
mod group;
mod host_attrs;
mod index;
mod key;
mod naming;
mod native;
mod observed;
mod opaque;
mod pairs;
mod parts;
mod paths;
mod producer;
mod program;
mod projection;
mod query;
mod question;
mod reach;
mod reads;
mod record;
mod reduction;
mod refusal;
mod relation;
mod rules;
mod scalar;
mod schema;
mod scheme;
mod settled_row;
mod view;

use proc_macro::TokenStream;
use quote::quote;
use syn::{parse_macro_input, DeriveInput};

use entry::{declared_assoc, declared_of, declared_with, emit, plain};

#[proc_macro_derive(ProducerRefusal, attributes(worth))]
pub fn producer_refusal(input: TokenStream) -> TokenStream {
    plain(input, refusal::derive)
}

#[proc_macro_derive(WorthBinaryValue, attributes(worth))]
pub fn worth_binary_value(input: TokenStream) -> TokenStream {
    plain(input, binary::derive)
}

#[proc_macro_derive(WorthScalar, attributes(worth))]
pub fn worth_scalar(input: TokenStream) -> TokenStream {
    plain(input, scalar::derive)
}

#[proc_macro_derive(WorthAction, attributes(worth))]
pub fn worth_action(input: TokenStream) -> TokenStream {
    plain(input, action::derive)
}

#[proc_macro_attribute]
pub fn view(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(declarations::declare(attr, item, None, projection::derive))
}

#[proc_macro_derive(WorthQuestion, attributes(worth))]
pub fn worth_question(input: TokenStream) -> TokenStream {
    plain(input, question::derive)
}

#[proc_macro_derive(WorthKey, attributes(worth))]
pub fn worth_key(input: TokenStream) -> TokenStream {
    plain(input, key::derive)
}

#[proc_macro_derive(WorthComponents, attributes(worth))]
pub fn worth_components(input: TokenStream) -> TokenStream {
    plain(input, group::components)
}

#[proc_macro_derive(WorthGroup, attributes(worth))]
pub fn worth_group(input: TokenStream) -> TokenStream {
    plain(input, group::derive)
}

#[proc_macro_derive(WorthNameRole, attributes(worth))]
pub fn worth_name_role(input: TokenStream) -> TokenStream {
    plain(input, naming::role)
}

#[proc_macro_derive(WorthNameDiscriminator, attributes(worth))]
pub fn worth_name_discriminator(input: TokenStream) -> TokenStream {
    plain(input, naming::discriminator)
}

#[proc_macro_derive(WorthReferenceGate, attributes(worth))]
pub fn worth_reference_gate(input: TokenStream) -> TokenStream {
    plain(input, scheme::gate)
}

#[proc_macro_attribute]
pub fn settle_inputs(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(declarations::declare(attr, item, None, reads::derive))
}

#[proc_macro_derive(WorthEntity, attributes(worth))]
pub fn worth_entity(input: TokenStream) -> TokenStream {
    plain(input, schema::derive)
}

#[proc_macro_derive(WorthRelation, attributes(worth))]
pub fn worth_relation(input: TokenStream) -> TokenStream {
    declared_assoc(
        input,
        "Relation",
        "WorthRelation",
        "RELATION",
        relation::derive,
    )
}

#[proc_macro_derive(WorthRecord, attributes(worth))]
pub fn worth_record(input: TokenStream) -> TokenStream {
    declared_assoc(input, "Record", "WorthRecord", "RECORD", record::derive)
}

#[proc_macro_attribute]
pub fn listing(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(declarations::declare(
        attr,
        item,
        Some("Query"),
        query::derive,
    ))
}

#[proc_macro_derive(WorthProducer, attributes(worth))]
pub fn worth_producer(input: TokenStream) -> TokenStream {
    declared_assoc(input, "Producer", "WorthProducer", "PRODUCER", |i| {
        producer::derive(i, producer::Mode::Settled)
    })
}

#[proc_macro_attribute]
pub fn question(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(declarations::declare(attr, item, Some("Producer"), |i| {
        producer::derive(i, producer::Mode::Recipe)
    }))
}

#[proc_macro_derive(WorthIndex, attributes(worth))]
pub fn worth_index(input: TokenStream) -> TokenStream {
    declared_assoc(input, "Index", "WorthIndex", "INDEX", index::derive)
}

#[proc_macro_derive(WorthReach, attributes(worth))]
pub fn worth_reach(input: TokenStream) -> TokenStream {
    declared_assoc(input, "Reach", "WorthReach", "REACH", reach::derive)
}

#[proc_macro_derive(WorthPathProducer, attributes(worth))]
pub fn worth_path_producer(input: TokenStream) -> TokenStream {
    declared_assoc(
        input,
        "PathProducer",
        "WorthPathProducer",
        "PATHS",
        paths::derive,
    )
}

#[proc_macro_derive(WorthPairProducer, attributes(worth))]
pub fn worth_pair_producer(input: TokenStream) -> TokenStream {
    declared_assoc(
        input,
        "PairProducer",
        "WorthPairProducer",
        "PAIRS",
        pairs::derive,
    )
}

#[proc_macro_derive(WorthSettledRow, attributes(worth))]
pub fn worth_settled_row(input: TokenStream) -> TokenStream {
    declared_assoc(
        input,
        "Settled",
        "WorthSettledRow",
        "SETTLED",
        settled_row::derive,
    )
}

#[proc_macro_derive(WorthAbilities, attributes(worth))]
pub fn worth_abilities(input: TokenStream) -> TokenStream {
    declared_assoc(
        input,
        "AbilitySet",
        "WorthAbilities",
        "ABILITIES",
        abilities::derive,
    )
}

#[proc_macro_derive(WorthBranch, attributes(worth))]
pub fn worth_branch(input: TokenStream) -> TokenStream {
    declared_assoc(input, "Branch", "WorthBranch", "RULE", branch::derive)
}

#[proc_macro_derive(WorthNamingScheme, attributes(worth))]
pub fn worth_naming_scheme(input: TokenStream) -> TokenStream {
    declared_assoc(
        input,
        "Naming",
        "WorthNamingScheme",
        "SCHEME",
        scheme::derive,
    )
}

#[proc_macro_derive(WorthObservedChannel, attributes(worth))]
pub fn worth_observed_channel(input: TokenStream) -> TokenStream {
    declared_of(input, "Observed", "ObservedChannelDecl", observed::derive)
}

#[proc_macro_derive(WorthBoundRule, attributes(worth))]
pub fn worth_bound_rule(input: TokenStream) -> TokenStream {
    declared_of(input, "Rule", "RuleDecl", rules::derive_bound_rule)
}

#[proc_macro_derive(WorthBoundInvariant, attributes(worth))]
pub fn worth_bound_invariant(input: TokenStream) -> TokenStream {
    declared_of(input, "Rule", "RuleDecl", effect::derive_bound_invariant)
}

#[proc_macro_derive(WorthEffect, attributes(worth))]
pub fn worth_effect(input: TokenStream) -> TokenStream {
    declared_of(input, "Effect", "EffectDecl", effect::derive_effect)
}

#[proc_macro_derive(WorthShared, attributes(worth))]
pub fn worth_shared(input: TokenStream) -> TokenStream {
    entry::declared(
        input,
        quote!(Binding),
        quote!(::worth_query_decl::__macro::ProgramEntry::None),
        effect::derive_shared,
    )
}

#[proc_macro_derive(WorthPolicy, attributes(worth))]
pub fn worth_policy(input: TokenStream) -> TokenStream {
    declared_assoc(
        input,
        "Policy",
        "WorthBranchPolicy",
        "POLICY",
        rules::derive_policy,
    )
}

#[proc_macro_derive(WorthFold, attributes(worth))]
pub fn worth_fold(input: TokenStream) -> TokenStream {
    declared_with(
        input,
        quote!(Fold),
        quote!(::worth_query_decl::__macro::ProgramEntry::Fold(
            <Self as ::worth_query_decl::lowering::WorthFold>::FOLD
        )),
        quote! { fn register_fold<V: ::worth_query_decl::lowering::FoldRegistry>(r: &mut V) { r.register::<Self>(); } },
        fold::derive,
    )
}

#[proc_macro_derive(WorthReduction, attributes(worth))]
pub fn worth_reduction(input: TokenStream) -> TokenStream {
    declared_with(
        input,
        quote!(Reduction),
        quote!(::worth_query_decl::__macro::ProgramEntry::Reduction(
            ::worth_query_decl::lowering::ReductionDecl::of::<Self>()
        )),
        quote! { fn register_reduction<V: ::worth_query_decl::lowering::ReductionRegistry>(r: &mut V) { r.register::<Self>(); } },
        reduction::derive,
    )
}

#[proc_macro_derive(WorthApprovalCase, attributes(worth))]
pub fn worth_approval_case(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let ident = input.ident.clone();
    emit(producer::approval(input).map(|tokens| {
        quote! {
            #tokens
            impl ::worth_query_decl::__macro::CaseBinding for #ident {
                type Binding = ::worth_query_decl::__macro::ManualBound;
            }
        }
    }))
}

#[proc_macro]
pub fn worth_part(input: TokenStream) -> TokenStream {
    emit(program::expand(input, program::Kind::Part))
}

#[proc_macro]
pub fn worth_program(input: TokenStream) -> TokenStream {
    emit(program::expand(input, program::Kind::Whole))
}

#[proc_macro_attribute]
pub fn rule(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(rules::attr_rule(attr, item))
}

#[proc_macro_attribute]
pub fn invariant(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(rules::attr_invariant(attr, item))
}

#[proc_macro_attribute]
pub fn gate(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(rules::attr_gate(attr, item))
}

#[proc_macro_attribute]
pub fn host_action(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(host_attrs::action(attr, item))
}

#[proc_macro_attribute]
pub fn host_transition(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(host_attrs::transition(attr, item))
}

#[proc_macro_attribute]
pub fn host_producer(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(host_attrs::producer(attr, item))
}

#[proc_macro_attribute]
pub fn host_question(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(host_attrs::recipe(attr, item))
}

#[proc_macro_attribute]
pub fn host_approval_case(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(host_attrs::approval_case(attr, item))
}

#[proc_macro_attribute]
pub fn host_admit(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(host_attrs::admit(attr, item))
}

#[proc_macro_attribute]
pub fn part(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(native::part(attr, item))
}

#[proc_macro_attribute]
pub fn role(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(native::role(attr, item))
}

#[proc_macro_attribute]
pub fn read(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(native::read(attr, item))
}

#[proc_macro_attribute]
pub fn entity(attr: TokenStream, item: TokenStream) -> TokenStream {
    emit(declarations::declare(attr, item, None, native::entity))
}
#[proc_macro_attribute]
pub fn relation(attr: TokenStream, item: TokenStream) -> TokenStream {
    let (args, row) = (
        proc_macro2::TokenStream::from(attr),
        proc_macro2::TokenStream::from(item),
    );
    quote::quote!(#[derive(::worth_query_decl::WorthRelation)] #[worth(#args)] #row).into()
}

/// Describe a serialized HTTP action result by its concrete field types.
#[proc_macro_derive(WorthOutput, attributes(worth))]
pub fn worth_output(input: TokenStream) -> TokenStream {
    plain(input, |input| {
        let fields = fields::record_fields(&input, "action result")?;
        let ident = &input.ident;
        let declarations = fields
            .into_iter()
            .map(|mut field| {
                let ty = &field.ty;
                let name = fields::persisted(&field.ident);
                let wire = fields::wire(&mut field.attrs)?;
                field.attrs.finish("wire")?;
                let inner = fields::option_inner(ty);
                let nullable = inner.is_some();
                let scalar = inner.unwrap_or(ty);
                let field = if matches!(scalar, syn::Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "String")) {
                    quote::quote!(::worth_http::OutputField::text(#name, #nullable))
                } else {
                    quote::quote!(::worth_http::OutputField::of::<#scalar>(#name, #nullable))
                };
                Ok(quote::quote!(#field #wire))
            })
            .collect::<syn::Result<Vec<_>>>()?;
        Ok(quote::quote! {
            impl ::worth_http::WireOutput for #ident {
                const FIELDS:&'static [::worth_http::OutputField]=&[#(#declarations),*];
            }
        })
    })
}
