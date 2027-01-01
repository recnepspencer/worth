//! `#[derive(WorthAction)]`: a typed write and the rows it may touch.

mod parts;

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::ability_expr::{ability, domain_id};
use crate::attr::Attrs;
use crate::fields::{emit_row, named_fields, RowMode};
use parts::{composed_writes, emit_probes, fresh_auth, resolve_subject, written};

const KEYS: &str =
    "name, version, basis, subject, probes(..), writes(..), writes_from(..), effect, fresh_auth(..), requires, quorum(RULE, reviewing = some_read), branch_quorum, bypassable_by";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    derive_action(input, TokenStream::new(), false)
}

pub(crate) fn derive_action(
    input: DeriveInput,
    edit: TokenStream,
    once_per: bool,
) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let mut fields = named_fields(&input, "action")?;
    let name = attrs.name("acme.open_account")?;
    let version = attrs.version()?;
    let admission = if once_per {
        quote!(::worth_query_decl::lowering::OncePer)
    } else if attrs.has("fresh_auth") {
        quote!(::worth_query_decl::lowering::FreshAuthentication)
    } else if attrs.has("quorum") || attrs.has("branch_quorum") {
        quote!(::worth_query_decl::lowering::QuorumApproval)
    } else if attrs.has("basis") && attrs.get("basis")?.word()? != "latest" {
        quote!(::worth_query_decl::lowering::HeadReview)
    } else {
        quote!(())
    };
    let mut posture = TokenStream::new();
    let basis = match attrs.take("basis")? {
        None => quote!(::worth_query_decl::lowering::Latest),
        Some(entry) => match entry.word()?.as_str() {
            "latest" => quote!(::worth_query_decl::lowering::Latest),
            "reviewed" => {
                for key in ["quorum", "branch_quorum"] {
                    if attrs.has(key) {
                        return Err(Error::new(
                            attrs.get(key)?.span(),
                            format!("reviewed actions cannot declare `{key}`; quorum requires the latest basis"),
                        ));
                    }
                }
                posture.extend(quote!(.reviewed()));
                quote!(::worth_query_decl::lowering::Reviewed)
            }
            _ => return Err(Error::new(entry.span(), "basis is `latest` or `reviewed`")),
        },
    };
    let sources = attrs
        .take("writes_from")?
        .map(|entry| entry.names())
        .transpose()?
        .unwrap_or_default();
    let writes = match attrs.take("writes")? {
        Some(entry) => entry.names()?,
        None if !sources.is_empty() => Vec::new(),
        None => {
            return Err(Error::new(
                attrs.span(),
                "an action declares the rows it may write: add `writes(Entity, ...)`; each written row is authorized by the program's BranchAuthorization",
            ))
        }
    };
    let probes = attrs.optional_names("probes")?;
    let subject_entry = attrs.take("subject")?;
    let mut pure = false;
    if let Some(entry) = attrs.take("effect")? {
        match entry.word()?.as_str() {
            "pure" => pure=true,
            "external" => posture.extend(quote!(.external_effect())),
            _ => {
                return Err(Error::new(
                    entry.span(),
                    "effect is `pure` (only writes rows) or `external` (sends something outside the home, so it is refused on speculative refs)",
                ))
            }
        }
    }
    if let Some(entry) = attrs.take("fresh_auth")? {
        posture.extend(fresh_auth(&entry)?);
    }
    if let Some(entry) = attrs.take("requires")? {
        let required = ability(entry.path()?)?;
        posture.extend(quote!(.requires(#required)));
    }
    let ident = &input.ident;
    let mut binding = TokenStream::new();
    if once_per {
        posture.extend(quote!(.once_per()));
    }
    binding.extend(quote!(impl ::worth_query_decl::lowering::BatchPolicy for #ident {type Admission=#admission;}));
    let mut case_path: Option<syn::Path> = None;
    if let Some(entry) = attrs.take("quorum")? {
        let shape = "quorum(RULE, reviewing = some_read)";
        let [rule, review, extra @ ..] = entry.list(shape)? else {
            return Err(Error::new(entry.span(), shape));
        };
        if !matches!(rule.value, crate::attr::Value::Flag) || !review.path.is_ident("reviewing") {
            return Err(Error::new(entry.span(), shape));
        }
        let quorum = &rule.path;
        let mut case = review.path()?.clone();
        let last = case
            .segments
            .last_mut()
            .ok_or_else(|| Error::new(review.span(), shape))?;
        last.ident = crate::fields::snake_to_pascal(&last.ident);
        let subject = subject_entry
            .as_ref()
            .ok_or_else(|| Error::new(entry.span(), "a quorum requires subject = field"))?
            .path()?;
        let args = match extra {
            [] => Vec::new(),
            [args] if args.path.is_ident("inputs") => args.names()?,
            _ => return Err(Error::new(entry.span(), shape)),
        };
        posture.extend(quote!(.quorum::<#case>(#quorum,Self::Subject::TARGET)));
        binding.extend(quote! {
            impl ::worth_query_decl::lowering::Approves for #ident {
                type Review = #case;
                fn reviewing(&self)->#case {#case{#subject:self.#subject,#(#args:self.#args.clone()),*}}
            }
        });
        case_path = Some(case);
    } else if let Some(entry) = attrs.take("branch_quorum")? {
        let quorum = entry.path()?;
        posture.extend(quote!(.branch_quorum(#quorum)));
    } else if let Some(entry) = attrs.take("bypassable_by")? {
        return Err(Error::new(
            entry.span(),
            "bypassable_by requires quorum. Declare a quorum or remove bypassable_by.",
        ));
    }
    if let Some(entry) = attrs.take("bypassable_by")? {
        let bypass = domain_id(entry.path()?)?;
        posture.extend(quote!(.bypassable_by(#bypass)));
    }
    let (subject_ty, subject_body) =
        resolve_subject(subject_entry, case_path.as_ref(), &fields, attrs.span())?;
    let host_binding = if case_path.is_some() {
        quote!(::worth_query_decl::__macro::ReviewBound)
    } else {
        quote!(::worth_query_decl::__macro::ManualBound)
    };
    attrs.finish(KEYS)?;
    let is_empty = fields.is_empty();
    let row = emit_row(&input, &name, version, &mut fields, RowMode::Action)?;
    let empty_impl = if is_empty {
        quote! {
            impl ::worth_query_decl::__macro::__EmptyAction for #ident {}
            impl ::worth_query_decl::WorthEmptyAction for #ident {
                fn empty() -> Self {
                    Self {}
                }
            }
        }
    } else {
        TokenStream::new()
    };
    let written_out = written(ident, &writes)?;
    let probe_impls = emit_probes(ident, &probes)?;
    let writes_const = composed_writes(&written_out.targets, &written_out.whole_rows, &sources);
    let composed_const = if sources.is_empty() {
        TokenStream::new()
    } else {
        quote!(.composed(&[#(<#sources as ::worth_query_decl::lowering::WorthAction>::ACTION),*]))
    };
    let rows = &written_out.whole_rows;
    let infer = quote!(false #(|| <#rows as ::worth_query_decl::lowering::WorthRow>::DISPATCHES_JOB)* #(|| <#sources as ::worth_query_decl::lowering::WorthAction>::ACTION.is_external())*);
    let validate=pure.then(||quote!{
        const _: () = assert!(!(#infer),concat!("action `",stringify!(#ident),"` dispatches external work through writes(",stringify!(#(#writes),*),"). Remove `effect = pure`."));
    });
    let write_impls = written_out.impls;
    Ok(quote! {
        #validate
        #(impl ::worth_query_decl::lowering::Composes<#sources> for #ident {})*
        #row
        #binding
        impl ::worth_query_decl::lowering::WorthAction for #ident {
            type Basis = #basis;
            type Subject = #subject_ty;
            const ACTION: ::worth_query_decl::lowering::ActionDecl = {let action= ::worth_query_decl::lowering::ActionDecl::new(
                <Self as ::worth_query_decl::lowering::WorthRow>::ROW_NAME,
                <Self as ::worth_query_decl::lowering::WorthRow>::VERSION,
            )
            .fields(<Self as ::worth_query_decl::lowering::WorthRow>::FIELDS)
            .writes(#writes_const) #edit
            #composed_const
            #posture; if #infer {action.external_effect()}else{action}};

            fn subject(&self, actor: ::worth_query_decl::EntityId) -> Self::Subject {
                #subject_body
            }
        }
        #empty_impl
        impl ::worth_query_decl::__macro::WorthDeclaration for #ident {
            type Kind = ::worth_query_decl::lowering::Action;
            type Binding = #host_binding;
            const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
                ::worth_query_decl::__macro::ProgramEntry::Action(
                    <Self as ::worth_query_decl::lowering::WorthAction>::ACTION
                );
        }
        #write_impls
        #probe_impls
    })
}
