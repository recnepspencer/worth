//! Entity fields, admission and ownership.
use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{DeriveInput, Error, Ident, Result, Visibility};

use crate::attr::{Attrs, Entry, Value};
use crate::field_index::{self, FieldIndexes};
use crate::fields::{emit_row, named_fields, persisted, position, Field, RowMode};

const ENTITY_KEYS: &str = "name, answers, part_of, structural, emitted, emitted_key, local_key, keyed, edits, placed_in, in_class, version, scope, unique(..), unique_global(..), owned_by, key, one_of(group = [..]), partition_isolated, witnessed, disclosed_with, via, frozen_when(FIELD = State::Variant), view, new, principal (use valid_until on a timestamp field)";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let mut fields = named_fields(&input, "schema declaration")?;
    let ident = &input.ident;

    let declaration = |policy: TokenStream| {
        quote! {
            impl ::worth_query_decl::__macro::WorthDeclaration for #ident {
                type Kind = ::worth_query_decl::lowering::Entity;
                type Binding = ::worth_query_decl::__macro::ManualBound;
                const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
                    ::worth_query_decl::__macro::ProgramEntry::Entity(<Self as ::worth_query_decl::lowering::WorthEntity>::ENTITY);
                const EDITS: &'static [::worth_query_decl::lowering::ActionDecl] =
                    <Self as ::worth_query_decl::lowering::WorthEntity>::EDITS;
                #policy
            }
        }
    };
    let version = attrs.version()?;
    let name = attrs.name("acme.account")?;
    if let Some(question) = attrs.take("answers")? {
        let answer =
            crate::answer::derive(&input, &name, version, question.path()?, attrs, fields)?;
        let entry = declaration(TokenStream::new());
        return Ok(quote!(#answer #entry));
    }
    if let Some(class) = attrs.take("in_class")? {
        if attrs.has("placed_in") {
            return Err(Error::new(class.span(), "choose placed_in or in_class"));
        }
        let Value::Partitioned(owner, field) = class.value else {
            return Err(Error::new(
                class.span(),
                "expected in_class(Owner via field)",
            ));
        };
        attrs.restore(Entry {
            path: syn::parse_quote!(disclosed_with),
            value: Value::Path(owner),
        });
        attrs.restore(Entry {
            path: syn::parse_quote!(via),
            value: Value::Path(field),
        });
    }
    let codec = if attrs.flag("binary")? {
        crate::binary::slot_codec(&input, &fields, &name, version)
    } else {
        TokenStream::new()
    };
    let packed = attrs.has("part_of");
    let family = crate::parts::declaration(ident, &mut attrs, &mut fields)?;
    let indexes = field_index::take(&name, &mut fields, Some((ident, &input.vis)))?;
    let fks = crate::fk::take_fks(ident, &input.vis, &name, &mut fields)?;
    let ranks = crate::fk::take_ranks(ident, &mut fields)?;
    let emitted = attrs.has("emitted") || attrs.has("local_key") || attrs.has("emitted_key");
    let (markers, policy) = pair_names(ident, &name, &mut fields, emitted)?;
    if !emitted
        && !attrs.has("owned_by")
        && let Ok(key) = attrs.get("key")
        && matches!(key.value, crate::attr::Value::List(_))
    {
        for path in key.names()? {
            let index = usize::from(crate::fields::position(&fields, &path)?);
            if let Some(field) = fields.get_mut(index) {
                field.address = true;
            }
        }
    }
    let (edits, edit_const) =
        crate::edits::expand(ident, &input.vis, &name, &mut attrs, &fields, false)?;
    let (new, origin, key_decl) = if emitted {
        pending(&input, &fields, &mut attrs, &name)?
    } else {
        (
            new_entity(ident, &input.vis, &fields, &mut attrs, !edits.is_empty())?,
            if packed {
                quote!(
                    ::worth_query_decl::lowering::Packed<::worth_query_decl::lowering::JobAnswered>
                )
            } else {
                quote!(::worth_query_decl::lowering::Authored)
            },
            TokenStream::new(),
        )
    };
    let admission = admission(ident, &attrs, &fields)?;
    let row_mode = if attrs
        .get("scope")
        .ok()
        .and_then(|e| e.word().ok())
        .as_deref()
        == Some("home")
    {
        RowMode::HomeEntity
    } else {
        RowMode::Stored
    };
    let row = emit_row(&input, &name, version, &mut fields, row_mode)?;
    let entity = entity(
        (ident, &input.vis, origin, key_decl, edit_const),
        &name,
        &mut attrs,
        &fields,
        indexes,
        fks,
        ranks,
    )?;
    let diagnostic = attrs
        .finish(ENTITY_KEYS)
        .err()
        .map(|e| e.into_compile_error());
    let entry = declaration(policy);
    Ok(quote!(#diagnostic #codec #row #entity #new #admission #family #edits #entry #markers))
}

/// Keep diagnostics on the use site even when an alias or an imported
/// owner hides the concrete storage type or profile from the macro.
fn admission(ident: &Ident, attrs: &Attrs, fields: &[Field]) -> Result<TokenStream> {
    let child = attrs.has("disclosed_with");
    if !child && !attrs.has("structural") {
        return Ok(TokenStream::new());
    }
    if child && attrs.has("structural") {
        return Err(Error::new(
            attrs.get("structural")?.span(),
            "declare structural only on the disclosure root; children inherit its profile",
        ));
    }
    let profile = quote!(<#ident as ::worth_query_decl::lowering::WorthEntity>::Profile);
    let mut checks = TokenStream::new();
    for (i, field) in fields.iter().enumerate() {
        let ty = &field.ty;
        let weak = field.attrs.has("weak_ref");
        let bound = field.attrs.has("link") || field.fk_link.is_some() || field.named.is_some();
        let owner = if child {
            let index = crate::fields::declared_index(i, ty.span())?;
            quote!(<#ident as ::worth_query_decl::lowering::ClassChild>::VIA == #index)
        } else {
            quote!(false)
        };
        checks.extend(quote_spanned! {ty.span()=>
            const _: fn() = || {
                fn admitted<T: ::worth_query_decl::lowering::AdmittedIn<#profile>>() {}
                admitted::<#ty>();
            };
            const _: () = {
                if <#profile as ::worth_query_decl::lowering::Profile>::STRUCTURAL {
                    ::core::assert!(!#weak, "weak_ref is forbidden in a structural class");
                    ::core::assert!(#owner || #bound || ::core::matches!(
                        <#ty as ::worth_query_decl::__macro::__DerivedFieldMarker>::CONTENT.references,
                        ::worth_query_decl::lowering::References::None
                    ), "a structural reference requires an owner, a bound link or a typed name with standing");
                }
            };
        });
    }
    Ok(checks)
}

mod inputs;
use inputs::{generated_name, new_entity, pair_names, pending};
pub(crate) fn row_scope(attrs: &mut Attrs, default: &str) -> Result<TokenStream> {
    let entry = attrs.take("scope")?;
    let word = match &entry {
        Some(entry) => entry.word()?,
        None => default.to_owned(),
    };
    match word.as_str() {
        "branch" => Ok(quote!(::worth_query_decl::lowering::RowScope::Branch)),
        "home" => Ok(quote!(::worth_query_decl::lowering::RowScope::Home)),
        _ => Err(Error::new(
            entry.map_or_else(|| attrs.span(), |entry| entry.span()),
            "scope is `branch` or `home`",
        )),
    }
}

fn positions(entry: &Entry, fields: &[Field]) -> Result<Vec<u16>> {
    entry
        .names()?
        .iter()
        .map(|name| position(fields, name))
        .collect()
}

fn entity(
    (ident, vis, origin, key_decl, edit_const): (
        &Ident,
        &Visibility,
        TokenStream,
        TokenStream,
        TokenStream,
    ),
    name: &str,
    attrs: &mut Attrs,
    fields: &[Field],
    indexes: FieldIndexes,
    fks: crate::fk::InlineFks,
    ranks: TokenStream,
) -> Result<TokenStream> {
    let scope = row_scope(attrs, "branch")?;
    // Derived here, once, so a typed handle checks its table without hashing.
    let table = worth_id::TableId::derive(name).get();
    let field_indexes = indexes.builder();
    let index_handles = indexes.handles;
    let fk_builder = fks.entity_builder();
    let fk_items = fks.items;
    let mut unique = indexes.unique;
    for (key, constructor) in [
        ("unique", quote!(scoped)),
        ("unique_global", quote!(global)),
    ] {
        for entry in attrs.take_all(key) {
            let indexes = positions(&entry, fields)?;
            unique.push(
                quote!(::worth_query_decl::lowering::UniqueDecl::#constructor(&[#(#indexes),*])),
            );
        }
    }
    let mut groups = Vec::new();
    let mut members = Vec::new();
    for entry in attrs.take_all("one_of") {
        for group in entry.list("one_of(group = [AspectA, AspectB])")? {
            let Value::Paths(aspects) = &group.value else {
                return Err(Error::new(
                    group.span(),
                    "write `group = [AspectA, AspectB]`",
                ));
            };
            let Some(group_ident) = group.path.get_ident() else {
                return Err(Error::new(
                    group.span(),
                    "a one_of group is named by one lowercase word: `one_of(state = [Open, Closed])`",
                ));
            };
            let name = persisted(group_ident);
            groups.push(quote! {
                ::worth_query_decl::lowering::OneOfDecl::new(#name, &[#(<#aspects as ::worth_query_decl::lowering::WorthRow>::ROW_NAME),*])
            });
            members.extend(aspects.iter().cloned());
        }
    }
    let (placement, key_items) = inputs::placement(ident, vis, name, fields, attrs)?;
    let key = attrs.take("key")?;
    let (owned_by, owned) = match attrs.take("owned_by")? {
        Some(entry) => {
            let parent = entry.path()?;
            let key = match &key {
                Some(key) => {
                    let index = position(fields, key.path()?)?;
                    quote!(::core::option::Option::Some(#index))
                }
                None => quote!(::core::option::Option::None),
            };
            (
                quote!(.owned_by(
                    <#parent as ::worth_query_decl::lowering::WorthRow>::ROW_NAME,
                    <#parent as ::worth_query_decl::lowering::WorthEntity>::ENTITY.table(),
                    #key,
                )),
                quote!(impl ::worth_query_decl::lowering::WorthOwned for #ident { type Parent = #parent; }),
            )
        }
        None if key.is_some() => {
            let key = key
                .as_ref()
                .map(Entry::span)
                .unwrap_or_else(|| attrs.span());
            return Err(Error::new(
                key,
                "`key` names an owned child's key; add `owned_by = Parent`",
            ));
        }
        None => (TokenStream::new(), TokenStream::new()),
    };
    let profile = if attrs.has("disclosed_with") {
        let owner = attrs.get("disclosed_with")?.path()?;
        quote!(<#owner as ::worth_query_decl::lowering::WorthEntity>::Profile)
    } else if attrs.flag("structural")? {
        quote!(::worth_query_decl::lowering::Structural)
    } else {
        quote!(::worth_query_decl::lowering::Ordinary)
    };
    let (disclosed, class_check) = crate::class::disclosed_with(ident, attrs, fields)?;
    let frozen = crate::class::frozen_when(attrs, fields, !disclosed.is_empty())?;
    let witnessed = attrs.flag("witnessed")?.then(|| quote!(.witnessed()));
    let part_of = match attrs.take("part_of")? {
        Some(entry) => {
            let answer = entry.path()?;
            quote!(.__part_of::<#answer>())
        }
        None => TokenStream::new(),
    };
    let isolated = match attrs.flag("partition_isolated")? {
        true => quote!(.partition_isolated()),
        false => TokenStream::new(),
    };
    let (principal, principal_impl) = match attrs.flag("principal")? {
        true => (
            quote!(.principal()),
            quote!(impl ::worth_query_decl::lowering::WorthPrincipal for #ident {}),
        ),
        false => (TokenStream::new(), TokenStream::new()),
    };
    let (key_ty, key_check) = match attrs.take("keyed")? {
        Some(entry) => {
            let ty = entry.path()?;
            (
                quote!(#ty),
                quote_spanned!(entry.span()=> const _: fn() = || { fn keyed<K: ::worth_query_decl::lowering::WorthKey>() {} keyed::<#ty>(); };),
            )
        }
        None => (
            quote!(::worth_query_decl::lowering::NoKey),
            TokenStream::new(),
        ),
    };
    let view_name = generated_name(ident, attrs, "view", format_ident!("{}View", ident))?;
    let (view, view_items) = crate::view::emit_view((ident, &view_name), vis, fields);
    Ok(quote! {
        impl ::worth_query_decl::__macro::__SingleWorthRole for #ident {}
        impl ::worth_query_decl::lowering::WorthEntity for #ident {
            #placement #edit_const type Profile = #profile;
            type Origin = #origin;
            type Key = #key_ty;
            const ENTITY: ::worth_query_decl::lowering::EntityDecl = ::worth_query_decl::lowering::EntityDecl::new(
                <Self as ::worth_query_decl::lowering::WorthRow>::ROW_NAME,
                ::worth_query_decl::lowering::TableId::new(#table),
                <Self as ::worth_query_decl::lowering::WorthRow>::VERSION,
                #scope,
            )
            .__derived_profile::<Self::Profile>()
            .fields(<Self as ::worth_query_decl::lowering::WorthRow>::FIELDS)
            .unique(&[#(#unique),*])
            .one_of(&[#(#groups),*])
            #field_indexes
            #fk_builder
            #ranks
            #owned_by
            #witnessed
            #part_of
            #isolated
            #principal
            #key_decl
            #disclosed
            #frozen;
            #view_items
        }
        #view
        #key_items
        #index_handles
        #fk_items
        #owned
        #principal_impl
        #class_check
        #key_check
        const _: fn() = || {
            fn aspect_of<A: ::worth_query_decl::lowering::WorthAspect<Of = #ident>>() {}
            #(aspect_of::<#members>();)*
        };
    })
}
