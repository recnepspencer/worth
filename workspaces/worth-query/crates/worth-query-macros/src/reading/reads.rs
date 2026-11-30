//! `reads(..)`: what a reading's generated operation may observe.
//!
//! `reads(Body, Face)` names entities. The grouped form names every kind:
//! `reads(entities(..), relations(..), derived_relations(..), component_sets(..))`.
//! A component set is visible from the scope entity itself unless a path says
//! otherwise: `Set`, `Set = path`, or for projected members `Set: Domain`.
use crate::facade_paths::declaration;
use proc_macro2::TokenStream;
use quote::quote;
use syn::ext::IdentExt;
use syn::meta::ParseNestedMeta;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Expr, Ident, Token, Type};

const GROUPS: &[&str] = &[
    "entities",
    "relations",
    "derived_relations",
    "component_sets",
];

struct ComponentSet {
    set: Type,
    domain: Option<Type>,
    path: Option<Expr>,
}

impl Parse for ComponentSet {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let set = input.parse()?;
        let domain = input
            .parse::<Option<Token![:]>>()?
            .map(|_| input.parse())
            .transpose()?;
        let path = input
            .parse::<Option<Token![=]>>()?
            .map(|_| input.parse())
            .transpose()?;
        Ok(Self { set, domain, path })
    }
}

#[derive(Default)]
pub(super) struct Reads {
    entities: Vec<Type>,
    relations: Vec<Type>,
    derived_relations: Vec<Type>,
    component_sets: Vec<ComponentSet>,
}

impl Parse for Reads {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut reads = Self::default();
        let mut seen = Vec::new();
        while !input.is_empty() {
            match group(input) {
                Some(name) => {
                    input.call(Ident::parse_any)?;
                    if seen.contains(&name) {
                        return Err(input.error(format!("`{name}(..)` may be given once")));
                    }
                    let members;
                    syn::parenthesized!(members in input);
                    match name {
                        "entities" => reads.entities.extend(list::<Type>(&members)?),
                        "relations" => reads.relations = list(&members)?,
                        "derived_relations" => reads.derived_relations = list(&members)?,
                        _ => reads.component_sets = list(&members)?,
                    }
                    seen.push(name);
                }
                None => reads.entities.push(input.parse()?),
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(reads)
    }
}

impl Reads {
    pub(super) fn parse_group(meta: &ParseNestedMeta<'_>) -> syn::Result<Self> {
        let content;
        syn::parenthesized!(content in meta.input);
        content.parse()
    }

    /// The generated operation's `access { .. }` clauses.
    pub(super) fn access(&self, scope: &Type) -> TokenStream {
        let decl = declaration();
        let Self {
            entities,
            relations,
            derived_relations,
            component_sets,
        } = self;
        let from_scope = quote! {
            #decl::application_query::ApplicationQueryRootPath::from(
                #decl::application_schema::ApplicationEntityRef::<_, #scope>::from_schema_identifier(
                    <#scope as #decl::application_schema::fragment::Entity>::NAME
                )
            )
        };
        let (mut stored, mut projected) = (Vec::new(), Vec::new());
        for ComponentSet { set, domain, path } in component_sets {
            let path = path
                .as_ref()
                .map_or(from_scope.clone(), |path| quote!(#path));
            match domain {
                Some(domain) => projected.push(quote!(#set: #domain => #path)),
                None => stored.push(quote!(#set => #path)),
            }
        }
        quote! {
            read_entities: [#(#entities),*];
            read_relations: [#(#relations),*];
            read_derived_relations: [#(#derived_relations),*];
            read_component_sets: [#(#stored),*];
            read_projected_component_sets: [#(#projected),*];
        }
    }
}

/// The group named next, when a parenthesized group follows its name.
fn group(input: ParseStream<'_>) -> Option<&'static str> {
    let fork = input.fork();
    let name = fork.call(Ident::parse_any).ok()?;
    if !fork.peek(syn::token::Paren) {
        return None;
    }
    GROUPS.iter().copied().find(|group| name == group)
}

fn list<T: Parse>(input: ParseStream<'_>) -> syn::Result<Vec<T>> {
    Ok(Punctuated::<T, Token![,]>::parse_terminated(input)?
        .into_iter()
        .collect())
}
