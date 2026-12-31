//! `#[derive(WorthScalar)]`: validated domain newtypes over `BoundedString<N>`
//! or `InlineBytes<N>` with a distinct type fingerprint, fallible constructor,
//! wire-decode validation, and index `KeyDomain` admission.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Error, Fields, Result, Type, Visibility};

use crate::attr::{refuse_on, Attrs};

const KEYS: &str = "name, version, max, check";

enum Backing {
    Text,
    Bytes,
}

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    if !input.generics.params.is_empty() {
        return Err(Error::new(
            input.generics.span(),
            "a WorthScalar is a concrete type; remove the generic parameters",
        ));
    }
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    let name = attrs.name("acme.sku")?;
    let version = attrs.version()?;
    let max: Option<(usize, proc_macro2::Span)> = match attrs.take("max")? {
        Some(entry) => {
            let value: usize = entry.int()?;
            if value == 0 {
                return Err(Error::new(entry.span(), "`max` must be at least 1"));
            }
            Some((value, entry.span()))
        }
        None => None,
    };
    let check = attrs
        .take("check")?
        .map(|entry| entry.path().cloned())
        .transpose()?;
    attrs.finish(KEYS)?;

    let (inner_ty, backing) = extract_inner(&input)?;
    let max_check = max.map(|(bound, span)| {
        quote_spanned! {span=>
            const _: () = ::core::assert!(
                #bound == <#inner_ty as ::worth_query_decl::__macro::__ScalarBacking>::MAX_BYTES,
                "`max` must match the inner BoundedString<N> or InlineBytes<N> bound"
            );
        }
    });

    let validate = match (&check, &backing) {
        (Some(rule), Backing::Text) => quote_spanned! {rule.span()=>
            ::worth_query_decl::__macro::__ScalarCheck::into_scalar_result(
                #rule(inner.as_str()),
                #name,
            )?;
        },
        (Some(rule), Backing::Bytes) => quote_spanned! {rule.span()=>
            ::worth_query_decl::__macro::__ScalarCheck::into_scalar_result(
                #rule(inner.as_bytes()),
                #name,
            )?;
        },
        (None, Backing::Text | Backing::Bytes) => TokenStream::new(),
    };

    let inherent = match backing {
        Backing::Text => quote! {
            #[allow(dead_code)]
            impl #ident {
                pub const MAX_BYTES: usize =
                    <#inner_ty as ::worth_query_decl::__macro::__ScalarBacking>::MAX_BYTES;

                pub fn new(
                    text: impl ::core::convert::AsRef<str>,
                ) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                    let inner = <#inner_ty>::new(text.as_ref())?;
                    Self::validate_inner(inner).map_err(::worth_query_decl::Error::from)
                }

                pub fn as_str(&self) -> &str {
                    self.0.as_str()
                }

                fn validate_inner(
                    inner: #inner_ty,
                ) -> ::core::result::Result<Self, ::worth_query_decl::lowering::ValueError> {
                    #validate
                    ::core::result::Result::Ok(Self(inner))
                }
            }
        },
        Backing::Bytes => quote! {
            #[allow(dead_code)]
            impl #ident {
                pub const MAX_BYTES: usize =
                    <#inner_ty as ::worth_query_decl::__macro::__ScalarBacking>::MAX_BYTES;

                pub fn new(
                    bytes: impl ::core::convert::AsRef<[u8]>,
                ) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                    let inner = <#inner_ty>::new(bytes.as_ref())?;
                    Self::validate_inner(inner).map_err(::worth_query_decl::Error::from)
                }

                pub fn as_bytes(&self) -> &[u8] {
                    self.0.as_bytes()
                }

                fn validate_inner(
                    inner: #inner_ty,
                ) -> ::core::result::Result<Self, ::worth_query_decl::lowering::ValueError> {
                    #validate
                    ::core::result::Result::Ok(Self(inner))
                }
            }
        },
    };

    Ok(quote! {
        #max_check
        #inherent
        impl ::worth_query_decl::__macro::__SingleWorthRole for #ident {}
        impl ::worth_query_decl::__macro::KeyDomain for #ident {}
        impl ::worth_query_decl::__macro::__KeyRecord for #ident {}
        impl ::worth_query_decl::WorthBinaryValue for #ident {
            const FINGERPRINT: ::worth_query_decl::lowering::TypeFingerprint =
                ::worth_query_decl::lowering::TypeFingerprint::__derived_new(#name, #version)
                    .__derived_field(
                        "value",
                        <#inner_ty as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT,
                    );
            const MIN_WIRE_BYTES: usize =
                <#inner_ty as ::worth_query_decl::WorthBinaryValue>::MIN_WIRE_BYTES;

            fn encode(
                &self,
                out: &mut ::worth_query_decl::lowering::ColumnWriter,
            ) -> ::core::result::Result<(), ::worth_query_decl::lowering::ValueError> {
                <#inner_ty as ::worth_query_decl::WorthBinaryValue>::encode(&self.0, out)
            }

            fn decode(
                input: &mut ::worth_query_decl::lowering::ColumnReader<'_>,
            ) -> ::core::result::Result<Self, ::worth_query_decl::lowering::ValueError> {
                let inner = <#inner_ty as ::worth_query_decl::WorthBinaryValue>::decode(input)?;
                Self::validate_inner(inner)
            }
        }
        impl ::worth_query_decl::__macro::__DerivedFieldMarker for #ident {
            type Storage = ::worth_query_decl::lowering::Structural;
            const REFUSAL_EVIDENCE: bool = true;
            const DERIVED_STRUCT: bool = false;
            const CONTENT: ::worth_query_decl::__macro::__DerivedLayout =
                ::worth_query_decl::__macro::__DerivedLayout::new(
                    ::worth_query_decl::lowering::References::None,
                );
        }
        impl ::worth_query_decl::lowering::FieldType for #ident {
            const SHAPE: ::worth_query_decl::lowering::FieldShape =
                <#inner_ty as ::worth_query_decl::lowering::FieldType>::SHAPE
                    .key_domain()
                    .holding(<Self as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT);
            const IDENTITY: ::worth_query_decl::lowering::TypeFingerprint =
                <Self as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT;

            fn to_value(
                self,
            ) -> ::core::result::Result<::worth_query_decl::lowering::Value, ::worth_query_decl::Error> {
                <#inner_ty as ::worth_query_decl::lowering::FieldType>::to_value(self.0)
            }

            fn from_value(
                value: &::worth_query_decl::lowering::Value,
            ) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                let inner = <#inner_ty as ::worth_query_decl::lowering::FieldType>::from_value(value)?;
                Self::validate_inner(inner).map_err(::worth_query_decl::Error::from)
            }
        }
    })
}

