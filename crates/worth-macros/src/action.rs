//! `#[derive(WorthAction)]`: a typed write and the rows it may touch.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Result};

use crate::ability_expr::{ability, domain_id};
use crate::attr::{Attrs, Value};
use crate::fields::{emit_row, named_fields};

const KEYS: &str =
    "name, version, basis, reads(..), writes(..), writes_from(..), effect, fresh_auth(..), requires, quorum, approves, branch_quorum, bypassable_by";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let mut fields = named_fields(&input, "action")?;
    let name = attrs.name("acme.open_account")?;
    let version = attrs.version()?;
    let basis = match attrs.take("basis")? {
        None => quote!(::worth_query_decl::lowering::Latest),
        Some(entry) => match entry.word()?.as_str() {
            "latest" => quote!(::worth_query_decl::lowering::Latest),
            "reviewed" => quote!(::worth_query_decl::lowering::Reviewed),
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
    let reads = attrs.optional_names("reads")?;
    let mut posture = TokenStream::new();
    if let Some(entry) = attrs.take("effect")? {
        match entry.word()?.as_str() {
            "pure" => {}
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
    let mut subject = quote!(::worth_query_decl::EntityId);
    let mut host_binding = quote!(::worth_query_decl::__macro::ManualBound);
    if let Some(entry) = attrs.take("quorum")? {
        let quorum = entry.path()?;
        let producer = attrs.required("approves", "an entity quorum")?;
        let case = producer.path()?;
        posture.extend(quote!(.quorum::<#case>(#quorum)));
        subject = quote!(::worth_query_decl::EntityRef<<#case as ::worth_query_decl::lowering::WorthApprovalCase>::Subject>);
        host_binding = quote!(<#case as ::worth_query_decl::__macro::CaseBinding>::Binding);
        binding.extend(quote! {
            impl ::worth_query_decl::lowering::Approves for #ident {
                type Case = #case;
            }
        });
    } else if let Some(entry) = attrs.take("approves")? {
        return Err(Error::new(entry.span(), "approves requires quorum"));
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
    attrs.finish(KEYS)?;
    let is_empty = fields.is_empty();
    let row = emit_row(ident, &name, version, &mut fields, false)?;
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
    let (targets, whole_rows, write_impls) = written(ident, &writes)?;
    let read_impls = read(ident, &reads, &writes)?;
    let writes = composed_writes(&targets, &whole_rows, &sources);
    Ok(quote! {
        #(impl ::worth_query_decl::lowering::Composes<#sources> for #ident {})*
        #row
        #binding
        impl ::worth_query_decl::lowering::WorthAction for #ident {
            type Basis = #basis;
            type Subject = #subject;
            const ACTION: ::worth_query_decl::lowering::ActionDecl = ::worth_query_decl::lowering::ActionDecl::new(
                <Self as ::worth_query_decl::lowering::WorthRow>::ROW_NAME,
                <Self as ::worth_query_decl::lowering::WorthRow>::VERSION,
            )
            .fields(<Self as ::worth_query_decl::lowering::WorthRow>::FIELDS)
            .writes(#writes)
            #posture;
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
        #[allow(dead_code)]
        impl #ident {
            /// Canonical 32-byte digest of this action's name and typed input slots.
            pub fn request_digest(self) -> ::core::result::Result<[u8; 32], ::worth_query_decl::Error> {
                let slots = <Self as ::worth_query_decl::lowering::WorthRow>::into_slots(self)?;
                let encoded = ::worth_query_decl::lowering::encode_column(&slots)?;
                ::core::result::Result::Ok(
                    ::worth_query_decl::lowering::Derivation::application(
                        <Self as ::worth_query_decl::lowering::WorthAction>::ACTION.name(),
                    )
                    .framed(encoded.as_bytes())
                    .finish(),
                )
            }
        }
        #write_impls
        #read_impls
    })
}

fn composed_writes(
    targets: &[TokenStream],
    whole_rows: &[syn::Path],
    sources: &[syn::Path],
) -> TokenStream {
    if sources.is_empty() && whole_rows.is_empty() {
        quote!(&[#(#targets),*])
    } else {
        // Flatten direct writes, inline FK writes of written entities, and
        // composed source actions at const evaluation.
        quote!({
            const DIRECT: &[::worth_query_decl::lowering::ActionWrite] = &[#(#targets),*];
            const SETS: &[&[::worth_query_decl::lowering::ActionWrite]] = &[
                DIRECT,
                #(<#sources as ::worth_query_decl::lowering::WorthAction>::ACTION.written()),*
            ];
            const INLINE_SETS: &[&[&'static str]] = &[
                #(<#whole_rows as ::worth_query_decl::lowering::WorthRow>::INLINE_WRITES),*
            ];
            const COUNT: usize = DIRECT.len()
                #(+ <#whole_rows as ::worth_query_decl::lowering::WorthRow>::INLINE_WRITES.len())*
                #(+ <#sources as ::worth_query_decl::lowering::WorthAction>::ACTION.written().len())*;
            const ALL: [::worth_query_decl::lowering::ActionWrite; COUNT] = {
                let mut out = [::worth_query_decl::lowering::ActionWrite::Row(""); COUNT];
                let mut rest: &mut [_] = &mut out;
                let mut sets = SETS;
                while let [source, tail @ ..] = sets {
                    let (slots, tail_slots) = rest.split_at_mut(source.len());
                    slots.copy_from_slice(source);
                    rest = tail_slots;
                    sets = tail;
                }
                let mut inlines = INLINE_SETS;
                while let [names, tail @ ..] = inlines {
                    let mut n = *names;
                    while let [name, rest_names @ ..] = n {
                        if let [slot, tail_slots @ ..] = rest {
                            *slot = ::worth_query_decl::lowering::ActionWrite::Row(*name);
                            rest = tail_slots;
                        }
                        n = rest_names;
                    }
                    inlines = tail;
                }
                out
            };
            &ALL
        })
    }
}

/// The targets `writes(..)` names, and the write impls: `Writes<Row>` and every
/// field for a whole row, `WritesField<Entity, F>` alone for a field
/// (`Entity::FIELD`). A row named both ways, or twice whole, is refused.
fn written(
    action: &syn::Ident,
    writes: &[syn::Path],
) -> Result<(Vec<TokenStream>, Vec<syn::Path>, TokenStream)> {
    let key = |path: &syn::Path| quote!(#path).to_string();
    let mut targets = Vec::new();
    let mut whole_rows = Vec::new();
    let mut rows = std::collections::BTreeMap::new();
    let mut impls = TokenStream::new();
    for path in writes {
        let field = path.segments.len() > 1
            && path.segments.last().is_some_and(|last| {
                let name = last.ident.to_string();
                name.chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            });
        let mut row = path.clone();
        if field {
            row.segments.pop();
            row.segments.pop_punct();
            targets.push(quote!(::worth_query_decl::lowering::ActionWrite::Field(#path.id())));
            impls.extend(quote! {
                impl ::worth_query_decl::lowering::WritesField<#row, { #path.position() }> for #action {}
            });
        } else {
            whole_rows.push(row.clone());
            targets.push(quote!(::worth_query_decl::lowering::ActionWrite::Row(
                <#row as ::worth_query_decl::lowering::WorthRow>::ROW_NAME
            )));
            impls.extend(quote! {
                impl ::worth_query_decl::lowering::Reads<#row> for #action {}
                impl ::worth_query_decl::lowering::Writes<#row> for #action {}
                impl<const F: u16> ::worth_query_decl::lowering::WritesField<#row, F> for #action {}
            });
        }
        if let Some(previous_field) = rows.insert(key(&row), field) {
            if previous_field != field {
                return Err(Error::new_spanned(
                    row,
                    "a row is written whole (`Entity`) or field by field (`Entity::FIELD`), not both",
                ));
            }
            if !field {
                return Err(Error::new_spanned(
                    path,
                    "this row is already written whole",
                ));
            }
        }
    }
    Ok((targets, whole_rows, impls))
}

/// The impls of `reads(..)`: each names a record the action reads and does
/// not write, since `writes(..)` declares the read too.
fn read(action: &syn::Ident, reads: &[syn::Path], writes: &[syn::Path]) -> Result<TokenStream> {
    let key = |path: &syn::Path| quote!(#path).to_string();
    let mut named: std::collections::BTreeSet<_> = writes.iter().map(key).collect();
    let mut impls = TokenStream::new();
    for path in reads {
        if !named.insert(key(path)) {
            return Err(Error::new_spanned(
                path,
                "this record is already declared; `writes(..)` declares the read too",
            ));
        }
        impls.extend(quote! {
            impl ::worth_query_decl::lowering::Reads<#path> for #action
            where
                #path: ::worth_query_decl::lowering::WorthRecord,
            {
            }
        });
    }
    Ok(impls)
}

/// `fresh_auth(max_age_secs = 300, single_use)`: the step-up policy every
/// run must satisfy.
fn fresh_auth(entry: &crate::attr::Entry) -> Result<TokenStream> {
    let entries = entry.list("fresh_auth(max_age_secs = 300, single_use)")?;
    let mut max_age = None;
    let mut single_use = TokenStream::new();
    let mut seen = Vec::new();
    for inner in entries {
        let key = inner.key();
        if seen.contains(&key) {
            return Err(Error::new(
                inner.span(),
                format!("`{key}` is given twice in `fresh_auth(..)`"),
            ));
        }
        seen.push(key);
        match (inner.key().as_str(), &inner.value) {
            ("max_age_secs", _) => {
                let seconds: u64 = inner.int()?;
                let micros = seconds.checked_mul(1_000_000).filter(|&micros| micros > 0).ok_or_else(|| {
                    Error::new(inner.span(), "max_age_secs is a positive number of seconds that fits in microseconds")
                })?;
                max_age = Some(micros);
            }
            ("single_use", Value::Flag) => single_use = quote!(.single_use()),
            _ => {
                return Err(Error::new(
                    inner.span(),
                    "fresh_auth accepts `max_age_secs = N` and `single_use`",
                ))
            }
        }
    }
    let micros = max_age.ok_or_else(|| {
        Error::new(
            entry.span(),
            "a step-up states how fresh the authentication must be: add `max_age_secs = N`",
        )
    })?;
    Ok(quote!(.fresh_auth(::worth_query_decl::AuthChallengePolicy::new(#micros) #single_use)))
}
