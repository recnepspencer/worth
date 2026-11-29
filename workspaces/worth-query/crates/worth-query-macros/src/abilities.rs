//! `#[derive(WorthQueryAbilities)]`: one ability marker per unit variant, all
//! scoped to one entity, and the vocabulary `role_abilities` installs.
//!
//! Enum keys: `schema = Schema` and `scoped_to = Scope` (both required) and
//! `module = name` (default the enum's snake-case name). Each variant `V`
//! becomes `module::V`, declared by `worth_query_ability!` exactly as a
//! hand-written marker, so its installed identifier is the variant name.
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{DeriveInput, Fields, Ident, Type};

use crate::facade_paths::declaration;
use crate::grammar::{
    enum_variants, is_phantom_data, unknown_key, value, visit_keys, Header, Once,
};

pub(crate) const DERIVE: &str = "WorthQueryAbilities";
const KEYS: &[&str] = &["schema", "scoped_to", "module"];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut scope = Once::<Type>::new("scoped_to");
    let mut module = Once::<Ident>::new("module");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "scoped_to" => scope.set(meta, value(meta)?),
        "module" => module.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let missing = input.ident.span();
    let schema = schema.required(missing, DERIVE)?;
    let scope = scope.required(missing, DERIVE)?;
    let module = module
        .optional()
        .unwrap_or_else(|| format_ident!("{}", snake_case(&input.ident.to_string())));
    let variants = enum_variants(input, DERIVE, "an ability")?;
    let constructors = variants
        .iter()
        .map(constructor)
        .collect::<syn::Result<Vec<_>>>()?;
    let variants = variants
        .iter()
        .map(|variant| &variant.ident)
        .collect::<Vec<_>>();
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (decl, vis, abilities) = (declaration(), header.visibility, header.ident);
    let first = variants
        .first()
        .expect("the ability vocabulary is nonempty");
    let markers = markers(&header, &variants, &schema, &scope);
    let uses = variants
        .iter()
        .zip(constructors)
        .map(|(name, (constructor, pattern))| {
            let reference = if header.generics.params.is_empty() {
                quote!(#module::#name::reference().name())
            } else {
                quote!(<#module::#name #arguments>::reference().name())
            };
            (constructor, quote!(#pattern => #reference,))
        });
    let (constructors, arms): (Vec<_>, Vec<_>) = uses.unzip();
    let scope_name = if header.generics.params.is_empty() {
        quote!(#module::#first::reference().scope())
    } else {
        quote!(<#module::#first #arguments>::reference().scope())
    };
    Ok(quote! {
        /// One ability marker per variant, as `worth_query_ability!` declares it.
        #vis mod #module {
            #[allow(unused_imports)]
            use super::*;
            #markers
        }

        impl #parameters #decl::application_schema::ApplicationAbilityVocabulary<#schema> for #abilities #arguments #constraints {
            type Scope = #scope;

            const ALL: &'static [Self] = &[#(#constructors),*];

            fn ability_name(self) -> &'static str {
                match self {
                    #(#arms)*
                }
            }

            fn scope_name() -> &'static str {
                #scope_name
            }
        }
    })
}

fn constructor(variant: &syn::Variant) -> syn::Result<(TokenStream, TokenStream)> {
    if variant.discriminant.is_some()
        || variant
            .fields
            .iter()
            .any(|field| !is_phantom_data(&field.ty))
    {
        return Err(syn::Error::new(
            variant.span(),
            "an ability is a unit variant or carries only PhantomData, without a code; its name is its identifier",
        ));
    }
    let name = &variant.ident;
    Ok(match &variant.fields {
        Fields::Unit => (quote!(Self::#name), quote!(Self::#name)),
        Fields::Named(fields) => {
            let fields = fields.named.iter().map(|field| &field.ident);
            (
                quote!(Self::#name { #(#fields: ::core::marker::PhantomData),* }),
                quote!(Self::#name { .. }),
            )
        }
        Fields::Unnamed(fields) => {
            let fields = fields
                .unnamed
                .iter()
                .map(|_| quote!(::core::marker::PhantomData));
            (quote!(Self::#name(#(#fields),*)), quote!(Self::#name(..)))
        }
    })
}

fn markers(header: &Header<'_>, variants: &[&Ident], schema: &Type, scope: &Type) -> TokenStream {
    let decl = declaration();
    if header.generics.params.is_empty() {
        return quote!(#(#decl::worth_query_ability!(pub #variants scoped_to #scope, in #schema);)*);
    }
    let (parameters, arguments, constraints) = header.split();
    let vocabulary = header.ident;
    let model = quote!(#decl::application_schema);
    quote! {
        #(
            pub struct #variants #parameters
                (::core::marker::PhantomData<fn() -> super::#vocabulary #arguments>) #constraints;
            impl #parameters #variants #arguments #constraints {
                pub const fn reference() -> #model::ApplicationAbilityRef<#schema, Self, #scope> {
                    #model::ApplicationAbilityRef::from_schema_identifiers(
                        stringify!(#variants),
                        <#scope as #model::fragment::Entity>::NAME,
                    )
                }
            }
        )*
    }
}

fn snake_case(name: &str) -> String {
    let mut snake = String::with_capacity(name.len() + 4);
    for (index, character) in name.chars().enumerate() {
        if character.is_uppercase() {
            if index > 0 {
                snake.push('_');
            }
            snake.extend(character.to_lowercase());
        } else {
            snake.push(character);
        }
    }
    snake
}
