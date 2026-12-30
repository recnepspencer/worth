//! The impls every `WorthBinaryValue` derive emits around its codec: the
//! value codec itself, the derived-field marker and the atomic `FieldType`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{parse_quote, DeriveInput};

/// The `WorthBinaryValue` and `FieldType` impls of `input` around `codec`.
pub(crate) fn impls(mut input: DeriveInput, codec: Codec) -> TokenStream {
    // The marker carries no bounds, so a field type a parameter cannot
    // satisfy is reported against `FieldType`'s own bound.
    let marker = {
        let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
        let ident = &input.ident;
        quote!(impl #impl_generics ::worth_query_decl::__DerivedFieldMarker for #ident #ty_generics #where_clause {})
    };
    let params: Vec<_> = input
        .generics
        .type_params()
        .map(|param| param.ident.clone())
        .collect();
    let where_clause = input.generics.make_where_clause();
    for param in &params {
        where_clause
            .predicates
            .push(parse_quote!(#param: ::worth_query_decl::WorthBinaryValue));
    }
    let ident = &input.ident;
    // A concrete type's width bound is checked where it is declared, not
    // first where it is encoded.
    let bounded = input
        .generics
        .params
        .is_empty()
        .then(|| quote!(const _: usize = <#ident as ::worth_query_decl::WorthBinaryValue>::MIN_WIRE_BYTES;));
    // A stored field's identity is its Rust type's, so a type parameter of the
    // field impl must itself be a storable field type: `Pair<String>` is a
    // codec but not a column.
    let mut field_generics = input.generics.clone();
    let field_where = field_generics.make_where_clause();
    for param in &params {
        field_where
            .predicates
            .push(parse_quote!(#param: ::worth_query_decl::FieldType));
    }
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let (field_impl_generics, _, field_where_clause) = field_generics.split_for_impl();
    let is_enum = matches!(&input.data, syn::Data::Enum(_));
    let fields: Vec<_> = match &input.data {
        syn::Data::Struct(s) => s.fields.iter().collect(),
        syn::Data::Enum(e) => e.variants.iter().flat_map(|v| &v.fields).collect(),
        syn::Data::Union(_) => Vec::new(),
    };
    let types = fields.iter().map(|f| &f.ty);
    let Codec {
        fingerprint,
        min_wire_bytes,
        encode,
        decode,
        historical,
    } = codec;
    quote! {
        #bounded
        impl #impl_generics ::worth_query_decl::WorthBinaryValue for #ident #ty_generics #where_clause {
            const FINGERPRINT: ::worth_query_decl::TypeFingerprint = #fingerprint;
            const REFERENCES: ::worth_query_decl::References =
                if Self::FINGERPRINT.opaque_max_bytes().is_some() {
                    ::worth_query_decl::References::Unknown
                } else {
                    ::worth_query_decl::References::None #(.combine(<#types as ::worth_query_decl::WorthBinaryValue>::REFERENCES))*
                };
            const MIN_WIRE_BYTES: usize = {
                let width: usize = #min_wire_bytes;
                ::core::assert!(width >= 1, "a WorthBinaryValue must encode to at least one byte");
                ::core::assert!(
                    width <= ::worth_query_decl::MAX_COLUMN_BYTES,
                    "a WorthBinaryValue's minimum encoding exceeds the column bound; store large payloads in a BlobField"
                );
                width
            };
            fn encode(&self, out: &mut ::worth_query_decl::ColumnWriter) -> ::core::result::Result<(), ::worth_query_decl::ValueError> {
                #encode
                ::core::result::Result::Ok(())
            }
            fn decode(input: &mut ::worth_query_decl::ColumnReader<'_>) -> ::core::result::Result<Self, ::worth_query_decl::ValueError> {
                #decode
            }
            #historical
        }
        #marker
        impl #field_impl_generics ::worth_query_decl::FieldType for #ident #ty_generics #field_where_clause {
            const IS_ENUM: bool = #is_enum;
            const REFERENCE_CONTENT: ::worth_query_decl::References = <Self as ::worth_query_decl::WorthBinaryValue>::REFERENCES;
            const SHAPE: ::worth_query_decl::FieldShape = ::worth_query_decl::FieldShape::atomic()
                .holding(<Self as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT);
            const IDENTITY: ::worth_query_decl::TypeFingerprint = <Self as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT;
            fn to_value(self) -> ::core::result::Result<::worth_query_decl::Value, ::worth_query_decl::Error> {
                ::worth_query_decl::encode_atomic(&self)
            }
            fn from_value(value: &::worth_query_decl::Value) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                ::worth_query_decl::decode_atomic(value)
            }
        }
    }
}

pub(crate) struct Codec {
    /// The current layout's fingerprint expression.
    pub(crate) fingerprint: TokenStream,
    pub(crate) min_wire_bytes: TokenStream,
    pub(crate) encode: TokenStream,
    pub(crate) decode: TokenStream,
    /// An evolved struct's earlier layouts and their decoder.
    pub(crate) historical: TokenStream,
}
