//! An audit definition uses the exact ordinary query binding and a distinct history identity.
use super::emit::identity;
use super::grammar::QueryDeclaration;
use crate::{facade_paths::declaration, grammar::Header};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::DeriveInput;

pub(super) fn marker(input: &DeriveInput, spec: &QueryDeclaration) -> Option<TokenStream> {
    if !spec.audit_history {
        return None;
    }
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (schema, subject, query) = (&spec.schema, &spec.binding, &spec.query);
    let history = format_ident!("{query}History");
    let marker = header.companion(&history);
    let decl = declaration();
    let portable = quote!(#decl::portable_identity::WorthQueryPortableType);
    let audit = identity(spec, "history");
    Some(quote! {
        #marker

        impl #parameters #portable for #history #arguments #constraints {
            const PORTABLE_TYPE_NAME: &'static str = #audit;
        }

        impl #parameters #decl::application_query::ApplicationHistoryQueryBinding<#schema>
            for #history #arguments #constraints
        {
            type SubjectRead = #subject #arguments;
            const IDENTITY: &'static str = #audit;
        }
    })
}
