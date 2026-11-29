//! Registers a typed derived component set over one declared member space.
use crate::facade_paths::declaration;
use crate::grammar::{unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, LitStr, Type};

const DERIVE: &str = "WorthQueryComponentSet";

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut id = Once::<LitStr>::new("id");
    let mut member = Once::<Type>::new("member");
    let mut projected = Once::<Type>::new("projected");
    let mut source = Once::<Type>::new("source");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "id" => id.set(meta, value(meta)?),
        "member" => member.set(meta, value(meta)?),
        "projected" => projected.set(meta, value(meta)?),
        "source" => source.set(meta, value(meta)?),
        _ => Err(unknown_key(
            meta,
            DERIVE,
            &["schema", "id", "member", "projected", "source"],
        )),
    })?;
    let header = Header::new(input);
    let (name, vis) = (header.ident, header.visibility);
    let (parameters, arguments, constraints) = header.split();
    let span = name.span();
    let schema = schema.required(span, DERIVE)?;
    let id = id.required(span, DERIVE)?;
    let source = source.required(span, DERIVE)?;
    let decl = declaration();
    let model = quote!(#decl::application_schema);
    let (member, space, constructor) = match (member.optional(), projected.optional()) {
        (Some(entity), None) => (
            quote!(#entity),
            quote!(#model::Stored<#entity>),
            quote!(#model::ApplicationComponentSetRef::from_schema_identifiers(
                #id, <#entity as #model::fragment::Entity>::NAME,
            )),
        ),
        (None, Some(domain)) => (
            quote!(#domain),
            quote!(#model::Projected<#domain>),
            quote!(#model::ApplicationComponentSetRef::projected(
                #id, <#domain as #model::ApplicationProjectedDomain<#schema>>::reference(),
            )),
        ),
        _ => {
            return Err(syn::Error::new(
                span,
                "declare exactly one of member or projected",
            ))
        }
    };
    Ok(quote! {
        impl #parameters #name #arguments #constraints {
            #vis fn reference() -> #model::ApplicationComponentSetRef<#schema, Self, #member, #space> {
                #constructor
            }
        }
        impl #parameters #model::fragment::Registration<#schema> for #name #arguments #constraints {
            fn register(
                schema: #model::ApplicationSchemaDeclarationBuilder<#schema>,
            ) -> ::core::result::Result<
                #model::ApplicationSchemaDeclarationBuilder<#schema>,
                #model::ApplicationSchemaDeclarationDenial,
            > {
                Ok(schema.derived_components(#model::ApplicationDerivedComponentSetDefinition::new(
                    Self::reference(), <#source>::reference(),
                )))
            }
        }
    })
}
