use super::{
    format_ident, generated_name, persisted, position, quote, Attrs, Entry, Error, Field,
    FieldIndexes, Ident, Result, TokenStream, Value, Visibility,
};

/// Only entities with computed slots need a separate input literal.
pub(super) fn new_entity(
    ident: &Ident,
    vis: &Visibility,
    fields: &[Field],
    attrs: &mut Attrs,
) -> Result<TokenStream> {
    if !fields
        .iter()
        .any(|field| field.attrs.has("derived") || field.standing_for.is_some())
    {
        if let Some(entry) = attrs.take("new")? {
            return Err(Error::new(
                entry.span(),
                "only an entity with derived fields generates a new input type",
            ));
        }
        return Ok(TokenStream::new());
    }
    let new = generated_name(ident, attrs, "new", format_ident!("New{}", ident))?;
    let mut members = Vec::new();
    let mut values = Vec::new();
    for field in fields {
        let (name, ty, visibility) = (&field.ident, &field.ty, &field.vis);
        if field.attrs.has("derived") || field.standing_for.is_some() {
            values.push(
                quote!(#name: <#ty as ::worth_query_decl::FieldType>::derived_placeholder()?),
            );
        } else {
            members.push(quote!(#visibility #name: #ty));
            values.push(quote!(#name: self.#name));
        }
    }
    Ok(quote! {
        /// The authored fields of a new row.
        #vis struct #new { #(#members),* }
        impl #new {
            /// Build the row for insertion. The commit computes its derived fields.
            #vis fn build(self) -> ::core::result::Result<#ident, ::worth_query_decl::Error> {
                ::core::result::Result::Ok(#ident { #(#values),* })
            }
        }
    })
}

/// The declared `scope = branch | home`, or `default`.
pub(crate) fn row_scope(attrs: &mut Attrs, default: &str) -> Result<TokenStream> {
    let entry = attrs.take("scope")?;
    let word = match &entry {
        Some(entry) => entry.word()?,
        None => default.to_owned(),
    };
    match word.as_str() {
        "branch" => Ok(quote!(::worth_query_decl::RowScope::Branch)),
        "home" => Ok(quote!(::worth_query_decl::RowScope::Home)),
        _ => Err(Error::new(
            entry.map_or_else(|| attrs.span(), |entry| entry.span()),
            "scope is `branch` or `home`",
        )),
    }
}

pub(super) fn positions(entry: &Entry, fields: &[Field]) -> Result<Vec<u16>> {
    entry
        .names()?
        .iter()
        .map(|name| position(fields, name))
        .collect()
}

pub(super) fn entity(
    (ident, vis, origin, key_decl): (&Ident, &Visibility, TokenStream, TokenStream),
    name: &str,
    attrs: &mut Attrs,
    fields: &[Field],
    indexes: FieldIndexes,
) -> Result<TokenStream> {
    let scope = row_scope(attrs, "branch")?;
    // Derived here, once, so a typed handle checks its table without hashing.
    let table = worth_id::TableId::derive(name).get();
    let field_indexes = indexes.builder();
    let mut unique = indexes.unique;
    for (key, constructor) in [
        ("unique", quote!(scoped)),
        ("unique_global", quote!(global)),
    ] {
        for entry in attrs.take_all(key) {
            let indexes = positions(&entry, fields)?;
            unique.push(quote!(::worth_query_decl::UniqueDecl::#constructor(&[#(#indexes),*])));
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
                ::worth_query_decl::OneOfDecl::new(#name, &[#(<#aspects as ::worth_query_decl::WorthRow>::ROW_NAME),*])
            });
            members.extend(aspects.iter().cloned());
        }
    }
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
                    <#parent as ::worth_query_decl::WorthRow>::ROW_NAME,
                    <#parent as ::worth_query_decl::WorthEntity>::ENTITY.table(),
                    #key,
                )),
                quote!(impl ::worth_query_decl::WorthOwned for #ident { type Parent = #parent; }),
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
        quote!(<#owner as ::worth_query_decl::WorthEntity>::Profile)
    } else if attrs.flag("structural")? {
        quote!(::worth_query_decl::Structural)
    } else {
        quote!(::worth_query_decl::Ordinary)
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
            quote!(impl ::worth_query_decl::WorthPrincipal for #ident {}),
        ),
        false => (TokenStream::new(), TokenStream::new()),
    };
    let view_name = generated_name(ident, attrs, "view", format_ident!("{}View", ident))?;
    let (view, view_items) = crate::view::emit_view((ident, &view_name), vis, fields);
    Ok(quote! {
        impl ::worth_query_decl::WorthEntity for #ident {
            type Profile = #profile;
            type Origin = ::worth_query_decl::#origin;
            const ENTITY: ::worth_query_decl::EntityDecl = ::worth_query_decl::EntityDecl::new(
                <Self as ::worth_query_decl::WorthRow>::ROW_NAME,
                ::worth_query_decl::TableId::new(#table),
                <Self as ::worth_query_decl::WorthRow>::VERSION,
                #scope,
            )
            .__derived_profile::<Self::Profile>()
            .fields(<Self as ::worth_query_decl::WorthRow>::FIELDS)
            .unique(&[#(#unique),*])
            .one_of(&[#(#groups),*])
            #field_indexes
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
        #owned
        #principal_impl
        #class_check
        const _: fn() = || {
            fn aspect_of<A: ::worth_query_decl::WorthAspect<Of = #ident>>() {}
            #(aspect_of::<#members>();)*
        };
    })
}
