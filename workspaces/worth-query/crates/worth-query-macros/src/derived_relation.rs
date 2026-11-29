//! WorthQueryDerivedRelation lowers to its existing declaration contract.
use crate::facade_paths::declaration;
use crate::grammar::{unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Expr, LitStr, Type};

const DERIVE: &str = "WorthQueryDerivedRelation";
const KEYS: &[&str] = &["schema", "id", "from", "to", "projected", "recipe", "laws"];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut id = Once::<LitStr>::new("id");
    let mut from = Once::<Type>::new("from");
    let mut to = Once::<Type>::new("to");
    let mut projected = Once::<Type>::new("projected");
    let mut recipe = Once::<Expr>::new("recipe");
    let mut laws = Once::<Expr>::new("laws");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "id" => id.set(meta, value(meta)?),
        "from" => from.set(meta, value(meta)?),
        "to" => to.set(meta, value(meta)?),
        "projected" => projected.set(meta, value(meta)?),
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
    let (from, to, reference) = if let Some(domain) = projected.optional() {
        from.refuse_unless(false, "a homogeneous projected relation")?;
        to.refuse_unless(false, "a homogeneous projected relation")?;
        (
            domain.clone(),
            domain.clone(),
            quote! {
                #model::ApplicationDerivedRelationRef::projected(
                    #id, <#domain as #model::ApplicationProjectedDomain<#schema>>::reference(),
                )
            },
        )
    } else {
        let from = from.required(span, DERIVE)?;
        let to = to.required(span, DERIVE)?;
        let reference = quote! {
            #model::ApplicationDerivedRelationRef::from_schema_identifiers(
                #id,
                <#from as #model::fragment::Entity>::NAME,
                <#to as #model::fragment::Entity>::NAME,
            )
        };
        (from, to, reference)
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
                let recipe: #model::ApplicationDerivedRelation<#schema, #from, #to> = (#recipe)();
                Ok(schema.derived_relation(Self::reference(), recipe, #laws))
            }
        }
    })
}
