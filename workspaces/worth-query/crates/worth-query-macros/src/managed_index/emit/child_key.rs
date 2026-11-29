//! A child key follows the provider's typed to-one query selector.
use proc_macro2::TokenStream;
use quote::quote;
use syn::Expr;

pub(super) fn key(expression: &Expr, facade: &TokenStream) -> TokenStream {
    match expression {
        Expr::Call(call)
            if super::bare_ident(&call.func).is_some_and(|name| name == "child_key") =>
        {
            if call.args.len() != 2 {
                return syn::Error::new_spanned(
                    call,
                    "child_key expects a to-one relation and a key",
                )
                .into_compile_error();
            }
            let relation = &call.args[0];
            let nested = key(&call.args[1], facade);
            quote!(#facade::WorthQueryOrderedChildKey::new(#relation, #nested))
        }
        Expr::Tuple(tuple) => {
            let keys = tuple.elems.iter().map(|part| key(part, facade));
            quote!((#(#keys,)*))
        }
        _ => quote!(#expression),
    }
}
