//! `#[derive(WorthBinaryValue)]`: the canonical column codec of a struct or
//! explicitly tagged enum, with its compile-time type fingerprint.

use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use syn::{parse_quote, Data, DeriveInput, Error, Expr, ExprLit, Fields, Lit, Result};

use crate::attr::{refuse_on, Attrs};
use crate::fields::{check_scalar, persisted};

const KEYS: &str = "namespace, version";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let codec = emit(input, &mut attrs)?;
    attrs.finish(KEYS)?;
    Ok(codec)
}

/// The codec impls, taking `namespace` and `version` from `attrs`.
pub(crate) fn emit(input: DeriveInput, attrs: &mut Attrs) -> Result<TokenStream> {
    let namespace = attrs.name("namespace", "acme.point")?;
    let version = attrs.version()?;
    emit_named(input, namespace, version)
}

pub(crate) fn emit_named(
    mut input: DeriveInput,
    namespace: String,
    version: u16,
) -> Result<TokenStream> {
    let codec = match &input.data {
        Data::Struct(data) => struct_codec(&input, &data.fields)?,
        Data::Enum(data) => enum_codec(&input, data)?,
        Data::Union(_) => {
            return Err(Error::new(
                input.ident.span(),
                "a WorthBinaryValue is a struct or an explicitly tagged enum",
            ))
        }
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
    let Codec {
        fingerprint,
        min_wire_bytes,
        encode,
        decode,
    } = codec;
    Ok(quote! {
        #bounded
        impl #impl_generics ::worth_query_decl::WorthBinaryValue for #ident #ty_generics #where_clause {
            const FINGERPRINT: ::worth_query_decl::TypeFingerprint =
                ::worth_query_decl::TypeFingerprint::new(#namespace, #version) #fingerprint;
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
        }
        impl #field_impl_generics ::worth_query_decl::FieldType for #ident #ty_generics #field_where_clause {
            const SHAPE: ::worth_query_decl::FieldShape = ::worth_query_decl::FieldShape::atomic();
            const IDENTITY: ::worth_query_decl::TypeFingerprint = <Self as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT;
            fn to_value(self) -> ::core::result::Result<::worth_query_decl::Value, ::worth_query_decl::Error> {
                ::worth_query_decl::encode_atomic(&self)
            }
            fn from_value(value: &::worth_query_decl::Value) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                ::worth_query_decl::decode_atomic(value)
            }
        }
    })
}

struct Codec {
    fingerprint: TokenStream,
    min_wire_bytes: TokenStream,
    encode: TokenStream,
    decode: TokenStream,
}

/// The fingerprint fold, minimum width, field bindings and constructor of
/// one field list.
struct Shape {
    fingerprint: TokenStream,
    width: TokenStream,
    bindings: TokenStream,
    writes: TokenStream,
    construct: TokenStream,
}

