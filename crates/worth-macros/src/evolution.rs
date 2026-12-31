//! Additive evolution of a derived struct: `#[worth(since = N)]` appends a
//! field in version `N`, and every earlier layout from the base stays
//! admissible with that field filled from `Default` or `default = "path"`.
//!
//! Layout `k` holds exactly the fields with `since <= k` (a field without
//! `since` is a base field) and is fingerprinted as the struct was at
//! version `k`: the same namespace and fold, framed once it holds an
//! evolved field. So the bytes an earlier build wrote keep their tag. The
//! base layout is the version just before the first `since`: a version
//! below it may have been a breaking change, so its bytes stay refused.

use proc_macro2::{Literal, TokenStream};
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Error, Fields, Path, Result};

use crate::attr::{Attrs, Entry};
use crate::fields::{check_scalar, persisted};

const KEYS: &str = "since = <version>, default = \"path::to_fn\"";

/// The version that added one field, and how an earlier layout fills it.
struct Added {
    since: u16,
    default: Option<Path>,
}

/// The fields of a struct with the version each was added in.
pub(crate) struct Layouts<'a> {
    fields: &'a Fields,
    added: Vec<Added>,
    namespace: String,
    version: u16,
}

impl<'a> Layouts<'a> {
    /// Reads and checks every field's `since` and `default`: `since` is
    /// `2..=version`, evolved fields trail every version-1 field in
    /// non-decreasing order, and `default` names a field's filler only
    /// where the field has `since`.
    pub(crate) fn parse(fields: &'a Fields, namespace: String, version: u16) -> Result<Self> {
        let mut added: Vec<Added> = Vec::new();
        for field in fields {
            check_scalar(&field.ty)?;
            let mut attrs = Attrs::parse(&field.attrs, field.span())?;
            let since = attrs.take("since")?;
            let default = attrs.take("default")?;
            attrs.finish(KEYS)?;
            let previous = added.last().map_or(1, |field| field.since);
            let Some(since) = since else {
                if let Some(default) = default {
                    return Err(Error::new(
                        default.span(),
                        "`default` fills a field added in a later version; add `since = <version>` beside it",
                    ));
                }
                if previous > 1 {
                    return Err(Error::new(
                        field.span(),
                        "a field without `since` follows an evolved field: evolution appends fields, so every version-1 field comes first",
                    ));
                }
                added.push(Added {
                    since: 1,
                    default: None,
                });
                continue;
            };
            let span = since.span();
            let since: u16 = since.int()?;
            if since < 2 || since > version {
                return Err(Error::new(
                    span,
                    format!("`since` is a version from 2 to the struct's version {version}; raise `version` when appending a field"),
                ));
            }
            if since < previous {
                return Err(Error::new(
                    span,
                    format!("`since = {since}` follows a field added in version {previous}: append evolved fields in version order"),
                ));
            }
            let default = default.as_ref().map(default_path).transpose()?;
            added.push(Added { since, default });
        }
        Ok(Self {
            fields,
            added,
            namespace,
            version,
        })
    }

    /// Whether any field was appended after version 1.
    pub(crate) fn evolved(&self) -> bool {
        self.added.iter().any(|field| field.since > 1)
    }

    /// The fingerprint of layout `version`: the struct as it was then.
    pub(crate) fn fingerprint(&self, version: u16) -> TokenStream {
        let namespace = &self.namespace;
        let mut fold = quote!(::worth_query_decl::lowering::TypeFingerprint::__derived_new(#namespace, #version));
        let mut since = Vec::new();
        for (index, (field, added)) in self.fields.iter().zip(&self.added).enumerate() {
            if added.since > version {
                continue;
            }
            since.push(added.since);
            let ty = &field.ty;
            let label = field
                .ident
                .as_ref()
                .map_or_else(|| index.to_string(), persisted);
            fold.extend(quote!(.__derived_field(#label, <#ty as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT)));
        }
        if since.iter().any(|&since| since > 1) {
            fold.extend(quote!(.__derived_framed(&[#(#since),*])));
        }
        fold
    }

    /// The fewest bytes a value encodes to: for an evolved struct, its
    /// frame around the version-1 fields, the narrowest layout it admits.
    pub(crate) fn min_wire_bytes(&self) -> TokenStream {
        let widths = self
            .fields
            .iter()
            .zip(&self.added)
            .filter(|(_, added)| added.since == 1)
            .map(|(field, _)| {
                let ty = &field.ty;
                quote!(<#ty as ::worth_query_decl::WorthBinaryValue>::MIN_WIRE_BYTES)
            });
        let frame = if self.evolved() {
            quote!(::worth_query_decl::lowering::ColumnWriter::FRAME_BYTES)
        } else {
            quote!(0)
        };
        quote! {{
            let mut width: usize = #frame;
            // A sum past `usize` saturates, which the column bound then refuses.
            #(width = width.saturating_add(#widths);)*
            width
        }}
    }

    /// The constructor reading layout `version`, filling later fields.
    pub(crate) fn construct(&self, version: u16) -> TokenStream {
        let values = self.fields.iter().zip(&self.added).map(|(field, added)| {
            if added.since <= version {
                return quote!(input.read()?);
            }
            let ty = &field.ty;
            match &added.default {
                Some(path) => quote_spanned!(path.span()=> #path()),
                None => quote_spanned!(ty.span()=> <#ty as ::core::default::Default>::default()),
            }
        });
        match self.fields {
            Fields::Named(named) => {
                let idents = named.named.iter().map(|field| &field.ident);
                quote!({ #(#idents: #values),* })
            }
            Fields::Unnamed(_) => quote!(( #(#values),* )),
            Fields::Unit => TokenStream::new(),
        }
    }

    /// `ADMITTED_HISTORICAL` and `decode_layout` for an evolved struct:
    /// every layout from the base to `version - 1`, each read by its own
    /// constructor.
    pub(crate) fn historical(&self) -> TokenStream {
        let first = self
            .added
            .iter()
            .map(|field| field.since)
            .find(|&since| since > 1);
        let Some(first) = first else {
            return TokenStream::new();
        };
        let earlier: Vec<u16> = (first - 1..self.version).collect();
        let fingerprints = earlier.iter().map(|&version| self.fingerprint(version));
        let arms = earlier.iter().map(|&version| {
            let construct = self.construct(version);
            let tag = Literal::u16_suffixed(version);
            quote!(#tag => ::core::result::Result::Ok(Self #construct),)
        });
        quote! {
            const ADMITTED_HISTORICAL: &'static [(u16, ::worth_query_decl::lowering::TypeFingerprint)] =
                &[#((#earlier, #fingerprints)),*];
            fn decode_layout(input: &mut ::worth_query_decl::lowering::ColumnReader<'_>, version: u16) -> ::core::result::Result<Self, ::worth_query_decl::lowering::ValueError> {
                match version {
                    #(#arms)*
                    version => ::core::result::Result::Err(::worth_query_decl::lowering::ValueError::UnsupportedVersion { version }),
                }
            }
        }
    }
}

/// The function `default = "path"` names.
fn default_path(entry: &Entry) -> Result<Path> {
    let text = entry.str()?;
    syn::parse_str(&text).map_err(|_| {
        Error::new(
            entry.span(),
            format!("`default = \"{text}\"` names a function path such as `defaults::zero`"),
        )
    })
}
