//! WorthQueryProjectedDomain lowers to its existing declaration contract.
use crate::facade_paths::declaration;
use crate::grammar::{unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, LitStr, Type};

const DERIVE: &str = "WorthQueryProjectedDomain";
const KEYS: &[&str] = &["schema", "id", "carrier", "case"];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut id = Once::<LitStr>::new("id");
    let mut carrier = Once::<Type>::new("carrier");
    let mut case = Once::<Type>::new("case");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "id" => id.set(meta, value(meta)?),
        "carrier" => carrier.set(meta, value(meta)?),
        "case" => case.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let header = Header::new(input);
    let (name, vis) = (header.ident, header.visibility);
    let (parameters, arguments, constraints) = header.split();
    let span = name.span();
    let schema = schema.required(span, DERIVE)?;
    let id = id.required(span, DERIVE)?;
    let carrier = carrier.required(span, DERIVE)?;
    let case = case.required(span, DERIVE)?;
    let decl = declaration();
    let model = quote!(#decl::application_schema);
    Ok(quote! {
        impl #parameters #model::ApplicationProjectedDomain<#schema> for #name #arguments #constraints {
            type Carrier = #carrier;
            type Case = #case;

            fn reference() -> #model::ApplicationProjectedMemberDomainRef<#schema, Self, #carrier> {
                #model::ApplicationProjectedMemberDomainRef::new(
                    #id,
                    #model::ApplicationEntityRef::from_schema_identifier(
                        <#carrier as #model::fragment::Entity>::NAME,
                    ),
                )
            }
        }
        impl #parameters #name #arguments #constraints {
            #vis fn definition() -> #model::ApplicationProjectedMemberDomainDefinition<#schema, Self, #carrier> {
                #model::ApplicationProjectedMemberDomainDefinition::from_cases::<#case>(
                    <Self as #model::ApplicationProjectedDomain<#schema>>::reference(),
                )
            }
        }
        impl #parameters #model::fragment::Registration<#schema> for #name #arguments #constraints {
            fn register(
                schema: #model::ApplicationSchemaDeclarationBuilder<#schema>,
            ) -> ::core::result::Result<
                #model::ApplicationSchemaDeclarationBuilder<#schema>,
                #model::ApplicationSchemaDeclarationDenial,
            > {
                Ok(schema.projected_member_domain(Self::definition()))
            }
        }
    })
}
