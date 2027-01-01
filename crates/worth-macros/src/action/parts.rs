//! Helpers for `#[derive(WorthAction)]`: subject resolution, probes, write/read
//! capability generation, and `fresh_auth` parsing.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::{Error, Ident, Path, Result};

use crate::attr::{Entry, Value};
use crate::fields::Field;
use crate::reads::Permissions;

pub(super) fn resolve_subject(
    entry: Option<Entry>,
    case: Option<&Path>,
    fields: &[Field],
    span: Span,
) -> Result<(TokenStream, TokenStream)> {
    match (entry, case) {
        (Some(e), Some(case_path)) => {
            let name = e.word()?;
            let field = fields.iter().find(|f| f.ident == name).ok_or_else(|| {
                Error::new(
                    e.span(),
                    format!("`subject = {name}` does not match any field on this action"),
                )
            })?;
            let ident = &field.ident;
            Ok((
                quote!(::worth_query_decl::EntityRef<<#case_path as ::worth_query_decl::lowering::WorthApprovalCase>::Subject>),
                quote!({ let _ = actor; self.#ident }),
            ))
        }
        (None, Some(_)) => Err(Error::new(
            span,
            "an action with `quorum` + `approves` must name its subject field: add `subject = <field>`",
        )),
        (Some(e), None) => {
            let name = e.word()?;
            if let Some(field) = fields.iter().find(|f| f.ident == name) {
                let ident = &field.ident;
                let ty = &field.ty;
                Ok((quote!(#ty), quote!({ let _ = actor; self.#ident })))
            } else if name == "actor" {
                Ok((quote!(::worth_query_decl::EntityId), quote!(actor)))
            } else {
                Err(Error::new(
                    e.span(),
                    format!("`subject = {name}` does not match any field on this action"),
                ))
            }
        }
        (None, None) => Ok((quote!(::worth_query_decl::EntityId), quote!(actor))),
    }
}

pub(super) fn emit_probes(action: &Ident, probes: &[Path]) -> Result<TokenStream> {
    if probes.is_empty() {
        return Ok(TokenStream::new());
    }
    let mut perms = Permissions::default();
    for idx in probes {
        perms.push(
            quote!(#idx, 5),
            quote!(::worth_query_decl::lowering::Read::Probes(
                &<#idx as ::worth_query_decl::lowering::WorthIndex>::INDEX
            )),
        );
    }
    perms.emit(action)
}

pub(super) fn composed_writes(
    targets: &[TokenStream],
    whole_rows: &[Path],
    sources: &[Path],
) -> TokenStream {
    if sources.is_empty() && whole_rows.is_empty() {
        quote!(&[#(#targets),*])
    } else {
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

pub(super) struct Written {
    pub(super) targets: Vec<TokenStream>,
    pub(super) whole_rows: Vec<Path>,
    pub(super) row_keys: BTreeSet<String>,
    pub(super) impls: TokenStream,
}

/// The targets `writes(..)` names, and the write impls: `Writes<Row>` and every
/// field for a whole row, `WritesField<Entity, F>` alone for a field
/// (`Entity::FIELD`). Both grant `Reads<Row>`. A row named both ways, or twice
/// whole, is refused.
pub(super) fn written(action: &Ident, writes: &[Path]) -> Result<Written> {
    let key = |path: &Path| quote!(#path).to_string();
    let mut targets = Vec::new();
    let mut whole_rows = Vec::new();
    let mut rows = BTreeMap::new();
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
            let marker = crate::fields::marker(path);
            row.segments.pop();
            row.segments.pop_punct();
            targets.push(quote!(::worth_query_decl::lowering::ActionWrite::Field(#path.id())));
            impls.extend(quote! {
                #[diagnostic::do_not_recommend] impl ::worth_query_decl::lowering::WritesField<#row, #marker> for #action {}
            });
        } else {
            whole_rows.push(row.clone());
            targets.push(quote!(::worth_query_decl::lowering::ActionWrite::Row(
                <#row as ::worth_query_decl::lowering::WorthRow>::ROW_NAME
            )));
            impls.extend(quote! {
                impl ::worth_query_decl::lowering::Writes<#row> for #action {}
                #[diagnostic::do_not_recommend] impl<F> ::worth_query_decl::lowering::WritesField<#row, F> for #action {}
            });
        }
        match rows.insert(key(&row), field) {
            None => {
                impls.extend(quote! {
                    impl ::worth_query_decl::lowering::Reads<#row> for #action {}
                });
            }
            Some(previous_field) => {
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
    }
    Ok(Written {
        targets,
        whole_rows,
        row_keys: rows.into_keys().collect(),
        impls,
    })
}

/// The impls of `reads(..)`: each names a row (entity, record, or relation)
/// the action reads and does not write, since `writes(..)` declares the read too.
pub(super) fn read(
    action: &Ident,
    reads: &[Path],
    written_rows: &BTreeSet<String>,
) -> Result<TokenStream> {
    let key = |path: &Path| quote!(#path).to_string();
    let mut named = written_rows.clone();
    let mut impls = TokenStream::new();
    for path in reads {
        if !named.insert(key(path)) {
            return Err(Error::new_spanned(
                path,
                "this row is already declared; `writes(..)` declares the read too",
            ));
        }
        impls.extend(quote! {
            impl ::worth_query_decl::lowering::Reads<#path> for #action
            where
                #path: ::worth_query_decl::lowering::ReadableTarget,
            {
            }
        });
    }
    Ok(impls)
}

/// `fresh_auth(max_age_secs = 300, single_use)`: the step-up policy every
/// run must satisfy.
pub(super) fn fresh_auth(entry: &Entry) -> Result<TokenStream> {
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
