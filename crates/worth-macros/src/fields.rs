//! Declared fields: the scalar policy every authoritative field obeys, and
//! the row descriptor and typed handles emitted for them.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{
    Data, DeriveInput, Error, Fields, GenericArgument, Ident, PathArguments, Result, Type,
    Visibility,
};

use crate::attr::Attrs;

mod authority;

pub(crate) fn snake_to_pascal(ident: &Ident) -> Ident {
    let raw = ident.to_string();
    let trimmed = raw.strip_prefix("r#").unwrap_or(&raw);
    let mut out = String::with_capacity(trimmed.len());
    for part in trimmed.split('_').filter(|s| !s.is_empty()) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() {
        out.push_str("Rule");
    }
    format_ident!("{out}", span = ident.span())
}

/// One named field of a declaration struct.
pub(crate) struct Field {
    pub(crate) ident: Ident,
    pub(crate) ty: Type,
    pub(crate) vis: Visibility,
    pub(crate) attrs: Attrs,
    /// Declared sensitive or gated by a capability: a reader may be
    /// refused it.
    pub(crate) gated: bool,
    pub(crate) packed: bool,
    pub(crate) address: bool,
    pub(crate) follow: bool,
    pub(crate) standing_for: Option<usize>,
    pub(crate) named: Option<TokenStream>,
    pub(crate) fk_link: Option<TokenStream>,
}

/// The named fields of a struct (none for a unit struct), refusing enums,
/// unions, tuple structs and generic declarations.
pub(crate) fn named_fields(input: &DeriveInput, what: &str) -> Result<Vec<Field>> {
    let fields = record_fields(input, what)?;
    for field in &fields {
        check_scalar(&field.ty)?;
    }
    Ok(fields)
}

/// A serialized response record need not satisfy the storage policy.
pub(crate) fn record_fields(input: &DeriveInput, what: &str) -> Result<Vec<Field>> {
    if !input.generics.params.is_empty() {
        return Err(Error::new(
            input.generics.span(),
            format!("a {what} is a concrete type; remove the generic parameters"),
        ));
    }
    let Data::Struct(data) = &input.data else {
        return Err(Error::new(
            input.ident.span(),
            format!("a {what} is declared on a struct"),
        ));
    };
    let fields = match &data.fields {
        Fields::Named(fields) => fields.named.iter().collect(),
        Fields::Unit => Vec::new(),
        Fields::Unnamed(fields) => {
            return Err(Error::new(
                fields.span(),
                format!("a {what} names its fields; use a struct with named fields"),
            ));
        }
    };
    fields
        .into_iter()
        .map(|field| {
            let ident = field
                .ident
                .clone()
                .ok_or_else(|| Error::new(field.span(), format!("a {what} names its fields")))?;
            Ok(Field {
                ident,
                ty: field.ty.clone(),
                vis: field.vis.clone(),
                attrs: Attrs::parse(&field.attrs, field.span())?,
                gated: false,
                packed: false,
                address: false,
                follow: false,
                standing_for: None,
                named: None,
                fk_link: None,
            })
        })
        .collect()
}

