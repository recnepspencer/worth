//! Nested fixed-width wire implementation for a derived binary value.
use super::hygiene::HygienicNames;
use proc_macro2::TokenStream;
use quote::quote;

pub(super) fn emit_wire_field(names: &HygienicNames, aschema: &TokenStream) -> TokenStream {
    let HygienicNames {
        value_alias,
        binding_alias,
        delegate_struct,
        wire_bytes_const,
        writer_param,
        bytes_param,
        admission_param,
        decoded_local,
        ..
    } = names;
    quote! {
        impl #aschema::DerivedBinaryWireField for #value_alias {}

        impl #aschema::WorthBinaryWireField for #value_alias {
            const WIRE_BYTES: usize = #wire_bytes_const;

            fn encode_binary_field(
                &self,
                #writer_param: &mut dyn #aschema::BinaryValueWriter,
            ) -> ::core::result::Result<(), #aschema::ValueCodecDenial> {
                <#binding_alias as #aschema::ApplicationScalarValueBinding>::validate(self)
                    .map_err(|_| #aschema::ValueCodecDenial::Malformed)?;
                <#delegate_struct as #aschema::BinaryValueDelegate>::encode(self, #writer_param)
            }

            fn decode_binary_field(
                #bytes_param: &[u8],
                #admission_param: &mut #aschema::ValueDecodeAdmission<'_>,
            ) -> ::core::result::Result<Self, #aschema::ValueCodecDenial> {
                let #decoded_local = #delegate_struct::decode_fields(#bytes_param, #admission_param)?;
                <#binding_alias as #aschema::ApplicationScalarValueBinding>::validate(&#decoded_local)
                    .map_err(|_| #aschema::ValueCodecDenial::Malformed)?;
                ::core::result::Result::Ok(#decoded_local)
            }
        }
    }
}
