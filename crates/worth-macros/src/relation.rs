//! Relation rows and their graph laws.
use crate::ability_expr::{ability, rights};
use crate::attr::Attrs;
use crate::fields::{emit_row, named_fields, RowMode};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Error, Ident, Result};
const RELATION_KEYS: &str = "name, version, from, to, acyclic, no_self_edge, unique_edge, symmetric, same_partition, cross_context, max_out, max_in, min_reachability, on_delete, deny_on(..), target_ability, identifiable";
pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let mut fields = named_fields(&input, "relation")?;
    let ident = &input.ident;
    let name = attrs.name("acme.link")?;
    let version = attrs.version()?;
    let (edits, edit_const) =
        crate::edits::expand(ident, &input.vis, &name, &mut attrs, &fields, true)?;
    let row = emit_row(&input, &name, version, &mut fields, RowMode::Stored)?;
    let relation = relation(ident, &mut attrs, edit_const)?;
    attrs.finish(RELATION_KEYS)?;
    Ok(quote!(#row #relation #edits))
}

fn relation(ident: &Ident, attrs: &mut Attrs, edit_const: TokenStream) -> Result<TokenStream> {
    let endpoint = |attrs: &mut Attrs, key: &str| match attrs.take(key)? {
        Some(entry) => entry.path().cloned(),
        None => Err(Error::new(
            attrs.span(),
            format!("a relation names its endpoints: add `{key} = Entity`"),
        )),
    };
    let from = endpoint(attrs, "from")?;
    let to = endpoint(attrs, "to")?;
    let mut laws = Vec::new();
    for (flag, law) in [
        ("acyclic", quote!(Acyclic)),
        ("no_self_edge", quote!(NoSelfEdge)),
        ("unique_edge", quote!(UniqueEdge)),
        ("symmetric", quote!(Symmetric)),
        ("same_partition", quote!(SamePartition)),
        ("cross_context", quote!(CrossContext)),
    ] {
        if attrs.flag(flag)? {
            laws.push(quote!(::worth_query_decl::lowering::GraphLaw::#law));
        }
    }
    let bound = |attrs: &mut Attrs, key: &str| -> Result<Option<u64>> {
        attrs.take(key)?.map(|entry| entry.int()).transpose()
    };
    let (max_out, max_in) = (bound(attrs, "max_out")?, bound(attrs, "max_in")?);
    if max_out.is_some() || max_in.is_some() {
        let (max_out, max_in) = (optional(max_out), optional(max_in));
        laws.push(quote!(::worth_query_decl::lowering::GraphLaw::Cardinality { max_out: #max_out, max_in: #max_in }));
    }
    if let Some(entry) = attrs.take("min_reachability")? {
        let value: u64 = entry.int()?;
        laws.push(quote!(::worth_query_decl::lowering::GraphLaw::MinReachability(#value)));
    }
    if let Some(entry) = attrs.take("on_delete")? {
        let rule = match entry.word()?.as_str() {
            "block" => quote!(Block),
            "cascade" => quote!(Cascade),
            "detach" => quote!(Detach),
            _ => {
                return Err(Error::new(
                    entry.span(),
                    "on_delete is `block`, `cascade` or `detach`",
                ))
            }
        };
        laws.push(
            quote!(::worth_query_decl::lowering::GraphLaw::OnDelete(::worth_query_decl::lowering::DeleteRule::#rule)),
        );
    }
    let mut governance = TokenStream::new();
    if let Some(entry) = attrs.take("deny_on")? {
        entry.list("deny_on(Approve, ...)")?;
        let denied = rights(&entry.names()?)?;
        governance.extend(quote!(.deny_on_relation(#denied)));
    }
    if let Some(entry) = attrs.take("target_ability")? {
        let linking = ability(entry.path()?)?;
        governance.extend(quote!(.requires_on_target(#linking)));
    }
    let identity = match attrs.flag("identifiable")? {
        false => TokenStream::new(),
        true => {
            governance.extend(quote!(.identifiable()));
            quote! {
                impl ::worth_query_decl::lowering::IdentifiableRelation for #ident {}
            }
        }
    };
    Ok(quote! {
        #identity
        impl ::worth_query_decl::__macro::__Emission for #ident {
            type Allowed = ::worth_query_decl::lowering::Openness<{::worth_query_decl::__macro::__unbound(
                <#from as ::worth_query_decl::lowering::WorthRow>::FIELDS,
                <#ident as ::worth_query_decl::lowering::WorthRow>::ROW_NAME
            )}>;
        }
        impl ::worth_query_decl::lowering::WorthRelation for #ident {
            #edit_const type From = #from;
            type To = #to;
            const RELATION: ::worth_query_decl::lowering::RelationDecl = ::worth_query_decl::lowering::RelationDecl::new(
                <Self as ::worth_query_decl::lowering::WorthRow>::ROW_NAME,
                <Self as ::worth_query_decl::lowering::WorthRow>::VERSION,
                <#from as ::worth_query_decl::lowering::WorthRow>::ROW_NAME,
                <#to as ::worth_query_decl::lowering::WorthRow>::ROW_NAME,
            )
            .typed::<Self>()
            .laws(&[#(#laws),*])
            .fields(<Self as ::worth_query_decl::lowering::WorthRow>::FIELDS)
            #governance;
        }
    })
}

fn optional(value: Option<u64>) -> TokenStream {
    match value {
        Some(value) => quote!(::core::option::Option::Some(#value)),
        None => quote!(::core::option::Option::None),
    }
}
