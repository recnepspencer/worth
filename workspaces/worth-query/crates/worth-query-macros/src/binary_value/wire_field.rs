//! Nested fixed-width wire implementation for a derived binary value.
use super::hygiene::HygienicNames;
use crate::grammar::Header;
use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;

pub(super) fn emit_wire_field(
    header: &Header<'_>,
    names: &HygienicNames,
    aschema: &TokenStream,
    binding: &Ident,
) -> TokenStream {
    let name = header.ident;
    let (parameters, arguments, constraints) = header.split();
    let HygienicNames {
        delegate_struct,
        writer_param,
        bytes_param,
        admission_param,
        decoded_local,
        ..
    } = names;
    quote! {
        impl #parameters #aschema::DerivedBinaryWireField for #name #arguments #constraints {}

        impl #parameters #aschema::WorthBinaryWireField for #name #arguments #constraints {
            const WIRE_BYTES: usize = <#delegate_struct #arguments as #aschema::BinaryValueDelegate>::MAXIMUM_WIRE_BYTES;

            fn encode_binary_field(
                &self,
                #writer_param: &mut dyn #aschema::BinaryValueWriter,
            ) -> ::core::result::Result<(), #aschema::ValueCodecDenial> {
                <#binding #arguments as #aschema::ApplicationScalarValueBinding>::validate(self)
                    .map_err(|_| #aschema::ValueCodecDenial::Malformed)?;
                <#delegate_struct #arguments as #aschema::BinaryValueDelegate>::encode(self, #writer_param)
            }

            fn decode_binary_field(
                #bytes_param: &[u8],
                #admission_param: &mut #aschema::ValueDecodeAdmission<'_>,
            ) -> ::core::result::Result<Self, #aschema::ValueCodecDenial> {
                let #decoded_local = <#delegate_struct #arguments>::decode_fields(#bytes_param, #admission_param)?;
                <#binding #arguments as #aschema::ApplicationScalarValueBinding>::validate(&#decoded_local)
                    .map_err(|_| #aschema::ValueCodecDenial::Malformed)?;
                ::core::result::Result::Ok(#decoded_local)
            }
        }
    }
}