fn shape(fields: &Fields) -> Result<Shape> {
    let mut fingerprint = TokenStream::new();
    let mut widths = Vec::new();
    let mut names = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        refuse_on(&field.attrs, "a binary value's field")?;
        check_scalar(&field.ty)?;
        let ty = &field.ty;
        let label = field
            .ident
            .as_ref()
            .map_or_else(|| index.to_string(), persisted);
        fingerprint.extend(
            quote!(.field(#label, <#ty as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT)),
        );
        widths.push(quote!(<#ty as ::worth_query_decl::WorthBinaryValue>::MIN_WIRE_BYTES));
        names.push(format_ident!("field_{index}"));
    }
    let width = quote! {{
        let mut width: usize = 0;
        // A sum past `usize` saturates, which the column bound then refuses.
        #(width = width.saturating_add(#widths);)*
        width
    }};
    let reads = names.iter().map(|_| quote!(input.read()?));
    let (bindings, construct) = match fields {
        Fields::Named(named) => {
            let idents: Vec<_> = named
                .named
                .iter()
                .map(|field| field.ident.clone())
                .collect();
            (
                quote!({ #(#idents: #names),* }),
                quote!({ #(#idents: #reads),* }),
            )
        }
        Fields::Unnamed(_) => (quote!(( #(#names),* )), quote!(( #(#reads),* ))),
        Fields::Unit => (TokenStream::new(), TokenStream::new()),
    };
    let writes = quote!(#(out.write(#names)?;)*);
    Ok(Shape {
        fingerprint,
        width,
        bindings,
        writes,
        construct,
    })
}

fn struct_codec(input: &DeriveInput, fields: &Fields) -> Result<Codec> {
    if fields.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "a WorthBinaryValue must encode to at least one byte; a zero-sized type would let a length prefix claim unbounded work. Add a field, or use a `bool` flag where presence is the value",
        ));
    }
    let Shape {
        fingerprint,
        width,
        bindings,
        writes,
        construct,
    } = shape(fields)?;
    Ok(Codec {
        fingerprint,
        min_wire_bytes: width,
        encode: quote! { let Self #bindings = self; #writes },
        decode: quote! { ::core::result::Result::Ok(Self #construct) },
    })
}

fn enum_codec(input: &DeriveInput, data: &syn::DataEnum) -> Result<Codec> {
    let repr = tag_width(input)?;
    if data.variants.is_empty() {
        return Err(Error::new(input.ident.span(), "a WorthBinaryValue enum needs at least one variant: a type with no values encodes to no bytes"));
    }
    let (write_tag, read_tag, tag_bytes) = match repr {
        8 => (quote!(write_tag_u8), quote!(read_tag_u8), 1usize),
        _ => (quote!(write_tag_u16), quote!(read_tag_u16), 2usize),
    };
    let mut fingerprint = TokenStream::new();
    let mut widths = Vec::new();
    let mut encode_arms = Vec::new();
    let mut decode_arms = Vec::new();
    for variant in &data.variants {
        refuse_on(&variant.attrs, "a binary value's variant")?;
        let tag = explicit_tag(variant, repr)?;
        let (name, literal) = (persisted(&variant.ident), Literal::u16_unsuffixed(tag));
        let tag_lit = if repr == 8 {
            let narrow = u8::try_from(tag).map_err(|_| {
                Error::new(variant.ident.span(), "the tag does not fit #[repr(u8)]")
            })?;
            Literal::u8_suffixed(narrow)
        } else {
            Literal::u16_suffixed(tag)
        };
        let Shape {
            fingerprint: fields,
            width,
            bindings,
            writes,
            construct,
        } = shape(&variant.fields)?;
        fingerprint.extend(quote!(.variant(#literal, #name) #fields));
        widths.push(width);
        let ident = &variant.ident;
        encode_arms.push(quote!(Self::#ident #bindings => { out.#write_tag(#tag_lit); #writes }));
        decode_arms.push(quote!(#tag_lit => ::core::result::Result::Ok(Self::#ident #construct),));
    }
    let min_wire_bytes = quote! {{
        let mut narrowest = usize::MAX;
        #(let width: usize = #widths; if width < narrowest { narrowest = width; })*
        #tag_bytes + narrowest
    }};
    Ok(Codec {
        fingerprint,
        min_wire_bytes,
        encode: quote! { match self { #(#encode_arms)* } },
        decode: quote! {
            match input.#read_tag()? {
                #(#decode_arms)*
                tag => ::core::result::Result::Err(::worth_query_decl::ValueError::UnknownTag { tag: ::core::convert::From::from(tag) }),
            }
        },
    })
}

/// The declared tag width, 8 or 16 bits; untagged enums are refused.
fn tag_width(input: &DeriveInput) -> Result<u8> {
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
        Error::new(
            input.ident.span(),
            "a WorthBinaryValue enum needs an explicit tag width: add #[repr(u8)] or #[repr(u16)] and give every variant an explicit tag (`Variant = 1`)",
        )
    })
}

pub(crate) fn explicit_tag(variant: &syn::Variant, width: u8) -> Result<u16> {
    let missing = || {
        Error::new(
            variant.ident.span(),
            format!(
                "variant `{}` needs an explicit tag (`{} = <tag>`): tags are persisted, so reordering variants never changes their bytes",
                variant.ident, variant.ident
            ),
        )
    };
    let Some((
        _,
        Expr::Lit(ExprLit {
            lit: Lit::Int(tag), ..
        }),
    )) = &variant.discriminant
    else {
        return Err(missing());
    };
    let value: u16 = tag.base10_parse()?;
    if width == 8 && value > u16::from(u8::MAX) {
        return Err(Error::new(tag.span(), "the tag does not fit #[repr(u8)]"));
    }
    Ok(value)
}
