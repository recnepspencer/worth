//! Emits the application binding and its default scalar selection.
use super::grammar::BinaryValueDeclaration;
use super::hygiene::HygienicNames;
use super::wire_field::emit_wire_field;
use crate::facade_paths::declaration;
use crate::grammar::Header;
use proc_macro2::TokenStream;
use quote::quote;
use syn::DeriveInput;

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
        value_param,
        admission_param,
        raw_param,
        decoded_local,
        reason_param,
        ..
    } = &names;

    let identity = &spec.identity;
    let unit_expr = spec.unit.as_ref().map_or_else(
        || quote!(::core::option::Option::None),
        |u| quote!(::core::option::Option::Some(#aschema::ApplicationUnitIdentity::declared(#u))),
    );
    let frame_expr = spec.frame.as_ref().map_or_else(
        || quote!(::core::option::Option::None),
        |f| quote!(::core::option::Option::Some(#aschema::ApplicationFrameIdentity::declared(#f))),
    );

    let delegate_type = quote!(#aschema::DerivedBinaryDelegate<#value_type>);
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

    let inner_shadows = emit_inner_shadows(&names);
    let wire_field = emit_wire_field(&header, spec, &names, &aschema);

    let doc = format!("Canonical binary value binding for `{ident}`.");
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
                #wire_field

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

fn emit_inner_shadows(names: &HygienicNames) -> TokenStream {
    let mut idents = vec![
        &names.value_param,
        &names.writer_param,
        &names.admission_param,
        &names.raw_param,
        &names.reader_param,
        &names.tag_local,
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
