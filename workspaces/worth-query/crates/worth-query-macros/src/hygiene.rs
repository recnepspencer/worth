//! Fresh generated identifiers that avoid identifiers in interpolated caller tokens.
use proc_macro2::{Span, TokenStream, TokenTree};
use std::collections::BTreeSet;
use syn::Ident;

pub(crate) fn collect_stream_idents(stream: TokenStream, out: &mut BTreeSet<String>) {
    for tree in stream {
        match tree {
            TokenTree::Ident(ident) => {
                let text = ident.to_string();
                let normalized = text.strip_prefix("r#").unwrap_or(&text);
                out.insert(normalized.to_owned());
            }
            TokenTree::Group(group) => collect_stream_idents(group.stream(), out),
            TokenTree::Punct(_) | TokenTree::Literal(_) => {}
        }
    }
}

pub(crate) fn fresh_ident(base: &str, span: Span, used: &mut BTreeSet<String>) -> Ident {
    if used.insert(base.to_owned()) {
        return Ident::new(base, span);
    }
    let mut suffix = 1usize;
    loop {
        let candidate = format!("{base}_{suffix}");
        if used.insert(candidate.clone()) {
            return Ident::new(&candidate, span);
        }
        suffix += 1;
    }
}
