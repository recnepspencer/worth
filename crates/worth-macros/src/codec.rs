//! The impls every `WorthBinaryValue` derive emits around its codec: the
//! value codec itself, the derived-field marker and the atomic `FieldType`.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{parse_quote, DeriveInput};

/// The `WorthBinaryValue` and `FieldType` impls of `input` around `codec`.
pub(crate) fn impls(
    mut input: DeriveInput,
    codec: Codec,
    structural: bool,
    opaque: bool,
) -> TokenStream {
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
            .push(parse_quote!(#param: ::worth_query_decl::lowering::FieldType));
    }

    let is_enum = matches!(&input.data, syn::Data::Enum(_));
    let is_struct = matches!(&input.data, syn::Data::Struct(_));
    let is_u8_fieldless_enum = matches!(
        &input.data,
        syn::Data::Enum(data) if data.variants.iter().all(|v| matches!(v.fields, syn::Fields::Unit))
    ) && matches!(tag_width(&input), Ok(8));
    let fields: Vec<_> = match &input.data {
        syn::Data::Struct(s) => s.fields.iter().collect(),
        syn::Data::Enum(e) => e.variants.iter().flat_map(|v| &v.fields).collect(),
        syn::Data::Union(_) => Vec::new(),
    };
    let types: Vec<_> = fields.iter().map(|f| &f.ty).collect();
    let binary_field_checks = if !opaque && params.is_empty() {
        let checks = fields.iter().map(|field| {
            let ty = &field.ty;
            quote_spanned! {ty.span()=>
                const _: () = {
                    #[allow(unused_imports)]
                    use ::worth_query_decl::__macro::__DerivedFallback as _;
                    ::core::assert!(
                        ::worth_query_decl::__macro::__DerivedProbe::<#ty>::ADMITTED_BINARY,
                        "unbounded `String`, `Arc<str>`, or raw `Vec<u8>` cannot be stored in a `WorthBinaryValue`; use `BoundedString<N>`, `Label<N>`, `#[derive(WorthScalar)]`, `InlineBytes<N>`, or `BlobField<T>`"
                    );
                };
            }
        });
        quote!(#(#checks)*)
    } else {
        TokenStream::new()
    };
    let storage = if structural {
        for field in fields.iter().filter(|_| !params.is_empty()) {
            let ty = &field.ty;
            field_where.predicates.push(
                syn::parse_quote_spanned!(ty.span()=> #ty: ::worth_query_decl::__macro::__DerivedValue),
            );
        }
        quote!(::worth_query_decl::lowering::Structural)
    } else {
        quote!(::worth_query_decl::lowering::Ordinary)
    };
    let checks = if structural && params.is_empty() {
        let checks = fields.iter().map(|field| {
            let ty = &field.ty;
            quote_spanned!(ty.span()=> check::<#ty>();)
        });
        quote!(const _: fn() = || { fn check<T: ::worth_query_decl::__macro::__DerivedValue>() {} #(#checks)* };)
    } else {
        TokenStream::new()
    };
    let (impl_generics, ty_generics, _) = input.generics.split_for_impl();
    let (field_impl_generics, _, field_where_clause) = field_generics.split_for_impl();
    let shape = if is_u8_fieldless_enum {
        quote!(::worth_query_decl::lowering::FieldShape::atomic()
            .key_domain()
            .holding(<Self as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT))
    } else {
        quote!(::worth_query_decl::lowering::FieldShape::atomic()
            .holding(<Self as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT))
    };
    let visit_self = is_struct
        .then(|| quote!(visit(<Self as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT);));
    let admitted_binary = if opaque {
        quote!(true)
    } else {
        quote! {{
            #[allow(unused_imports)]
            use ::worth_query_decl::__macro::__DerivedFallback as _;
            true #(&& ::worth_query_decl::__macro::__DerivedProbe::<#types>::ADMITTED_BINARY)*
        }}
    };
    let binary = value_impl(&input, codec, &admitted_binary);
    quote! {
        #bounded
        #binary_field_checks
        impl #impl_generics ::worth_query_decl::__macro::__SingleWorthRole for #ident #ty_generics {}
        #binary
        #checks
        impl #field_impl_generics ::worth_query_decl::__macro::__DerivedFieldMarker for #ident #ty_generics #field_where_clause {
            type Storage = #storage;
            const REFUSAL_EVIDENCE: bool = {
                use ::worth_query_decl::__macro::__DerivedFallback as _;
                <Self as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT.opaque_max_bytes().is_none()
                    #(&& ::worth_query_decl::__macro::__DerivedProbe::<#types>::REFUSAL_EVIDENCE)*
            };
            const DERIVED_STRUCT: bool = #is_struct;
            const ADMITTED_BINARY: bool = #admitted_binary;
            const CONTENT: ::worth_query_decl::__macro::__DerivedLayout = {
                use ::worth_query_decl::__macro::__DerivedFallback as _;
                if <Self as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT.opaque_max_bytes().is_some() {
                    ::worth_query_decl::__macro::__DerivedLayout::new(::worth_query_decl::lowering::References::Unknown)
                } else {
                    ::worth_query_decl::__macro::__DerivedLayout::new(::worth_query_decl::lowering::References::None)
                      #(.combine(::worth_query_decl::__macro::__DerivedProbe::<#types>::LAYOUT))*
                }
            };
            fn visit_derived_structs(visit: &mut dyn FnMut(::worth_query_decl::lowering::TypeFingerprint)) {
                #[allow(unused_imports)]
                use ::worth_query_decl::__macro::__DerivedFallback as _;
                #visit_self
                #(::worth_query_decl::__macro::__DerivedProbe::<#types>::visit_structs(visit);)*
            }
        }
        impl #field_impl_generics ::worth_query_decl::lowering::FieldType for #ident #ty_generics #field_where_clause {
            const IS_ENUM: bool = #is_enum;
            const SHAPE: ::worth_query_decl::lowering::FieldShape = #shape;
            const IDENTITY: ::worth_query_decl::lowering::TypeFingerprint = <Self as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT;
            fn to_value(self) -> ::core::result::Result<::worth_query_decl::lowering::Value, ::worth_query_decl::Error> {
                ::worth_query_decl::lowering::encode_atomic(&self)
            }
            fn from_value(value: &::worth_query_decl::lowering::Value) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                ::worth_query_decl::lowering::decode_atomic(value)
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

/// The declared tag width, 8 or 16 bits; untagged enums are refused.
pub(crate) fn tag_width(input: &DeriveInput) -> syn::Result<u8> {
    let mut width = None;
    for attr in input
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("repr"))
    {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("u8") {
                width = Some(8);
            } else if meta.path.is_ident("u16") {
                width = Some(16);
            }
            Ok(())
        })?;
    }
    width.ok_or_else(|| {
        syn::Error::new(
            input.ident.span(),
            "a WorthBinaryValue enum needs an explicit tag width: add #[repr(u8)] or #[repr(u16)] and give every variant an explicit tag (`Variant = 1`)",
        )
    })
}

pub(crate) fn value_impl(
    input: &DeriveInput,
    codec: Codec,
    admitted_binary: &TokenStream,
) -> TokenStream {
    let ident = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let Codec {
        fingerprint,
        min_wire_bytes,
        encode,
        decode,
        historical,
    } = codec;
    quote! {
        impl #impl_generics ::worth_query_decl::WorthBinaryValue for #ident #ty_generics #where_clause {
            const FINGERPRINT: ::worth_query_decl::lowering::TypeFingerprint = #fingerprint;
            const MIN_WIRE_BYTES: usize = {
                ::core::assert!(
                    #admitted_binary,
                    "unbounded `String`, `Arc<str>`, or raw `Vec<u8>` cannot be stored in a `WorthBinaryValue`"
                );
                let width: usize = #min_wire_bytes;
                ::core::assert!(width >= 1, "a WorthBinaryValue must encode to at least one byte");
                ::core::assert!(
                    width <= ::worth_query_decl::lowering::MAX_COLUMN_BYTES,
                    "a WorthBinaryValue's minimum encoding exceeds the column bound; store large payloads in a BlobField"
                );
                width
            };
            fn encode(&self, out: &mut ::worth_query_decl::lowering::ColumnWriter) -> ::core::result::Result<(), ::worth_query_decl::lowering::ValueError> {
                #encode
                ::core::result::Result::Ok(())
            }
            fn decode(input: &mut ::worth_query_decl::lowering::ColumnReader<'_>) -> ::core::result::Result<Self, ::worth_query_decl::lowering::ValueError> {
                #decode
            }
            #historical
        }
    }
}
