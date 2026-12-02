//! `#[derive(WorthQueryVocabulary)]`: a closed, code-identified enum and its
//! identity scalar binding.
//!
//! Every variant is a unit variant with an explicit integer code
//! (`Variant = 3`); codes are the durable wire values and must be distinct.
//! Enum keys: `identity = ".."` (required, the binding's portable identity),
//! `binding = Name` (default `<Enum>Binding`) and `bindings = Codecs` (also
//! registers the enum as a `Scalar` of that fragment binding set).
//!
//! A vocabulary value is a `Copy` unit enum, so `WorthQueryVocabulary` also
//! accounts its projected heap bytes (always zero) through the Host facade's
//! `KnownProjectedHeapBytes`: a vocabulary column projects into a derived row
//! without a hand-written footprint impl. `WorthQueryScalar` shares the codec
//! but stays declaration-only, so a crate without the Host can derive it.
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use std::collections::BTreeSet;
use syn::spanned::Spanned;
use syn::{DeriveInput, Expr, ExprLit, Fields, Ident, Lit, LitStr, Path};

use crate::facade_paths::{declaration, fragment, host};
use crate::grammar::{enum_variants, unknown_key, value, visit_keys, Once};

pub(crate) const DERIVE: &str = "WorthQueryVocabulary";
const KEYS: &[&str] = &["identity", "binding", "bindings"];

struct Vocabulary {
    identity: LitStr,
    binding: Ident,
    bindings: Option<Path>,
    variants: Vec<(Ident, u64)>,
}

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let vocabulary = parse(input, DERIVE)?;
    let codec = emit(input, &vocabulary);
    let footprint = projected_footprint(input);
    Ok(quote!(#codec #footprint))
}

pub(crate) fn expand_scalar(input: &DeriveInput) -> syn::Result<TokenStream> {
    let vocabulary = parse(input, "WorthQueryScalar")?;
    Ok(emit(input, &vocabulary))
}

/// A unit-variant vocabulary owns no heap allocation when projected.
fn projected_footprint(input: &DeriveInput) -> TokenStream {
    let header = crate::grammar::Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (host, name) = (host(), header.ident);
    quote! {
        impl #parameters #host::historical_cursor::KnownProjectedHeapBytes for #name #arguments #constraints {
            fn known_heap_bytes(&self) -> usize {
                0
            }
        }
    }
}

fn parse(input: &DeriveInput, derive: &str) -> syn::Result<Vocabulary> {
    let mut identity = Once::<LitStr>::new("identity");
    let mut binding = Once::<Ident>::new("binding");
    let mut bindings = Once::<Path>::new("bindings");
    visit_keys(&input.attrs, |key, meta| match key {
        "identity" => identity.set(meta, value(meta)?),
        "binding" => binding.set(meta, value(meta)?),
        "bindings" => bindings.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, derive, KEYS)),
    })?;
    let mut codes = BTreeSet::new();
    let mut variants = Vec::new();
    for variant in enum_variants(input, derive, "a vocabulary value")? {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new(
                variant.fields.span(),
                "a vocabulary value is a unit variant",
            ));
        }
        let code = match &variant.discriminant {
            Some((
                _,
                Expr::Lit(ExprLit {
                    lit: Lit::Int(code),
                    ..
                }),
            )) => code.base10_parse()?,
            _ => {
                return Err(syn::Error::new(
                    variant.ident.span(),
                    "write the durable code of every vocabulary value, such as `Variant = 1`",
                ))
            }
        };
        if !codes.insert(code) {
            return Err(syn::Error::new(
                variant.ident.span(),
                format!("vocabulary code {code} is used twice"),
            ));
        }
        variants.push((variant.ident.clone(), code));
    }
    Ok(Vocabulary {
        identity: identity.required(input.ident.span(), derive)?,
        binding: binding
            .optional()
            .unwrap_or_else(|| format_ident!("{}Binding", input.ident)),
        bindings: bindings.optional(),
        variants,
    })
}