fn extract_inner(input: &DeriveInput) -> Result<(&Type, Backing)> {
    let shape_error = || {
        Error::new(
            input.ident.span(),
            "a WorthScalar is a tuple newtype over BoundedString<N> or InlineBytes<N>: write `pub struct Sku(BoundedString<32>);`",
        )
    };
    let Data::Struct(data) = &input.data else {
        return Err(shape_error());
    };
    let Fields::Unnamed(fields) = &data.fields else {
        return Err(shape_error());
    };
    if fields.unnamed.len() != 1 {
        return Err(shape_error());
    }
    let Some(field) = fields.unnamed.first() else {
        return Err(shape_error());
    };
    if !matches!(field.vis, Visibility::Inherited) {
        return Err(Error::new(
            field.vis.span(),
            "a WorthScalar's inner field must be private so every value passes validation",
        ));
    }
    refuse_on(&field.attrs, "a WorthScalar's inner field")?;
    let Type::Path(path) = &field.ty else {
        return Err(shape_error());
    };
    let backing = match path
        .path
        .segments
        .last()
        .map(|s| s.ident.to_string())
        .as_deref()
    {
        Some("BoundedString") => Backing::Text,
        Some("InlineBytes") => Backing::Bytes,
        _ => return Err(shape_error()),
    };
    Ok((&field.ty, backing))
}
