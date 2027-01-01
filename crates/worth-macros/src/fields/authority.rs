//! Per-field write authority (`written_by(...)` and `initial = expr`).

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::{Error, Ident, Result, Type};

use crate::attr::Attrs;

pub(super) struct FieldAuthority {
    pub(super) decl_calls: TokenStream,
    pub(super) writable_impls: TokenStream,
}

pub(super) fn emit(
    ty: &Ident,
    field_ty: &Type,
    declared: &Ident,
    attrs: &mut Attrs,
    can_write: bool,
    allow_authority: bool,
) -> Result<FieldAuthority> {
    let writers = attrs
        .take("written_by")?
        .map(|entry| entry.names())
        .transpose()?
        .unwrap_or_default();
    let initial = attrs.take("initial")?;
    if (!writers.is_empty() || initial.is_some()) && (!can_write || !allow_authority) {
        let span = initial.as_ref().map_or_else(|| attrs.span(), |e| e.span());
        return Err(Error::new(
            span,
            "`written_by` and `initial` apply only to writable fields on branch entities and relations (not derived, standing, settled, record, home entity, or action input fields)",
        ));
    }
    let diagnostic = if initial.is_some() && writers.is_empty() {
        let span = initial.as_ref().map_or_else(|| attrs.span(), |e| e.span());
        Error::new(
            span,
            format!("`{declared}` has an initial value but no writer. Add `written_by(Action)` or remove `initial`"),
        )
        .into_compile_error()
    } else {
        TokenStream::new()
    };
    let mut decl_calls = TokenStream::new();
    if !writers.is_empty() {
        decl_calls.extend(quote! {
            .written_by(&[#(<#writers as ::worth_query_decl::lowering::WorthRow>::ROW_NAME),*])
        });
    }
    if let Some(entry) = initial {
        let expr = entry.expr()?;
        let span = entry.span();
        if matches!(expr,syn::Expr::Path(p) if p.path.is_ident("actor")) {
            decl_calls.extend(quote_spanned! {span=> .initial_actor() });
        } else {
            decl_calls.extend(quote_spanned! {span=>
            .initial(|| <#field_ty as ::worth_query_decl::lowering::FieldType>::write_slot(#expr))
        });
        }
    }
    let authored=can_write.then(||quote_spanned!(declared.span()=>#[diagnostic::do_not_recommend] impl ::worth_query_decl::lowering::AuthoredField<#declared> for #ty{}));
    let writers_impl = if writers.is_empty() {
        quote!(#[diagnostic::do_not_recommend] impl<__WorthAction: ?::core::marker::Sized> ::worth_query_decl::lowering::FieldWriter<#declared, __WorthAction> for #ty {})
    } else {
        let names = writers
            .iter()
            .map(|path| quote!(#path).to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let message =
            format!("`{{W}}` cannot change `{declared}`. Use its declared writer: {names}");
        quote! {
            const _: () = {
                #[diagnostic::on_unimplemented(message=#message)]
                trait DeclaredWriter<W> {}
                #(#[diagnostic::do_not_recommend] impl DeclaredWriter<#writers> for () where #writers: ::worth_query_decl::lowering::WorthAction {})*
                #[diagnostic::do_not_recommend] impl DeclaredWriter<::worth_query_decl::lowering::Transition> for () {}
                impl<W> ::worth_query_decl::lowering::FieldWriter<#declared,W> for #ty where (): DeclaredWriter<W> {}
            };
        }
    };
    Ok(FieldAuthority {
        decl_calls,
        writable_impls: quote!(#diagnostic #authored #writers_impl),
    })
}

pub(crate) fn option_inner(ty: &syn::Type) -> Option<&syn::Type> {
    let syn::Type::Path(path) = ty else {
        return None;
    };
    let last = path.path.segments.last()?;
    if last.ident != "Option" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    match args.args.first() {
        Some(syn::GenericArgument::Type(inner)) if args.args.len() == 1 => Some(inner),
        _ => None,
    }
}

pub(super) fn inline_writes_const(fields: &[crate::fields::Field]) -> TokenStream {
    let inline_writes: Vec<TokenStream> = fields
        .iter()
        .filter_map(|field| {
            field
                .fk_link
                .as_ref()
                .map(|rel| quote!(<#rel as ::worth_query_decl::lowering::WorthRow>::ROW_NAME))
        })
        .collect();
    if inline_writes.is_empty() {
        TokenStream::new()
    } else {
        quote!(const INLINE_WRITES: &'static [&'static str] = &[#(#inline_writes),*];)
    }
}