fn emit(input: &DeriveInput, vocabulary: &Vocabulary) -> TokenStream {
    let header = crate::grammar::Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (decl, vis, name) = (declaration(), header.visibility, header.ident);
    let value_type = quote!(#name #arguments);
    let schema = quote!(#decl::application_schema);
    let Vocabulary {
        identity,
        binding: binding_name,
        bindings,
        variants,
    } = vocabulary;
    let binding = quote!(#binding_name #arguments);
    let binding_declaration = if header.generics.params.is_empty() {
        quote!(#[derive(Clone, Copy, Debug, Eq, PartialEq)] #vis struct #binding_name;)
    } else {
        quote!(#vis struct #binding_name #parameters
            (::core::marker::PhantomData<fn() -> #value_type>) #constraints;)
    };
    let names = variants
        .iter()
        .map(|(variant, _)| variant)
        .collect::<Vec<_>>();
    let codes = variants.iter().map(|(_, code)| code).collect::<Vec<_>>();
    let scalar = bindings.as_ref().map(|bindings| {
        let fragment = fragment();
        quote! {
            impl #parameters #fragment::Scalar<#value_type> for #bindings #constraints {
                type Binding = #binding;
            }
        }
    });
    quote! {
        impl #parameters ::core::convert::From<#value_type> for u64 #constraints {
            fn from(value: #value_type) -> u64 {
                match value { #(#name::#names => #codes,)* }
            }
        }

        impl #parameters ::core::convert::TryFrom<u64> for #value_type #constraints {
            type Error = &'static str;

            fn try_from(code: u64) -> ::core::result::Result<Self, Self::Error> {
                match code {
                    #(#codes => ::core::result::Result::Ok(Self::#names),)*
                    _ => ::core::result::Result::Err("unknown vocabulary code"),
                }
            }
        }

        impl #parameters #schema::ApplicationValueVocabulary for #value_type #constraints {
            const VARIANTS: &'static [Self] = &[#(Self::#names),*];

            fn code(self) -> u64 {
                u64::from(self)
            }

            fn from_code(code: u64) -> ::core::option::Option<Self> {
                <Self as ::core::convert::TryFrom<u64>>::try_from(code).ok()
            }
        }

        /// The identity scalar binding of the vocabulary's durable codes.
        #binding_declaration

        impl #parameters #binding #constraints {
            fn decode_code(
                code: u64,
            ) -> ::core::result::Result<#value_type, #schema::ApplicationValueDecodeDenial> {
                <#value_type as #schema::ApplicationValueVocabulary>::from_code(code).ok_or(
                    #schema::ApplicationValueDecodeDenial::CodecRejected {
                        binding_identity:
                            <Self as #schema::ApplicationScalarValueBinding>::IDENTITY,
                    },
                )
            }
        }

        impl #parameters #schema::ApplicationScalarValueBinding for #binding #constraints {
            type Value = #value_type;
            type Unit = ();
            type Decode = #schema::ApplicationValueDecodeAvailable;
            type Identity = #schema::ApplicationValueIsIdentity;
            type SignedAggregate = #schema::ApplicationValueSignedAggregateUnavailable;
            const IDENTITY_NAME: &'static str = #identity;
            const SCALAR_FAMILY: #schema::ScalarAspectType =
                <#schema::U64ApplicationValueBinding as #schema::ApplicationScalarValueBinding>::SCALAR_FAMILY;
            const SUPPORTS_ADMITTED_DECODE: bool = true;
            const NATIVE_INPUT_ADMISSION: ::core::option::Option<#schema::ApplicationNativeInputDecodeProfile> =
                <#schema::U64ApplicationValueBinding as #schema::ApplicationScalarValueBinding>::NATIVE_INPUT_ADMISSION;

            fn validate(
                value: &#value_type,
            ) -> ::core::result::Result<(), #schema::ApplicationValueValidationDenial> {
                <#schema::U64ApplicationValueBinding as #schema::ApplicationScalarValueBinding>::validate(
                    &u64::from(*value),
                )
            }

            fn encode(
                value: &#value_type,
            ) -> ::core::result::Result<#schema::ApplicationValue, #schema::ApplicationValueEncodeDenial> {
                <#schema::U64ApplicationValueBinding as #schema::ApplicationScalarValueBinding>::encode(
                    &u64::from(*value),
                )
            }
        }

        impl #parameters #schema::ApplicationReadableScalarValueBinding for #binding #constraints {
            fn decode(
                value: &#schema::ApplicationValue,
            ) -> ::core::result::Result<#value_type, #schema::ApplicationValueDecodeDenial> {
                <#schema::U64ApplicationValueBinding as #schema::ApplicationReadableScalarValueBinding>::decode(value)
                    .and_then(Self::decode_code)
            }

            fn decode_admitted(
                value: &#schema::ApplicationValue,
                work: &mut #schema::ValueDecodeAdmission<'_>,
            ) -> ::core::result::Result<#value_type, #schema::ApplicationValueDecodeDenial> {
                <#schema::U64ApplicationValueBinding as #schema::ApplicationReadableScalarValueBinding>::decode_admitted(value, work)
                    .and_then(Self::decode_code)
            }
        }

        impl #parameters #schema::ApplicationIdentityScalarValueBinding for #binding #constraints {}

        #scalar
    }
}
