//! Lowers `#[derive(WorthBinaryValue)]` into a versioned `BinaryValueDelegate`,
//! `ApplicationScalarValueBinding`, `ApplicationReadableScalarValueBinding`,
//! `WorthQueryDefaultValueBinding`, and `WorthBinaryWireField` using two-layer
//! `const _: ()` hygiene.
use super::grammar::{BinaryValueDeclaration, StructShape};
use super::hygiene::HygienicNames;
use super::wire_field::emit_wire_field;
use crate::facade_paths::declaration;
use crate::grammar::Header;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{DeriveInput, Index};

pub(super) fn binary_value(input: &DeriveInput, spec: &BinaryValueDeclaration) -> TokenStream {
    let header = Header::new(input);
    let (parameters, arguments, constraints) = header.split();
    let (decl, vis, ident, binding) = (
        declaration(),
        header.visibility,
        header.ident,
        &spec.binding,
    );
    let value_type = quote!(#ident #arguments);
    let binding_type = quote!(#binding #arguments);
    let aschema = quote!(#decl::application_schema);
    let names = HygienicNames::new(input, spec);
    let HygienicNames {
        delegate_struct,
        value_param,
        writer_param,
        bytes_param,
        admission_param,
        raw_param,
        rest_local,
        observed_local,
        decoded_local,
        reason_param,
        ..
    } = &names;

    let identity = &spec.identity;
    let version_u8 = spec.version;
    let version_u32 = u32::from(spec.version);
    let unit_expr = spec.unit.as_ref().map_or_else(
        || quote!(::core::option::Option::None),
        |u| quote!(::core::option::Option::Some(#aschema::ApplicationUnitIdentity::declared(#u))),
    );
    let frame_expr = spec.frame.as_ref().map_or_else(
        || quote!(::core::option::Option::None),
        |f| quote!(::core::option::Option::Some(#aschema::ApplicationFrameIdentity::declared(#f))),
    );

    let mut wire_bytes_expr = quote!(#aschema::worth_binary_checked_wire_bytes(1usize, 0usize));
    for ty in spec.field_types() {
        wire_bytes_expr = quote_spanned! {ty.span()=>
            #aschema::worth_binary_checked_wire_bytes(
                #wire_bytes_expr,
                <#ty as #aschema::WorthBinaryWireField>::WIRE_BYTES,
            )
        };
    }

    let delegate_type = quote!(#delegate_struct #arguments);
    let wire_bytes = quote!(<#delegate_type as #aschema::BinaryValueDelegate>::MAXIMUM_WIRE_BYTES);
    let binding_validate_body = if let Some(validate) = &spec.validate {
        quote! {
            (#validate)(#value_param).map_err(|#reason_param| {
                #aschema::ApplicationValueValidationDenial::rejected(Self::IDENTITY, #reason_param)
            })
        }
    } else {
        quote! {
            let _ = #value_param;
            ::core::result::Result::Ok(())
        }
    };

    let encode_fields = emit_encode_fields(spec, &names, &aschema);
    let decode_fields = emit_decode_fields(spec, &names, &aschema);
    let construct_value = emit_construct(spec, &names, ident);
    let inner_shadows = emit_inner_shadows(&names);
    let wire_field = emit_wire_field(&header, &names, &aschema, binding);

    let doc = format!("Versioned binary value binding for `{ident}`.");
    let marker = if header.generics.params.is_empty() {
        quote!(;)
    } else {
        quote!((::core::marker::PhantomData<fn() -> #value_type>) #constraints;)
    };
    quote! {
        #[doc = #doc]
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        #vis struct #binding #parameters #marker

        const _: () = {
                #inner_shadows
                struct #delegate_struct #parameters #marker

                #wire_field

                impl #parameters #aschema::BinaryValueDelegate for #delegate_type #constraints {
                    type Value = #value_type;
                    const MAXIMUM_WIRE_BYTES: usize = #wire_bytes_expr;

                    fn encode(
                        #value_param: &Self::Value,
                        #writer_param: &mut dyn #aschema::BinaryValueWriter,
                    ) -> ::core::result::Result<(), #aschema::ValueCodecDenial> {
                        let _ = #value_param;
                        #writer_param.write(&[#version_u8])?;
                        #(#encode_fields)*
                        ::core::result::Result::Ok(())
                    }

                    fn admit(
                        #bytes_param: &[u8],
                        #admission_param: &mut #aschema::ValueDecodeAdmission<'_>,
                    ) -> ::core::result::Result<Self::Value, #aschema::ValueCodecDenial> {
                        #admission_param.admit(#wire_bytes, 0)?;
                        Self::decode_fields(#bytes_param, #admission_param)
                    }
                }

                impl #parameters #delegate_type #constraints {
                    fn decode_fields(
                        #bytes_param: &[u8],
                        #admission_param: &mut #aschema::ValueDecodeAdmission<'_>,
                    ) -> ::core::result::Result<#value_type, #aschema::ValueCodecDenial> {
                        let ::core::option::Option::Some((&#observed_local, #rest_local)) =
                            #bytes_param.split_first()
                        else {
                            return ::core::result::Result::Err(#aschema::ValueCodecDenial::Malformed);
                        };
                        if #observed_local != #version_u8 {
                            return ::core::result::Result::Err(
                                #aschema::ValueCodecDenial::UnsupportedVersion {
                                    expected: #version_u32,
                                    observed: ::core::primitive::u32::from(#observed_local),
                                },
                            );
                        }
                        if #bytes_param.len() != #wire_bytes {
                            return ::core::result::Result::Err(#aschema::ValueCodecDenial::Malformed);
                        }
                        let _ = #rest_local;
                        #(#decode_fields)*
                        ::core::result::Result::Ok(#construct_value)
                    }
                }

                impl #parameters #aschema::ApplicationScalarValueBinding for #binding_type #constraints {
                    type Value = #value_type;
                    type Unit = ();
                    type Decode = #aschema::ApplicationValueDecodeAvailable;
                    type Identity = #aschema::ApplicationValueIsNotIdentity;
                    type SignedAggregate = #aschema::ApplicationValueSignedAggregateUnavailable;
                    const IDENTITY_NAME: &'static str = #identity;
                    const SCALAR_FAMILY: #aschema::ScalarAspectType =
                        #aschema::ScalarAspectType::InlineBytes;
                    const DOMAIN_VALUE: bool = true;
                    const SUPPORTS_ADMITTED_DECODE: bool = true;
                    const UNIT: ::core::option::Option<#aschema::ApplicationUnitIdentity> =
                        #unit_expr;
                    const FRAME: ::core::option::Option<#aschema::ApplicationFrameIdentity> =
                        #frame_expr;

                    fn canonical_contract(
                    ) -> ::core::option::Option<#aschema::ApplicationCanonicalValueContract> {
                        ::core::option::Option::Some(
                            #aschema::ApplicationCanonicalValueContract::binary::<#delegate_type>(),
                        )
                    }

                    fn validate(
                        #value_param: &Self::Value,
                    ) -> ::core::result::Result<(), #aschema::ApplicationValueValidationDenial> {
                        #binding_validate_body
                    }

                    fn encode(
                        #value_param: &Self::Value,
                    ) -> ::core::result::Result<
                        #aschema::ApplicationValue,
                        #aschema::ApplicationValueEncodeDenial,
                    > {
                        <Self as #aschema::ApplicationScalarValueBinding>::validate(#value_param)?;
                        #aschema::encode_application_binary_value::<#delegate_type>(
                            #value_param,
                            <Self as #aschema::ApplicationScalarValueBinding>::IDENTITY,
                        )
                    }
                }

                impl #parameters #aschema::ApplicationReadableScalarValueBinding for #binding_type #constraints {
                    fn decode(
                        #raw_param: &#aschema::ApplicationValue,
                    ) -> ::core::result::Result<
                        Self::Value,
                        #aschema::ApplicationValueDecodeDenial,
                    > {
                        let #decoded_local =
                            #aschema::decode_application_binary_value::<#delegate_type>(
                                #raw_param,
                                <Self as #aschema::ApplicationScalarValueBinding>::IDENTITY,
                                ::core::option::Option::None,
                            )?;
                        <Self as #aschema::ApplicationScalarValueBinding>::validate(
                            &#decoded_local,
                        )?;
                        ::core::result::Result::Ok(#decoded_local)
                    }

                    fn decode_admitted(
                        #raw_param: &#aschema::ApplicationValue,
                        #admission_param: &mut #aschema::ValueDecodeAdmission<'_>,
                    ) -> ::core::result::Result<
                        Self::Value,
                        #aschema::ApplicationValueDecodeDenial,
                    > {
                        let #decoded_local =
                            #aschema::decode_application_binary_value::<#delegate_type>(
                                #raw_param,
                                <Self as #aschema::ApplicationScalarValueBinding>::IDENTITY,
                                ::core::option::Option::Some(#admission_param),
                            )?;
                        <Self as #aschema::ApplicationScalarValueBinding>::validate(
                            &#decoded_local,
                        )?;
                        ::core::result::Result::Ok(#decoded_local)
                    }
                }

                impl #parameters #aschema::WorthQueryDefaultValueBinding for #value_type #constraints {
                    type Binding = #binding_type;
                }
        };
    }
}

fn emit_encode_fields(
    spec: &BinaryValueDeclaration,
    names: &HygienicNames,
    aschema: &TokenStream,
) -> Vec<TokenStream> {
    let (value_param, writer_param) = (&names.value_param, &names.writer_param);
    match &spec.shape {
        StructShape::Named(fields) => fields
            .iter()
            .map(|field| {
                let (member, ty) = (&field.ident, &field.ty);
                quote_spanned! {field.ty.span()=>
                    <#ty as #aschema::WorthBinaryWireField>::encode_binary_field(
                        &#value_param.#member,
                        #writer_param,
                    )?;
                }
            })
            .collect(),
        StructShape::Tuple(types) => types
            .iter()
            .enumerate()
            .map(|(idx, ty)| {
                let member = Index::from(idx);
                quote_spanned! {ty.span()=>
                    <#ty as #aschema::WorthBinaryWireField>::encode_binary_field(
                        &#value_param.#member,
                        #writer_param,
                    )?;
                }
            })
            .collect(),
        StructShape::Unit => Vec::new(),
    }
}