/// Rule A.1: an authoritative field holds a canonical, bounded type. Each
/// refusal names the replacement.
pub(crate) fn check_scalar(ty: &Type) -> Result<()> {
    match ty {
        Type::Path(path) => {
            let Some(last) = path.path.segments.last() else {
                return Ok(());
            };
            let name = last.ident.to_string();
            let refusal = match name.as_str() {
                "f64" => Some("raw `f64` has no canonical encoding (NaN payloads, signed zero); use `CanonicalF64`"),
                "f32" => Some("raw `f32` has no canonical encoding (NaN payloads, signed zero); use `CanonicalF32`"),
                "String" => Some("unbounded `String` cannot be stored; use `BoundedString<N>` with an explicit byte bound"),
                "Arc" if is_single_ident(&last.arguments, "str") => Some("unbounded `Arc<str>` cannot be stored; use `BoundedString<N>`, `Label<N>`, or `#[derive(WorthScalar)]`"),
                "Vec" if is_single_ident(&last.arguments, "u8") => Some(
                    "raw `Vec<u8>` cannot be stored; use `InlineBytes<N>` for small inline bytes, `BlobField<T>` for large payloads, or a `#[worth(opaque(..))]` newtype for a namespaced payload",
                ),
                _ => None,
            };
            if let Some(message) = refusal {
                return Err(Error::new(ty.span(), message));
            }
            if let PathArguments::AngleBracketed(args) = &last.arguments {
                for arg in &args.args {
                    if let GenericArgument::Type(inner) = arg {
                        check_scalar(inner)?;
                    }
                }
            }
            Ok(())
        }
        Type::Array(array) => check_scalar(&array.elem),
        Type::Tuple(tuple) => tuple.elems.iter().try_for_each(check_scalar),
        Type::Group(group) => check_scalar(&group.elem),
        Type::Paren(paren) => check_scalar(&paren.elem),
        Type::FnPtr(_)
        | Type::ImplTrait(_)
        | Type::Infer(_)
        | Type::Macro(_)
        | Type::Never(_)
        | Type::Ptr(_)
        | Type::Reference(_)
        | Type::Slice(_)
        | Type::TraitObject(_)
        | Type::Verbatim(_) => Ok(()),
        // `Type` is non-exhaustive: a form syn adds later holds no field
        // type this policy knows to refuse.
        _ => Ok(()),
    }
}

fn is_single_ident(arguments: &PathArguments, target: &str) -> bool {
    let PathArguments::AngleBracketed(args) = arguments else {
        return false;
    };
    matches!(args.args.first(), Some(GenericArgument::Type(Type::Path(inner))) if inner.path.is_ident(target))
}

/// Whether `ty` is raw `Vec<u8>`: refused as a field, held only by a
/// newtype declared `#[worth(opaque(..))]`.
pub(crate) fn is_raw_bytes(ty: &Type) -> bool {
    let Type::Path(path) = ty else {
        return false;
    };
    path.path
        .segments
        .last()
        .is_some_and(|last| last.ident == "Vec" && is_single_ident(&last.arguments, "u8"))
}

/// The persisted name of a field or variant: its identifier without `r#`.
pub(crate) fn persisted(ident: &Ident) -> String {
    ident.unraw().to_string()
}

/// `field_name` as an associated constant name: `FIELD_NAME`.
pub(crate) fn constant(ident: &Ident) -> Ident {
    format_ident!(
        "{}",
        persisted(ident).to_ascii_uppercase(),
        span = ident.span()
    )
}

