//! `reads(..)`: what a reading's generated operation may observe.
//!
//! `reads(Body, Face)` names entities. The grouped form names every kind:
//! `reads(entities(..), relations(..), content_fields(..), ...)`.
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
    "authorize",
    "content_fields",
    "relation_fields",
    "scope_path",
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
    abilities: Vec<Type>,
    content_fields: Vec<Expr>,
    relation_fields: Vec<Expr>,
    scope_path: Option<Expr>,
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
                        "component_sets" => reads.component_sets = list(&members)?,
                        "authorize" => {
                            reads.abilities = list(&members)?;
                            if reads.abilities.is_empty() {
                                return Err(
                                    members.error("authorize requires at least one ability type")
                                );
                            }
                        }
                        "content_fields" => {
                            reads.content_fields = list(&members)?;
                        }
                        "relation_fields" => reads.relation_fields = list(&members)?,
                        "scope_path" => {
                            reads.scope_path = Some(members.parse()?);
                            if !members.is_empty() {
                                return Err(members.error("`scope_path(..)` takes one path"));
                            }
                        }
                        _ => unreachable!("only listed read groups are recognized"),
                    }
                    seen.push(name);
                }
                None => reads.entities.push(input.parse()?),
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        if reads.abilities.is_empty() && !reads.content_fields.is_empty() {
            return Err(syn::Error::new_spanned(
                &reads.content_fields[0],
                "`content_fields(..)` requires `authorize(..)`",
            ));
        }
        if reads.abilities.is_empty() && !reads.relation_fields.is_empty() {
            return Err(syn::Error::new_spanned(
                &reads.relation_fields[0],
                "`relation_fields(..)` requires `authorize(..)`",
            ));
        }
        if reads.abilities.is_empty()
            && let Some(path) = &reads.scope_path
        {
            return Err(syn::Error::new_spanned(
                path,
                "`scope_path(..)` requires `authorize(..)`",
            ));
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

    pub(super) fn abilities(&self) -> &[Type] {
        &self.abilities
    }

    pub(super) fn scope_registration(&self, schema: &Type, scope: &Type) -> TokenStream {
        let decl = declaration();
        self.scope_path.as_ref().map_or_else(TokenStream::new, |path| quote! {
            let path: #decl::application_query::ApplicationQueryRootPath<#schema, #scope, _> = #path;
            let schema = schema.operation_reading_scope_path(Self::reference(), path);
        })
    }

    /// The generated operation's `access { .. }` clauses.
    pub(super) fn access(&self, scope: &Type) -> TokenStream {
        let decl = declaration();
        let Self {
            entities,
            relations,
            derived_relations,
            component_sets,
            content_fields,
            relation_fields,
            ..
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
            read_fields: [
                #(#decl::application_schema::ApplicationContentFieldRef::field(&(#content_fields))),*
            ];
            read_relation_fields: [#(#relation_fields),*];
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
