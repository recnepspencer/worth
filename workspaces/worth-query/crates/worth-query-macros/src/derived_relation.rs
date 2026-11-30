//! WorthQueryDerivedRelation lowers to its existing declaration contract.
//!
//! Each endpoint is an entity (`from`, `to`) or a projected domain
//! (`from_projected`, `to_projected`); `projected` gives both endpoints one
//! domain. `recipe` is a zero-argument path to the relation's recipe, or to a
//! `Result` of it when the recipe itself can be refused.
use crate::facade_paths::declaration;
use crate::grammar::{unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Expr, Type};

const DERIVE: &str = "WorthQueryDerivedRelation";
const KEYS: &[&str] = &[
    "schema",
    "id",
    "from",
    "to",
    "projected",
    "from_projected",
    "to_projected",
    "recipe",
    "laws",
];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut id = Once::<Expr>::new("id");
    let mut from = Once::<Type>::new("from");
    let mut to = Once::<Type>::new("to");
    let mut projected = Once::<Type>::new("projected");
    let mut from_projected = Once::<Type>::new("from_projected");
    let mut to_projected = Once::<Type>::new("to_projected");
    let mut recipe = Once::<Expr>::new("recipe");
    let mut laws = Once::<Expr>::new("laws");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "id" => id.set(meta, value(meta)?),
        "from" => from.set(meta, value(meta)?),
        "to" => to.set(meta, value(meta)?),
        "projected" => projected.set(meta, value(meta)?),
        "from_projected" => from_projected.set(meta, value(meta)?),
        "to_projected" => to_projected.set(meta, value(meta)?),
        "recipe" => recipe.set(meta, value(meta)?),
        "laws" => laws.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let header = Header::new(input);
    let name = header.ident;
    let (parameters, arguments, constraints) = header.split();
    let span = name.span();
    let schema = schema.required(span, DERIVE)?;
    let id = id.required(span, DERIVE)?;
    let recipe = recipe.required(span, DERIVE)?;
    let decl = declaration();
    let vis = header.visibility;
    let model = quote!(#decl::application_schema);
    let reference = quote!(#model::ApplicationDerivedRelationRef);
    let domain = |domain: &Type| quote!(<#domain as #model::ApplicationProjectedDomain<#schema>>::reference());
    let entity = |entity: &Type| {
        quote! {
            #model::ApplicationEntityRef::<#schema, #entity>::from_schema_identifier(
                <#entity as #model::fragment::Entity>::NAME,
            )
        }
    };
    let (from, to, reference) = if let Some(both) = projected.optional() {
        for endpoint in [&from, &to, &from_projected, &to_projected] {
            endpoint.refuse_unless(false, "a homogeneous projected relation")?;
        }
        let endpoint = domain(&both);
        (
            both.clone(),
            both,
            quote!(#reference::projected(#id, #endpoint)),
        )
    } else {
        from.refuse_unless(
            !from_projected.is_set(),
            "a relation from a projected domain",
        )?;
        to.refuse_unless(!to_projected.is_set(), "a relation to a projected domain")?;
        match (from_projected.optional(), to_projected.optional()) {
            (Some(_), Some(to)) => {
                return Err(syn::Error::new_spanned(
                    to,
                    "a relation within one projected domain declares `projected = ..`",
                ))
            }
            (Some(from), None) => {
                let to = to.required(span, DERIVE)?;
                let (from_ref, to_ref) = (domain(&from), entity(&to));
                let reference = quote!(#reference::from_projected(#id, #from_ref, #to_ref));
                (from, to, reference)
            }
            (None, Some(to)) => {
                let from = from.required(span, DERIVE)?;
                let (from_ref, to_ref) = (entity(&from), domain(&to));
                let reference = quote!(#reference::to_projected(#id, #from_ref, #to_ref));
                (from, to, reference)
            }
            (None, None) => {
                let from = from.required(span, DERIVE)?;
                let to = to.required(span, DERIVE)?;
                let reference = quote! {
                    #reference::from_schema_identifiers(
                        #id,
                        <#from as #model::fragment::Entity>::NAME,
                        <#to as #model::fragment::Entity>::NAME,
                    )
                };
                (from, to, reference)
            }
        }
    };
    let laws = laws.optional().map_or_else(
        || quote!(#model::ApplicationRelationGraphLaws::unbounded()),
        |laws| quote!(#laws),
    );
    Ok(quote! {
        impl #parameters #name #arguments #constraints {
            #vis fn reference() -> #model::ApplicationDerivedRelationRef<#schema, Self, #from, #to> {
                #reference
            }
        }
        impl #parameters #model::fragment::Registration<#schema> for #name #arguments #constraints {
            fn register(
                schema: #model::ApplicationSchemaDeclarationBuilder<#schema>,
            ) -> ::core::result::Result<
                #model::ApplicationSchemaDeclarationBuilder<#schema>,
                #model::ApplicationSchemaDeclarationDenial,
            > {
                schema.derived_relation_recipe(Self::reference(), (#recipe)(), #laws)
            }
        }
    })
}