/// The position of the field called `name`, or a diagnostic listing them.
pub(crate) fn position(fields: &[Field], name: &syn::Path) -> Result<u16> {
    let found = name
        .get_ident()
        .and_then(|ident| fields.iter().position(|field| field.ident == *ident));
    match found {
        Some(index) => declared_index(index, name.span()),
        None => {
            let known: Vec<_> = fields.iter().map(|field| persisted(&field.ident)).collect();
            Err(Error::new(
                name.span(),
                format!(
                    "no field `{}`; declared fields: {}",
                    quote!(#name),
                    known.join(", ")
                ),
            ))
        }
    }
}

/// The `u16` position a declaration records for field `index`, refusing a
/// row with more fields than that position can address.
pub(crate) fn declared_index(index: usize, span: proc_macro2::Span) -> Result<u16> {
    u16::try_from(index).map_err(|_| {
        Error::new(
            span,
            format!(
                "field {index} is past the {} fields a row can declare",
                u16::MAX
            ),
        )
    })
}

/// The merge calls a field's `merge = "lww" | "additive_set" |
/// "prefer_richer"`, `manual`, `manual_when = "..."` and
/// `resolved_by = Abilities::Variant` attributes ask for.
fn manual(attrs: &mut Attrs, field_ty: &syn::Type) -> Result<TokenStream> {
    let mut calls = TokenStream::new();
    if let Some(entry) = attrs.take("merge")? {
        let (law, span) = (entry.str()?, entry.span());
        calls.extend(match law.as_str() {
            "lww" => quote!(.merged(::worth_query_decl::lowering::MergeLaw::LastWriterWins)),
            "prefer_richer" => {
                quote!(.merged(::worth_query_decl::lowering::MergeLaw::PreferRicher))
            }
            "additive_set" => quote_spanned! {field_ty.span()=>
                .additive_set(::worth_query_decl::lowering::SetMembers::of::<#field_ty>())
            },
            _ => {
                return Err(Error::new(
                    span,
                    "merge is `lww`, `additive_set` or `prefer_richer`",
                ))
            }
        });
        if attrs.has("manual") || attrs.has("manual_when") || attrs.has("resolved_by") {
            return Err(Error::new(
                span,
                "a field merges by one law: either `merge = ..` or manual resolution",
            ));
        }
    }
    if attrs.flag("manual")? {
        calls.extend(quote!(.manual()));
    }
    if let Some(entry) = attrs.take("manual_when")? {
        let expression = entry.str()?;
        calls.extend(quote!(.manual_when(#expression)));
    }
    if let Some(entry) = attrs.take("resolved_by")? {
        let id = crate::ability_expr::domain_id(entry.path()?)?;
        calls.extend(quote!(.resolved_by(#id)));
    }
    Ok(calls)
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum RowMode {
    Stored,
    HomeEntity,
    Record,
    Settled,
    Action,
}

/// `impl WorthRow` plus one typed `FieldRef` constant per field.
pub(crate) fn emit_row(
    input: &DeriveInput,
    name: &str,
    version: u16,
    fields: &mut [Field],
    mode: RowMode,
) -> Result<TokenStream> {
    let (ty, row_vis) = (&input.ident, &input.vis);
    let settled = mode == RowMode::Settled;
    let allow_authority = mode == RowMode::Stored;
    let kind = if settled {
        quote!(::worth_query_decl::lowering::Settled)
    } else {
        quote!(())
    };
    let mut decls = Vec::new();
    let mut standings = Vec::new();
    let mut placeholders = Vec::new();
    let mut handles = Vec::new();
    let mut checks = Vec::new();
    let mut reads = Vec::new();
    let mut writes = Vec::new();
    let mut writable = Vec::new();
    for (index, field) in fields.iter_mut().enumerate() {
        let field_ty = &field.ty;
        if mode == RowMode::Action
            && let Type::Path(path) = field_ty
            && path
                .path
                .segments
                .last()
                .is_some_and(|s| s.ident == "StagedBlobId")
        {
            let ident = &field.ident;
            let name = persisted(ident);
            let wire = wire(&mut field.attrs)?;
            std::mem::replace(&mut field.attrs, Attrs::empty(ident.span())).finish("wire")?;
            decls.push(quote!(::worth_query_decl::lowering::FieldDecl::atomic_input::<::worth_query_host::StagedBlobId>(#name)#wire));
            reads.push(
                quote!(#ident:slots.atomic_input::<::worth_query_host::StagedBlobId>(#index)?),
            );
            writes.push(quote!(Some(::worth_query_decl::lowering::encode_atomic(&self.#ident)?)));
            continue;
        }
        let sensitive = field.attrs.flag("sensitive")?;
        let capability = field.attrs.take("capability")?;
        let mut merging = manual(&mut field.attrs, &field.ty)?;
        if let Some(binding) = &field.named {
            merging.extend(binding.clone());
        }
        if let Some(source) = field.standing_for {
            merging.extend(quote!(.standing_for(#source)));
        }
        merging.extend(wire(&mut field.attrs)?);
        if field.attrs.flag("cross_partition")? {
            merging.extend(quote!(.cross_partition()));
        }
        if let Some(entry) = field.attrs.take("link")? {
            let relation = entry.path()?;
            merging.extend(quote!(.link::<#relation>()));
        } else if let Some(relation) = &field.fk_link {
            merging.extend(quote!(.link::<#relation>()));
        }
        if let Some(entry) = field.attrs.take("weak_ref")? {
            let reason = entry.str()?;
            merging.extend(quote!(.weak_ref(#reason)));
        }
        if let Some(entry) = field.attrs.take("snapshot")? {
            let reason = entry.str()?;
            merging.extend(quote!(.snapshot(#reason)));
        }
        if field.attrs.flag("public_projection")? {
            merging.extend(quote!(.public_projection()));
        }
        let derived = field.attrs.take("derived")?.map(|e| e.str()).transpose()?;
        if let Some(expression) = &derived {
            merging.extend(quote!(.derived(#expression)));
        }
        let declared = declared_index(index, field.ident.span())?;
        let marker = field_marker(ty, &field.ident);
        if field.address {
            merging.extend(quote!(.address()));
        }
        let can_write = !field.address
            && !matches!(mode, RowMode::Action | RowMode::Record)
            && !settled
            && !field.packed
            && derived.is_none()
            && field.standing_for.is_none();
        let auth = authority::emit(
            ty,
            field_ty,
            &marker,
            &mut field.attrs,
            can_write,
            allow_authority,
        )?;
        merging.extend(auth.decl_calls);
        let attrs = std::mem::replace(&mut field.attrs, Attrs::empty(field.ident.span()));
        attrs.finish(
            "sensitive, capability = Abilities::Variant, merge = \"lww\" | \"additive_set\" | \"prefer_richer\", manual, manual_when = \"expression\", resolved_by = Abilities::Variant, cross_partition, link, weak_ref, snapshot = \"reason\", public_projection, derived = \"expression\", written_by(..), initial = expr",
        )?;
        let field_name = persisted(&field.ident);
        let disclosure = match (sensitive, capability) {
            (true, Some(entry)) => {
                return Err(syn::Error::new(
                    entry.span(),
                    "a field is either sensitive or gated by a capability, not both",
                ))
            }
            (true, None) => Some(quote!(.sensitive())),
            (false, Some(entry)) => {
                let id = crate::ability_expr::domain_id(entry.path()?)?;
                Some(quote!(.capability(#id)))
            }
            (false, None) => None,
        };
        field.gated = disclosure.is_some();
        let check_name =
            (mode != RowMode::Action).then(|| quote_spanned!(field_ty.span()=> .check_name()));
        decls.push(quote_spanned! {field_ty.span()=>
            ::worth_query_decl::lowering::FieldDecl::of::<#field_ty>(#field_name) #disclosure #merging #check_name
        });
        if field.follow {
            let standing = format!("{field_name}_standing");
            standings.push(quote! {
                ::worth_query_decl::lowering::FieldDecl::of::<<#field_ty as ::worth_query_decl::lowering::NameField>::Standing>(#standing)
                    #disclosure .standing_for(#index).check_name()
            });
            // Only the host writes the standing of a followed name.
            placeholders.push(quote!(::core::option::Option::None));
        }
        let (vis, handle) = (&field.vis, constant(&field.ident));
        let ident = &field.ident;
        if mode == RowMode::Action {
            checks.push(quote!(if slots.field::<#field_ty>(#index).is_err(){return Self::FIELDS.get(#index);}));
        }
        reads.push(quote!(#ident: slots.field(#index)?));
        let write = if derived.is_some() || field.standing_for.is_some() {
            quote!(write_derived_slot)
        } else {
            quote!(write_slot)
        };
        writes.push(quote!(::worth_query_decl::lowering::FieldType::#write(self.#ident)?));
        let key_ty = crate::fields::option_inner(field_ty).unwrap_or(field_ty);
        writable.push(quote!(
        #[doc(hidden)] #[allow(non_camel_case_types)] #row_vis struct #marker;
        impl ::worth_query_decl::lowering::FieldMarker for #marker {
            type Slot = ::worth_query_decl::__macro::FieldSlot<#ty, #declared>;
            const POSITION:u16 = #declared;
        }
        impl ::worth_query_decl::lowering::GroupField<#declared> for #ty { type Marker = #marker; type Value = #field_ty; type Key = #key_ty; }));
        handles.push(quote! {
            #vis const #handle: ::worth_query_decl::lowering::FieldRef<#ty, #field_ty, #marker> =
                ::worth_query_decl::lowering::FieldRef::new(#declared);
        });
        if !matches!(mode, RowMode::Action | RowMode::Record) {
            writable.push(auth.writable_impls);
        }
    }
    let idents: Vec<_> = fields.iter().map(|field| &field.ident).collect();
    let diagnostic = format!(
        "whole-row reads({ty}) is unavailable. Declare reads({ty}::{{{}}})",
        idents
            .iter()
            .map(|id| id.to_string().to_uppercase())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let validation=(!checks.is_empty()).then(||quote!{
        fn invalid_input(slots:&[Option<::worth_query_decl::lowering::Value>])->Option<&'static ::worth_query_decl::lowering::FieldDecl>{
            let slots=::worth_query_decl::lowering::RowSlots::admit::<Self>(slots).ok()?;
            #(#checks)*
            None
        }
    });
    let inline_writes_const = authority::inline_writes_const(fields);
    Ok(quote! {
        const _: () = { let _ = <#ty as ::worth_query_decl::lowering::WorthRow>::FIELDS; };
        impl ::worth_query_decl::lowering::WorthRow for #ty {
            type Kind = #kind;
            const ROW_NAME: &'static str = #name;
            const VERSION: u16 = #version;
            const FIELDS: &'static [::worth_query_decl::lowering::FieldDecl] = &[#(#decls,)* #(#standings),*];
            #validation
            #inline_writes_const
            fn into_slots(self) -> ::core::result::Result<::std::vec::Vec<::core::option::Option<::worth_query_decl::lowering::Value>>, ::worth_query_decl::Error> {
                ::core::result::Result::Ok(::std::vec![#(#writes,)* #(#placeholders),*])
            }
            fn from_slots(slots: &[::core::option::Option<::worth_query_decl::lowering::Value>]) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                let slots = ::worth_query_decl::lowering::RowSlots::admit::<Self>(slots)?;
                ::core::result::Result::Ok(Self { #(#reads),* })
            }
        }
        #[allow(dead_code)]
        impl #ty {
            #(#handles)*
            #[doc(hidden)]
            pub const fn __require_field() {
                ::core::panic!("{}", #diagnostic)
            }
        }
        #(#writable)*
    })
}

pub(crate) use authority::option_inner;

pub(crate) fn field_marker(row: &Ident, field: &Ident) -> Ident {
    format_ident!(
        "{}{}Field",
        row,
        snake_to_pascal(field),
        span = field.span()
    )
}

pub(crate) fn field_slot(path: &syn::Path) -> TokenStream {
    let mut row = path.clone();
    row.segments.pop();
    row.segments.pop_punct();
    quote!(::worth_query_decl::__macro::FieldSlot<#row, {#path.position()}>)
}

/// Wire spelling is independent of a field's stored name and field ID.
pub(crate) fn wire(attrs: &mut Attrs) -> Result<TokenStream> {
    let Some(entry) = attrs.take("wire")? else {
        return Ok(TokenStream::new());
    };
    let wire = entry.str()?;
    if wire.is_empty() {
        return Err(Error::new(
            entry.span(),
            "a wire field needs a nonempty name",
        ));
    }
    Ok(quote!(.wire(#wire)))
}
