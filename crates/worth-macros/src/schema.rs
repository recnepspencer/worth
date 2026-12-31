//! `#[derive(WorthSchema)]`: an entity table, or a relation between
//! entities with its graph laws.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{DeriveInput, Error, Ident, Result, Visibility};

use crate::ability_expr::{ability, rights};
use crate::attr::{Attrs, Entry, Value};
use crate::field_index::{self, FieldIndexes};
use crate::fields::{emit_row, named_fields, persisted, position, Field};

const ENTITY_KEYS: &str = "entity, answers, part_of, structural, emitted_key, local_key, version, scope, unique(..), unique_global(..), owned_by, key, one_of(group = [..]), partition_isolated, witnessed, disclosed_with, via, frozen_when(FIELD = State::Variant), view, new, principal (use valid_until on a timestamp field)";
const RELATION_KEYS: &str = "relation, version, from, to, acyclic, no_self_edge, unique_edge, symmetric, same_partition, cross_context, max_out, max_in, min_reachability, on_delete, deny_on(..), target_ability, identifiable";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    let mut fields = named_fields(&input, "schema declaration")?;
    let ident = &input.ident;
    if let Some(entry) = attrs.take("entity")? {
        let version = attrs.version()?;
        let name = entry.str()?;
        if let Some(question) = attrs.take("answers")? {
            return crate::answer::derive(ident, &name, version, question.path()?, attrs, fields);
        }
        let packed = attrs.has("part_of");
        let family = crate::parts::declaration(ident, &mut attrs, &mut fields)?;
        let indexes = field_index::take(&name, &mut fields, true)?;
        pair_names(
            &mut fields,
            attrs.has("local_key") || attrs.has("emitted_key"),
        )?;
        let (new, origin, key_decl) = if attrs.has("local_key") || attrs.has("emitted_key") {
            pending(ident, &input.vis, &fields, &mut attrs)?
        } else {
            (
                new_entity(ident, &input.vis, &fields, &mut attrs)?,
                if packed {
                    quote!(Packed<::worth_query_decl::JobAnswered>)
                } else {
                    quote!(Authored)
                },
                TokenStream::new(),
            )
        };
        let admission = admission(ident, &attrs, &fields)?;
        let row = emit_row(ident, &name, version, &mut fields, false)?;
        let entity = entity(
            (ident, &input.vis, origin, key_decl),
            &name,
            &mut attrs,
            &fields,
            indexes,
        )?;
        attrs.finish(ENTITY_KEYS)?;
        Ok(quote!(#row #entity #new #admission #family))
    } else if let Some(entry) = attrs.take("relation")? {
        let version = attrs.version()?;
        let row = emit_row(ident, &entry.str()?, version, &mut fields, false)?;
        let relation = relation(ident, &mut attrs)?;
        attrs.finish(RELATION_KEYS)?;
        Ok(quote!(#row #relation))
    } else {
        Err(Error::new(
            ident.span(),
            "declare what this schema is: #[worth(entity = \"acme.account\")] or #[worth(relation = \"acme.link\", from = A, to = B)]",
        ))
    }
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
            "declare structural only on the disclosure root. Children inherit its profile. See docs/build-an-application.md#structural-admission for transitive checks at Home open",
        ));
    }
    let profile = quote!(<#ident as ::worth_query_decl::WorthEntity>::Profile);
    let mut checks = TokenStream::new();
    for (i, field) in fields.iter().enumerate() {
        let ty = &field.ty;
        let weak = field.attrs.has("weak_ref");
        let bound = field.attrs.has("link") || field.named.is_some();
        let owner = if child {
            let index = crate::fields::declared_index(i, ty.span())?;
            quote!(<#ident as ::worth_query_decl::ClassChild>::VIA == #index)
        } else {
            quote!(false)
        };
        checks.extend(quote_spanned! {ty.span()=>
            const _: fn() = || {
                fn admitted<T: ::worth_query_decl::AdmittedIn<#profile>>() {}
                admitted::<#ty>();
            };
            const _: () = {
                if <#profile as ::worth_query_decl::Profile>::STRUCTURAL {
                    ::core::assert!(!#weak, "weak_ref is forbidden in a structural class");
                    ::core::assert!(#owner || #bound || ::core::matches!(
                        <#ty as ::worth_query_decl::__DerivedFieldMarker>::CONTENT.references,
                        ::worth_query_decl::References::None
                    ), "a structural reference requires an owner, a bound link or a typed name with standing");
                }
            };
        });
    }
    Ok(checks)
}

/// Both generated types accept a single plain Rust identifier.
fn generated_name(ident: &Ident, attrs: &mut Attrs, key: &str, default: Ident) -> Result<Ident> {
    let Some(entry) = attrs.take(key)? else {
        return Ok(default);
    };
    let name = entry.str()?;
    let refuse = |why: &str| Error::new(entry.span(), format!("`{key} = \"{name}\"` {why}"));
    let invalid = || refuse("is not a Rust type name: give one such as \"TaskRow\"");
    let parsed: Ident = syn::parse_str(&name).map_err(|_| invalid())?;
    if parsed != name || name.starts_with("r#") {
        return Err(invalid());
    }
    if parsed == *ident {
        let role = if key == "view" { "view" } else { "input" };
        return Err(refuse(&format!(
            "names the entity itself; its {role} is another type"
        )));
    }
    Ok(Ident::new(&name, entry.span()))
}

/// Resolve both ends before generating the authored input or write handles.
fn pair_names(fields: &mut [Field], emitted: bool) -> Result<()> {
    for index in 0..fields.len() {
        let Some(field) = fields.get_mut(index) else {
            continue;
        };
        let Some(entry) = field.attrs.take("on_broken")? else {
            if field.attrs.has("standing") || field.attrs.has("within") || field.attrs.has("named")
            {
                return Err(Error::new(field.ident.span(), "a NamedRef requires on_broken = ask | block(Gate) | clear and standing = field"));
            }
            continue;
        };
        let syntax = "expected on_broken = ask | block(Gate) | clear, standing = field";
        if field.standing_for.is_some() || field.attrs.has("derived") || field.attrs.has("weak_ref")
        {
            return Err(Error::new(
                entry.span(),
                "a strict name cannot be weak or derived",
            ));
        }
        let standing = field.attrs.required("standing", syntax)?;
        let via = field.attrs.take("within")?;
        let policy = match &entry.value {
            Value::Path(path) if path.is_ident("ask") => quote!(::worth_query_decl::OnBroken::Ask),
            Value::Path(path) if path.is_ident("clear") && !emitted => {
                quote!(::worth_query_decl::OnBroken::Clear)
            }
            Value::List(_) => {
                let gates = entry.names()?;
                let [gate] = gates.as_slice() else {
                    return Err(Error::new(entry.span(), syntax));
                };
                quote!(::worth_query_decl::OnBroken::Block(<#gate as ::worth_query_decl::WorthReferenceGate>::NAME))
            }
            Value::Flag
            | Value::Str(_)
            | Value::Int(_)
            | Value::Float(_)
            | Value::Path(_)
            | Value::Paths(_)
            | Value::Partitioned(..)
            | Value::GlobalBarrier(_) => return Err(Error::new(entry.span(), syntax)),
        };
        let ty = field.ty.clone();
        let within = if let Some(via) = via {
            let pos = usize::from(position(fields, via.path()?)?);
            let link = fields
                .get(pos)
                .filter(|f| f.attrs.has("link"))
                .ok_or_else(|| {
                    Error::new(
                        via.span(),
                        "within requires a mandatory bound owner link on this row",
                    )
                })?;
            let owner = &link.ty;
            quote_spanned!(via.span()=> ::core::option::Option::Some(::worth_query_decl::FieldDecl::within::<#ty, #owner>(#pos)))
        } else {
            quote!(::core::option::Option::None)
        };
        let target = usize::from(position(fields, standing.path()?)?);
        let slot = fields
            .get_mut(target)
            .ok_or_else(|| Error::new(entry.span(), syntax))?;
        if target == index
            || slot.standing_for.is_some()
            || slot.named.is_some()
            || slot.attrs.has("derived")
        {
            return Err(Error::new(
                standing.span(),
                "each named field needs a distinct NameStanding field",
            ));
        }
        let output = slot.ty.clone();
        slot.standing_for = Some(index);
        if let Some(field) = fields.get_mut(index) {
            field.named = Some(
                quote_spanned!(field.ident.span()=> .named::<#ty, #output>(#target, #policy, #within)),
            );
        }
    }
    Ok(())
}

/// Only entities with computed slots need a separate input literal.
fn new_entity(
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

fn positions(entry: &Entry, fields: &[Field]) -> Result<Vec<u16>> {
    entry
        .names()?
        .iter()
        .map(|name| position(fields, name))
        .collect()
}

fn entity(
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

fn relation(ident: &Ident, attrs: &mut Attrs) -> Result<TokenStream> {
    let endpoint = |attrs: &mut Attrs, key: &str| match attrs.take(key)? {
        Some(entry) => entry.path().cloned(),
        None => Err(Error::new(
            attrs.span(),
            format!("a relation names its endpoints: add `{key} = Entity`"),
        )),
    };
    let from = endpoint(attrs, "from")?;
    let to = endpoint(attrs, "to")?;
    let mut laws = Vec::new();
    for (flag, law) in [
        ("acyclic", quote!(Acyclic)),
        ("no_self_edge", quote!(NoSelfEdge)),
        ("unique_edge", quote!(UniqueEdge)),
        ("symmetric", quote!(Symmetric)),
        ("same_partition", quote!(SamePartition)),
        ("cross_context", quote!(CrossContext)),
    ] {
        if attrs.flag(flag)? {
            laws.push(quote!(::worth_query_decl::GraphLaw::#law));
        }
    }
    let bound = |attrs: &mut Attrs, key: &str| -> Result<Option<u64>> {
        attrs.take(key)?.map(|entry| entry.int()).transpose()
    };
    let (max_out, max_in) = (bound(attrs, "max_out")?, bound(attrs, "max_in")?);
    if max_out.is_some() || max_in.is_some() {
        let (max_out, max_in) = (optional(max_out), optional(max_in));
        laws.push(quote!(::worth_query_decl::GraphLaw::Cardinality { max_out: #max_out, max_in: #max_in }));
    }
    if let Some(entry) = attrs.take("min_reachability")? {
        let value: u64 = entry.int()?;
        laws.push(quote!(::worth_query_decl::GraphLaw::MinReachability(#value)));
    }
    if let Some(entry) = attrs.take("on_delete")? {
        let rule = match entry.word()?.as_str() {
            "block" => quote!(Block),
            "cascade" => quote!(Cascade),
            "detach" => quote!(Detach),
            _ => {
                return Err(Error::new(
                    entry.span(),
                    "on_delete is `block`, `cascade` or `detach`",
                ))
            }
        };
        laws.push(
            quote!(::worth_query_decl::GraphLaw::OnDelete(::worth_query_decl::DeleteRule::#rule)),
        );
    }
    let mut governance = TokenStream::new();
    if let Some(entry) = attrs.take("deny_on")? {
        entry.list("deny_on(Approve, ...)")?;
        let denied = rights(&entry.names()?)?;
        governance.extend(quote!(.deny_on_relation(#denied)));
    }
    if let Some(entry) = attrs.take("target_ability")? {
        let linking = ability(entry.path()?)?;
        governance.extend(quote!(.requires_on_target(#linking)));
    }
    let identity = match attrs.flag("identifiable")? {
        false => TokenStream::new(),
        true => {
            governance.extend(quote!(.identifiable()));
            quote! {
                impl ::worth_query_decl::IdentifiableRelation for #ident {}
            }
        }
    };
    Ok(quote! {
        #identity
        impl ::worth_query_decl::__Emission for #ident {
            type Allowed = ::worth_query_decl::Openness<{::worth_query_decl::__unbound(
                <#from as ::worth_query_decl::WorthRow>::FIELDS,
                <#ident as ::worth_query_decl::WorthRow>::ROW_NAME
            )}>;
        }
        impl ::worth_query_decl::WorthRelation for #ident {
            type From = #from;
            type To = #to;
            const RELATION: ::worth_query_decl::RelationDecl = ::worth_query_decl::RelationDecl::new(
                <Self as ::worth_query_decl::WorthRow>::ROW_NAME,
                <Self as ::worth_query_decl::WorthRow>::VERSION,
                <#from as ::worth_query_decl::WorthRow>::ROW_NAME,
                <#to as ::worth_query_decl::WorthRow>::ROW_NAME,
            )
            .typed::<Self>()
            .laws(&[#(#laws),*])
            .fields(<Self as ::worth_query_decl::WorthRow>::FIELDS)
            #governance;
        }
    })
}

fn optional(value: Option<u64>) -> TokenStream {
    match value {
        Some(value) => quote!(::core::option::Option::Some(#value)),
        None => quote!(::core::option::Option::None),
    }
}

fn pending(
    ident: &Ident,
    vis: &Visibility,
    fields: &[Field],
    attrs: &mut Attrs,
) -> Result<(TokenStream, TokenStream, TokenStream)> {
    let wide = attrs.has("emitted_key");
    let entry = attrs.required(
        if wide { "emitted_key" } else { "local_key" },
        "expected a WorthKey",
    )?;
    let key = entry.path()?;
    let reach = if wide {
        quote!(OwnerKeyed)
    } else {
        quote!(SubjectKeyed)
    };
    if !attrs.has("disclosed_with") || !attrs.has("via") {
        return Err(Error::new(
            entry.span(),
            "emitted tables require disclosed_with = Owner, via = field",
        ));
    }
    let via = position(fields, attrs.get("via")?.path()?)?;
    let new = generated_name(ident, attrs, "new", format_ident!("New{}", ident))?;
    let mut members = Vec::new();
    let mut lower = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        if index == usize::from(via) || field.attrs.has("derived") || field.standing_for.is_some() {
            continue;
        }
        let (name, ty, visibility) = (&field.ident, &field.ty, &field.vis);
        let handle = crate::fields::constant(name);
        if field.attrs.has("link") {
            members
                .push(quote!(#visibility #name: <#ty as ::worth_query_decl::__LinkField>::Input));
            lower.push(quote!(sink.link(#ident::#handle,self.#name)?;));
        } else {
            members.push(quote!(#visibility #name:#ty));
            lower.push(quote!(sink.field(#ident::#handle,self.#name)?;));
        }
    }
    Ok((
        quote! {
            #vis struct #new { #(#members),* }
            impl ::worth_query_decl::__LowerRow for #new {
                type Row=#ident;
                fn lower(self, sink:&mut ::worth_query_decl::RowSink<#ident>)->::core::result::Result<(),::worth_query_decl::Error>{
                    #(#lower)*
                    ::core::result::Result::Ok(())
                }
            }
            impl ::worth_query_decl::__Emission for #ident {type Allowed=::worth_query_decl::Openness<true>; const ADDRESSABLE: bool = #wide;}
            impl ::worth_query_decl::EmittedEntity for #ident {
                type New=#new;
                type Key=#key;
                type Reach=::worth_query_decl::#reach;
            }
        },
        quote!(Emitted),
        quote!(.emitted(<#key as ::worth_query_decl::WorthKey>::KEY,#wide)),
    ))
}
