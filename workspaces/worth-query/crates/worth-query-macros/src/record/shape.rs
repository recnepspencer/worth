//! Shape construction follows the bounded leaf arity of the declaration builder.
use super::grammar::RecordDeclaration;
use crate::facade_paths::fragment;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::Ident;

const FIELD_GROUP_ARITY: usize = 16;

pub(super) fn shape(row: &TokenStream, binder: &Ident, record: &RecordDeclaration) -> TokenStream {
    let frag = fragment();
    let mut groups = record.columns.chunks(FIELD_GROUP_ARITY).map(|group| {
        let fields = group.iter().enumerate().map(|(index, column)| {
            let (member, name) = (&column.member, &column.column);
            let read = quote_spanned!(member.span()=>
                #name, |#binder: &#row| ::core::clone::Clone::clone(&#binder.#member)
            );
            let start = if index == 0 {
                quote!(#frag::field(#read))
            } else {
                quote!(.and(#read))
            };
            let equality = column.equality.then(|| quote!(.equality_queryable(true)));
            let read_only = column.read_only.then(|| quote!(.read_only()));
            let unique = column.unique.then(|| quote!(.unique()));
            let secret = column.secret.as_ref().map(|secret| {
                let (_, entity) = record.selections.as_ref().expect("secret entity");
                let (scope, ability) = (&secret.scope, &secret.ability);
                quote!(.secret(#frag::SecretFieldDeclaration::for_entity::<#entity, _, _>(
                    #scope, <#ability>::reference(),
                )))
            });
            quote!(#start #equality #read_only #unique #secret)
        });
        quote!(#(#fields)*)
    });
    let Some(first) = groups.next() else {
        return quote!(#frag::no_fields());
    };
    quote!(#first #(.then(#groups))*)
}

pub(super) fn constructor_fields(binders: &[Ident]) -> TokenStream {
    if binders.len() <= FIELD_GROUP_ARITY {
        return quote!(#(#binders,)*);
    }
    let frag = fragment();
    let mut groups = binders.chunks(FIELD_GROUP_ARITY);
    let first = groups.next().expect("a wide record has a first group");
    let pattern = groups.fold(
        quote!((#(#first,)*)),
        |head, tail| quote!(#frag::Then(#head, (#(#tail,)*))),
    );
    quote!(#pattern,)
}