fn emit_decode_fields(
    spec: &BinaryValueDeclaration,
    names: &HygienicNames,
    aschema: &TokenStream,
) -> Vec<TokenStream> {
    let (rest, slice, admission) = (
        &names.rest_local,
        &names.slice_local,
        &names.admission_param,
    );
    let types = spec.field_types();
    types
        .iter()
        .zip(names.field_locals.iter())
        .map(|(ty, local)| {
            quote_spanned! {ty.span()=>
                let (#slice, #rest) = #rest.split_at(
                    <#ty as #aschema::WorthBinaryWireField>::WIRE_BYTES,
                );
                let #local = <#ty as #aschema::WorthBinaryWireField>::decode_binary_field(
                    #slice,
                    #admission,
                )?;
            }
        })
        .collect()
}

fn emit_construct(
    spec: &BinaryValueDeclaration,
    names: &HygienicNames,
    value: &syn::Ident,
) -> TokenStream {
    match &spec.shape {
        StructShape::Named(fields) => {
            let inits = fields
                .iter()
                .zip(names.field_locals.iter())
                .map(|(field, local)| {
                    let member = &field.ident;
                    quote!(#member: #local)
                });
            quote!(#value { #(#inits),* })
        }
        StructShape::Tuple(_) => {
            let inits = names.field_locals.iter().enumerate().map(|(i, local)| {
                let idx = Index::from(i);
                quote!(#idx: #local)
            });
            quote!(#value { #(#inits),* })
        }
        StructShape::Unit => quote!(#value {}),
    }
}

fn emit_inner_shadows(names: &HygienicNames) -> TokenStream {
    let mut idents = vec![
        &names.value_param,
        &names.writer_param,
        &names.bytes_param,
        &names.admission_param,
        &names.raw_param,
        &names.rest_local,
        &names.observed_local,
        &names.slice_local,
        &names.decoded_local,
        &names.reason_param,
    ];
    idents.extend(names.field_locals.iter());
    quote! {
        #(
            #[allow(dead_code, non_snake_case)]
            fn #idents() {}
        )*
    }
}
