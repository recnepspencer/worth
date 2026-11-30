//! A feature's delivery field and the producer pair coupled through it.
use super::{pair, DERIVE};
use crate::facade_paths::{fragment, host};
use crate::grammar::{unknown_key, value, Header, Once};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned;
use syn::{Expr, Ident, Type};

/// `required_pair(initial = P, preserve = Q)`. Without `readiness`, each role
/// is a `(Producer, Readiness)` pair naming its own conditional.
pub(super) struct RequiredPair {
    initial: Type,
    preserve: Type,
}

impl RequiredPair {
    pub(super) fn parse(meta: &ParseNestedMeta<'_>) -> syn::Result<Self> {
        let mut initial = Once::<Type>::new("initial");
        let mut preserve = Once::<Type>::new("preserve");
        meta.parse_nested_meta(|role| {
            if role.path.is_ident("initial") {
                initial.set(&role, value(&role)?)
            } else if role.path.is_ident("preserve") {
                preserve.set(&role, value(&role)?)
            } else {
                Err(unknown_key(&role, DERIVE, &["initial", "preserve"]))
            }
        })?;
        let span = meta.path.span();
        Ok(Self {
            initial: initial.required(span, DERIVE)?,
            preserve: preserve.required(span, DERIVE)?,
        })
    }

    pub(super) fn alias(header: &Header<'_>) -> Ident {
        format_ident!("{}RequiredPair", header.ident, span = header.ident.span())
    }
}

pub(super) fn emit(
    header: &Header<'_>,
    schema: &Type,
    delivery: Option<Expr>,
    required: Option<RequiredPair>,
) -> syn::Result<TokenStream> {
    let contribution = {
        let host = host();
        quote!(#host::application_contribution)
    };
    let (name, visibility) = (header.ident, header.visibility);
    let (parameters, arguments, constraints) = header.split();
    let standard = delivery.is_some();
    let alias = required
        .map(|roles| {
            let role = |declared: Type| {
                if standard {
                    let readiness = quote! {
                        #contribution::WorthQueryProducerReadiness<#name #arguments, #declared>
                    };
                    return Ok((quote!(#declared), readiness));
                }
                let (producer, readiness) = pair(
                    declared,
                    "without `readiness`, a role is a (Producer, Readiness) type pair",
                )?;
                Ok::<_, syn::Error>((quote!(#producer), quote!(#readiness)))
            };
            let (initial, initial_readiness) = role(roles.initial)?;
            let (preserve, preserve_readiness) = role(roles.preserve)?;
            let alias = RequiredPair::alias(header);
            let doc = format!("The required producer pair of [`{name}`].");
            Ok::<_, syn::Error>(quote! {
                #[doc = #doc]
                #[allow(type_alias_bounds)]
                #visibility type #alias #parameters = #contribution::WorthQueryRequiredFeaturePair<
                    #schema,
                    #name #arguments,
                    #initial,
                    #initial_readiness,
                    #preserve,
                    #preserve_readiness,
                >;
            })
        })
        .transpose()?;
    let delivery = delivery.map(|field| {
        let frag = fragment();
        quote! {
            impl #parameters #contribution::WorthQueryFeatureReadiness<#schema>
                for #name #arguments #constraints
            {
                fn delivery() -> impl #frag::RecordSelection {
                    #field
                }
            }
        }
    });
    Ok(quote!(#delivery #alias))
}
