//! `#[derive(WorthBinaryValue)]`: the canonical column codec of a struct or
//! explicitly tagged enum, with its compile-time type fingerprint.

use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Error, Expr, ExprLit, Fields, Lit, Result};

use crate::attr::{refuse_on, Attrs};
use crate::codec::{impls, tag_width, Codec};
use crate::evolution::Layouts;
use crate::fields::{check_scalar, persisted};

const KEYS: &str = "name, version, structural, opaque(layout, max_bytes)";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if let Some(mut opaque) = attrs.group("opaque")? {
        opaque.restore(attrs.required("name", "an opaque value")?);
        attrs.finish(KEYS)?;
        return crate::opaque::emit(input, opaque);
    }
    // Question, effect, and shared derives share codec attributes with WorthBinaryValue.
    if let Some(subject) = attrs.take("subject")? {
        subject.path()?;
    }
    let _ = attrs.take("destination")?;
    let _ = attrs.take("operation")?;
    let _ = attrs.take("output")?;
    let (part, key_domain) = match &input.data {
        Data::Enum(data)
            if data
                .variants
                .iter()
                .all(|v| matches!(v.fields, Fields::Unit)) =>
        {
            let ident = &input.ident;
            let key_domain = if matches!(tag_width(&input), Ok(8)) {
                quote!(impl ::worth_query_decl::__macro::KeyDomain for #ident {})
            } else {
                TokenStream::new()
            };
            (
                quote!(impl ::worth_query_decl::__macro::__KeyRecord for #ident {}),
                key_domain,
            )
        }
        Data::Struct(_) | Data::Enum(_) | Data::Union(_) => {
            (TokenStream::new(), TokenStream::new())
        }
    };
    let structural = attrs.flag("structural")? || !part.is_empty();
    let namespace = attrs.name("acme.point")?;
    let version = attrs.version()?;
    let codec = emit_named(input, namespace, version, structural)?;
    attrs.finish(KEYS)?;
    Ok(quote!(#codec #part #key_domain))
}

/// The codec impls, taking `namespace` and `version` from `attrs`.
pub(crate) fn emit(input: DeriveInput, attrs: &mut Attrs) -> Result<TokenStream> {
    let namespace = attrs.name("acme.point")?;
    let version = attrs.version()?;
    emit_named(input, namespace, version, false)
}

pub(crate) fn emit_named(
    input: DeriveInput,
    namespace: String,
    version: u16,
    structural: bool,
) -> Result<TokenStream> {
    let codec = match &input.data {
        Data::Struct(data) => struct_codec(&input, &data.fields, namespace, version)?,
        Data::Enum(data) => enum_codec(&input, data, namespace, version)?,
        Data::Union(_) => {
            return Err(Error::new(
                input.ident.span(),
                "a WorthBinaryValue is a struct or an explicitly tagged enum",
            ))
        }
    };
    Ok(impls(input, codec, structural, false))
}

/// The fingerprint fold, minimum width, field bindings and constructor of
/// one enum variant's field list.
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
    for (index, field) in fields.iter().enumerate() {
        refuse_on(&field.attrs, "a binary value's field")?;
        check_scalar(&field.ty)?;
        let ty = &field.ty;
        let label = field
            .ident
            .as_ref()
            .map_or_else(|| index.to_string(), persisted);
        fingerprint.extend(quote!(.__derived_field(#label, <#ty as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT)));
        widths.push(quote!(<#ty as ::worth_query_decl::WorthBinaryValue>::MIN_WIRE_BYTES));
    }
    let width = quote! {{
        let mut width: usize = 0;
        // A sum past `usize` saturates, which the column bound then refuses.
        #(width = width.saturating_add(#widths);)*
        width
    }};
    let reads = fields.iter().map(|_| quote!(input.read()?));
    let construct = match fields {
        Fields::Named(named) => {
            let idents = named.named.iter().map(|field| &field.ident);
            quote!({ #(#idents: #reads),* })
        }
        Fields::Unnamed(_) => quote!(( #(#reads),* )),
        Fields::Unit => TokenStream::new(),
    };
    let (bindings, writes) = bindings(fields);
    Ok(Shape {
        fingerprint,
        width,
        bindings,
        writes,
        construct,
    })
}

/// The pattern binding each field of `fields`, and the writes of each in
/// declaration order.
fn bindings(fields: &Fields) -> (TokenStream, TokenStream) {
    let names: Vec<_> = (0..fields.len())
        .map(|index| format_ident!("field_{index}"))
        .collect();
    let bindings = match fields {
        Fields::Named(named) => {
            let idents = named.named.iter().map(|field| &field.ident);
            quote!({ #(#idents: #names),* })
        }
        Fields::Unnamed(_) => quote!(( #(#names),* )),
        Fields::Unit => TokenStream::new(),
    };
    (bindings, quote!(#(out.write(#names)?;)*))
}

/// Read requests and review entities encode their declared slots. In particular an AnswerRef
/// stays a named field, never a binary value usable inside an opaque container.
pub(crate) fn slot_codec(
    input: &DeriveInput,
    fields: &[crate::fields::Field],
    name: &str,
    version: u16,
) -> TokenStream {
    let names = fields.iter().map(|field| &field.ident);
    let row = quote!(<Self as ::worth_query_decl::lowering::WorthRow>);
    let invalid = quote!(::worth_query_decl::lowering::ValueError::NonCanonical {
        reason: "invalid row slots"
    });
    let codec = Codec {
        fingerprint: quote! {{
            let mut key = ::worth_query_decl::lowering::TypeFingerprint::__derived_new(#name, #version);
            let mut fields = #row::FIELDS;
            while let [field, rest @ ..] = fields {
                key = key.__derived_field(field.name(), field.identity());
                fields = rest;
            }
            key
        }},
        min_wire_bytes: quote!(<::std::vec::Vec<::core::option::Option<::worth_query_decl::lowering::Value>> as ::worth_query_decl::WorthBinaryValue>::MIN_WIRE_BYTES),
        encode: quote! {
            let slots = #row::into_slots(Self { #(#names: ::core::clone::Clone::clone(&self.#names)),* })
                .map_err(|_| #invalid)?;
            out.write(&slots)?;
        },
        decode: quote! {{
            let slots: ::std::vec::Vec<::core::option::Option<::worth_query_decl::lowering::Value>> = input.read()?;
            #row::from_slots(&slots).map_err(|_| #invalid)
        }},
        historical: TokenStream::new(),
    };
    crate::codec::value_impl(input, codec, &quote!(true))
}

pub(crate) fn projection_codec(
    input: &DeriveInput,
    name: String,
    version: u16,
) -> Result<TokenStream> {
    let Data::Struct(data) = &input.data else {
        return Err(Error::new(input.ident.span(), "expected a record"));
    };
    let mut fields = data.fields.clone();
    for field in &mut fields {
        field.attrs.clear();
    }
    let codec = struct_codec(input, &fields, name, version)?;
    Ok(crate::codec::value_impl(input, codec, &quote!(true)))
}

fn struct_codec(
    input: &DeriveInput,
    fields: &Fields,
    namespace: String,
    version: u16,
) -> Result<Codec> {
    if fields.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "a WorthBinaryValue must encode to at least one byte; a zero-sized type would let a length prefix claim unbounded work. Add a field, or use a `bool` flag where presence is the value",
        ));
    }
    let layouts = Layouts::parse(fields, namespace, version)?;
    let (bindings, writes) = bindings(fields);
    let construct = layouts.construct(version);
    Ok(Codec {
        fingerprint: layouts.fingerprint(version),
        min_wire_bytes: layouts.min_wire_bytes(),
        encode: quote! { let Self #bindings = self; #writes },
        decode: quote! { ::core::result::Result::Ok(Self #construct) },
        historical: layouts.historical(),
    })
}

fn enum_codec(
    input: &DeriveInput,
    data: &syn::DataEnum,
    namespace: String,
    version: u16,
) -> Result<Codec> {
    let repr = tag_width(input)?;
    if data.variants.is_empty() {
        return Err(Error::new(input.ident.span(), "a WorthBinaryValue enum needs at least one variant: a type with no values encodes to no bytes"));
    }
    let (write_tag, read_tag, tag_bytes) = match repr {
        8 => (quote!(write_tag_u8), quote!(read_tag_u8), 1usize),
        _ => (quote!(write_tag_u16), quote!(read_tag_u16), 2usize),
    };
    let mut fingerprint =
        quote!(::worth_query_decl::lowering::TypeFingerprint::__derived_new(#namespace, #version));
    let mut widths = Vec::new();
    let mut encode_arms = Vec::new();
    let mut decode_arms = Vec::new();
    for variant in &data.variants {
        refuse_on(&variant.attrs, "a binary value's variant")?;
        let tag = explicit_tag(variant, repr)?;
        let (name, literal) = (persisted(&variant.ident), Literal::u16_unsuffixed(tag));
        let tag_lit = tag_literal(variant, repr, tag)?;
        let Shape {
            fingerprint: fields,
            width,
            bindings,
            writes,
            construct,
        } = shape(&variant.fields)?;
        fingerprint.extend(quote!(.__derived_variant(#literal, #name) #fields));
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
                tag => ::core::result::Result::Err(::worth_query_decl::lowering::ValueError::UnknownTag { tag: ::core::convert::From::from(tag) }),
            }
        },
        historical: TokenStream::new(),
    })
}

/// `tag` as a literal of the declared width.
fn tag_literal(variant: &syn::Variant, repr: u8, tag: u16) -> Result<Literal> {
    if repr != 8 {
        return Ok(Literal::u16_suffixed(tag));
    }
    let narrow = u8::try_from(tag)
        .map_err(|_| Error::new(variant.ident.span(), "the tag does not fit #[repr(u8)]"))?;
    Ok(Literal::u8_suffixed(narrow))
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
