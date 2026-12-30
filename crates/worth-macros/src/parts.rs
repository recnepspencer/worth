//! A family uses the same disclosure link as any other keyed class child.
use crate::attr::Attrs;
use crate::fields::{constant, position, Field};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, GenericArgument, Ident, PathArguments, Result, Type};

fn inner<'a>(ty: &'a Type, name: &str) -> Option<&'a Type> {
    let Type::Path(path) = ty else { return None };
    let last = path.path.segments.last()?;
    let PathArguments::AngleBracketed(args) = &last.arguments else {
        return None;
    };
    let GenericArgument::Type(value) = args.args.first()? else {
        return None;
    };
    (last.ident == name).then_some(value)
}

pub(crate) fn declaration(
    ident: &Ident,
    attrs: &mut Attrs,
    fields: &mut [Field],
) -> Result<TokenStream> {
    if let Some(family) = attrs.take("family")? {
        let part = family.path()?;
        if [
            "part_of",
            "disclosed_with",
            "owned_by",
            "principal",
            "scope",
            "local_key",
            "emitted_key",
            "witnessed",
        ]
        .iter()
        .any(|a| attrs.has(a))
        {
            return Err(Error::new(
                family.span(),
                "a family answer must be a class root",
            ));
        }
        for field in fields {
            field.packed = true;
        }
        return Ok(quote! {
            impl ::worth_query_decl::FamilyRoot for #ident {
                type Permit = ::worth_jobs::PackedPart;
                const ACTIVE_FIELD: ::worth_query_decl::FieldRef<Self, bool> = Self::ACTIVE.unplaced();
            }
            impl ::worth_jobs::FamilyAnswer for #ident {
                type Part = #part;
                const MANIFEST_FIELD: ::worth_query_decl::FieldRef<Self, ::worth_jobs::FamilyManifest> = Self::MANIFEST.unplaced();
                fn manifest(&self) -> &::worth_jobs::FamilyManifest { &self.manifest }
                fn active(&self) -> bool { self.active }
            }
        });
    }
    let Some(part) = attrs.take("part_of")? else {
        return Ok(TokenStream::new());
    };
    for incompatible in [
        "disclosed_with",
        "via",
        "owned_by",
        "local_key",
        "emitted_key",
        "witnessed",
        "principal",
        "scope",
    ] {
        if let Some(entry) = attrs.take(incompatible)? {
            return Err(Error::new(
                entry.span(),
                "part_of supplies the sole owner and disclosure link",
            ));
        }
    }
    let owner = part.path()?;
    let named = quote!(#owner).to_string();
    let keys = attrs
        .required("key", "part_of requires key(field) or key(step, region)")?
        .names()?;
    let mut key_fields = Vec::new();
    let mut key_types = Vec::new();
    for key in &keys {
        let i = position(fields, key)?;
        let field = fields
            .get(usize::from(i))
            .ok_or_else(|| Error::new(part.span(), "missing key"))?;
        let ty = &field.ty;
        if key_fields.contains(&field.ident) {
            return Err(Error::new(field.ident.span(), "duplicate part key"));
        }
        let valid = matches!(ty, Type::Path(p) if p.path.is_ident("u32") && keys.len() <= 2 || p.path.is_ident("u64") && keys.len() == 1);
        if !valid {
            return Err(Error::new(
                field.ident.span(),
                "packed v1 key requires one u64, one u32 or two u32 fields",
            ));
        }
        key_fields.push(field.ident.clone());
        key_types.push(ty.clone());
    }
    let mut via = None;
    let mut payload = None;
    let mut metadata = Vec::new();
    let mut slots = Vec::new();
    for field in fields {
        field.packed = true;
        let name = &field.ident;
        let ty = &field.ty;
        let is_payload = field.attrs.flag("payload")?;
        let rest = std::mem::replace(&mut field.attrs, Attrs::empty(name.span()));
        rest.finish("payload (part fields inherit disclosure and are immutable)")?;
        let value = if is_payload {
            if payload.is_some() {
                return Err(Error::new(name.span(), "a part has exactly one payload"));
            }
            let optional = inner(ty, "Option");
            let body = inner(optional.unwrap_or(ty), "BlobField").ok_or_else(|| {
                Error::new(
                    name.span(),
                    "payload requires BlobField<T> or Option<BlobField<T>>",
                )
            })?;
            let get = if optional.is_some() {
                quote!(self.#name)
            } else {
                quote!(::core::option::Option::Some(self.#name))
            };
            payload = Some((constant(name), ty.clone(), body.clone(), get));
            slots.push(quote!(::core::option::Option::None));
            continue;
        } else if crate::class::refers_to(ty, &named) {
            if via.replace(name.clone()).is_some() {
                return Err(Error::new(name.span(), "a part has exactly one owner"));
            }
            quote!(owner)
        } else if let Some(i) = key_fields.iter().position(|k| k == name) {
            if keys.len() == 1 {
                quote!(key)
            } else {
                let index = syn::Index::from(i);
                quote!(key.#index)
            }
        } else {
            if !matches!(ty, Type::Path(p) if ["bool","u16","u32","u64","i16","i32","i64"].iter().any(|t| p.path.is_ident(t)))
            {
                return Err(Error::new(
                    name.span(),
                    "part metadata must be inline integer or boolean fields",
                ));
            }
            let index = syn::Index::from(metadata.len());
            metadata.push(ty.clone());
            quote!(metadata.#index)
        };
        slots.push(quote!(<#ty as ::worth_query_decl::FieldType>::write_slot(#value)?));
    }
    let via =
        via.ok_or_else(|| Error::new(part.span(), "a part requires one EntityRef to its answer"))?;
    let (field, slot, body, get) = payload
        .ok_or_else(|| Error::new(part.span(), "a part requires one #[worth(payload)] field"))?;
    let output = quote! {
        const _: fn() = || {
            fn answer<A: ::worth_jobs::FamilyAnswer<Part = #ident>>() {}
            answer::<#owner>();
        };
        impl ::worth_query_decl::FamilyPart for #ident {
            type Permit = ::worth_jobs::PackedPart;
            type Key = (#(#key_types),*);
            type Metadata = (#(#metadata,)*);
            type Payload = #body;
            type Slot = #slot;
            const PAYLOAD: ::worth_query_decl::FieldRef<Self, Self::Slot> = Self::#field.unplaced();
            fn key(&self) -> Self::Key { (#(self.#key_fields),*) }
            fn owner(&self) -> ::worth_query_decl::EntityRef<#owner> { self.#via }
            fn payload(&self) -> ::core::option::Option<::worth_query_decl::BlobField<Self::Payload>> { #get }
            fn metadata_slots(owner: ::worth_query_decl::EntityRef<#owner>, key: Self::Key, metadata: Self::Metadata)
                -> ::core::result::Result<::std::vec::Vec<::core::option::Option<::worth_query_decl::Value>>, ::worth_query_decl::Error> {
                ::core::result::Result::Ok(::std::vec![#(#slots),*])
            }
        }
    };
    attrs.disclose_with(part);
    Ok(output)
}
