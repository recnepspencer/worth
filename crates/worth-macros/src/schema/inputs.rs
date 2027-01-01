//! Authored and emitted input shapes.
use super::*;

/// Both generated types accept a single plain Rust identifier.
pub(super) fn generated_name(
    ident: &Ident,
    attrs: &mut Attrs,
    key: &str,
    default: Ident,
) -> Result<Ident> {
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
pub(super) fn pair_names(fields: &mut [Field], emitted: bool) -> Result<()> {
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
            Value::Path(path) if path.is_ident("ask") => {
                quote!(::worth_query_decl::lowering::OnBroken::Ask)
            }
            Value::Path(path) if path.is_ident("clear") && !emitted => {
                quote!(::worth_query_decl::lowering::OnBroken::Clear)
            }
            Value::List(_) => {
                let gates = entry.names()?;
                let [gate] = gates.as_slice() else {
                    return Err(Error::new(entry.span(), syntax));
                };
                quote!(::worth_query_decl::lowering::OnBroken::Block(<#gate as ::worth_query_decl::lowering::WorthReferenceGate>::NAME))
            }
            Value::Flag
            | Value::Str(_)
            | Value::Int(_)
            | Value::Float(_)
            | Value::Path(_)
            | Value::Call(_)
            | Value::Paths(_)
            | Value::Types(_)
            | Value::Expr(_)
            | Value::Partitioned(..)
            | Value::GlobalBarrier(_) => return Err(Error::new(entry.span(), syntax)),
        };
        let ty = field.ty.clone();
        let within = if let Some(via) = via {
            let pos = usize::from(position(fields, via.path()?)?);
            let link = fields
                .get(pos)
                .filter(|f| f.attrs.has("link") || f.fk_link.is_some())
                .ok_or_else(|| {
                    Error::new(
                        via.span(),
                        "within requires a mandatory bound owner link on this row",
                    )
                })?;
            let owner = &link.ty;
            quote_spanned!(via.span()=> ::core::option::Option::Some(::worth_query_decl::lowering::FieldDecl::within::<#ty, #owner>(#pos)))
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

/// Entities with computed or `initial`-guarded slots get a `New{Entity}` literal.
pub(super) fn new_entity(
    ident: &Ident,
    vis: &Visibility,
    fields: &[Field],
    attrs: &mut Attrs,
    edited: bool,
) -> Result<TokenStream> {
    if !edited
        && !fields.iter().any(|field| {
            field.attrs.has("derived") || field.standing_for.is_some() || field.attrs.has("initial")
        })
    {
        if let Some(entry) = attrs.take("new")? {
            return Err(Error::new(
                entry.span(),
                "only an entity with derived or initial fields generates a new input type",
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
                quote!(#name: <#ty as ::worth_query_decl::lowering::FieldType>::derived_placeholder()?),
            );
        } else if let Ok(entry) = field.attrs.get("initial") {
            let expr = entry.expr()?;
            if matches!(expr,syn::Expr::Path(p) if p.path.is_ident("actor")) {
                values.push(quote!(#name: ::worth_query_decl::Principal::admitted(actor)));
            } else {
                values.push(quote!(#name: #expr));
            }
        } else {
            members.push(quote!(#visibility #name: #ty));
            values.push(quote!(#name: self.#name));
        }
    }
    Ok(quote! {
        /// The authored fields of a new row (omitting derived and `initial` fields).
        #vis struct #new { #(#members),* }
        impl ::worth_query_decl::lowering::InsertRow for #new {
            type Entity = #ident;
            fn into_row(self,actor: ::worth_query_decl::EntityId) -> ::core::result::Result<#ident, ::worth_query_decl::Error> {
                ::core::result::Result::Ok(#ident { #(#values),* })
            }
        }
    })
}

/// The declared `scope = branch | home`, or `default`.
pub(super) fn pending(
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
        if field.attrs.has("link") || field.fk_link.is_some() {
            members.push(
                quote!(#visibility #name: <#ty as ::worth_query_decl::__macro::__LinkField>::Input),
            );
            lower.push(quote!(sink.link(#ident::#handle,self.#name)?;));
        } else {
            members.push(quote!(#visibility #name:#ty));
            lower.push(quote!(sink.field(#ident::#handle,self.#name)?;));
        }
    }
    Ok((
        quote! {
            #vis struct #new { #(#members),* }
            impl ::worth_query_decl::__macro::__LowerRow for #new {
                type Row=#ident;
                fn lower(self, sink:&mut ::worth_query_decl::__macro::RowSink<#ident>)->::core::result::Result<(),::worth_query_decl::Error>{
                    #(#lower)*
                    ::core::result::Result::Ok(())
                }
            }
            impl ::worth_query_decl::__macro::__Emission for #ident {type Allowed=::worth_query_decl::lowering::Openness<true>; const ADDRESSABLE: bool = #wide;}
            impl ::worth_query_decl::lowering::EmittedEntity for #ident {
                type New=#new;
                type Key=#key;
                type Reach=::worth_query_decl::lowering::#reach;
            }
        },
        quote!(::worth_query_decl::lowering::Emitted),
        quote!(.emitted(<#key as ::worth_query_decl::lowering::WorthKey>::KEY,#wide)),
    ))
}

/// `key(a,b)` uses the same nominal key codec for both insertion and lookup.
pub(super) fn placement(
    row: &Ident,
    vis: &Visibility,
    name: &str,
    fields: &[Field],
    attrs: &mut Attrs,
) -> Result<(TokenStream, TokenStream)> {
    let mut methods = TokenStream::new();
    let mut items = TokenStream::new();
    let scoped = attrs.has("placed_in") || attrs.has("keyed") || attrs.has("key");
    let scope = match attrs.take("placed_in")? {
        Some(e) => {
            let scope = e.str()?;
            if scope.is_empty() || attrs.has("disclosed_with") {
                return Err(Error::new(
                    e.span(),
                    "placed_in requires a named scope on a disclosure root",
                ));
            }
            methods.extend(quote!(fn placement_scope()->Option<::worth_query_decl::ScopeKey>{Some(::worth_query_decl::ScopeKey::named(#scope))}));
            quote!(::worth_query_decl::ScopeKey::named(#scope))
        }
        None => quote!(::worth_query_decl::ScopeKey::DEFAULT),
    };
    if scoped {
        items.extend(quote!(impl #row {#vis fn scope()->::worth_query_decl::ScopeKey{#scope}}));
    }
    if attrs.has("key")
        && !attrs.has("owned_by")
        && matches!(attrs.get("key")?.value, Value::List(_))
    {
        let key = attrs.required("key", "key")?;
        if attrs.has("disclosed_with") || attrs.has("keyed") {
            return Err(Error::new(
                key.span(),
                "key(..) requires a standalone row without another key",
            ));
        }
        let keys = key.names()?;
        let mut names = Vec::new();
        let mut types = Vec::new();
        for path in keys {
            let i = position(fields, &path)?;
            let field = fields
                .get(usize::from(i))
                .ok_or_else(|| Error::new(key.span(), "unknown key field"))?;
            names.push(&field.ident);
            types.push(&field.ty);
        }
        let ty = format_ident!("{row}Key");
        let key_name = format!("{name}.key");
        attrs.restore(Entry {
            path: syn::parse_quote!(keyed),
            value: Value::Path(ty.clone().into()),
        });
        let (args, parts) = match types.as_slice() {
            [one] => (quote!(#one), quote!(key)),
            _ => (quote!((#(#types),*)), quote!(key)),
        };
        let tuple = if names.len() == 1 {
            quote!(let key=#ty(#parts);)
        } else {
            quote!(let (#(#names),*)=#parts;let key=#ty(#(#names),*);)
        };
        items.extend(quote!{
            #[derive(Clone,Eq,PartialEq,Ord,PartialOrd,::worth_query_decl::WorthKey)]
            #[worth(name=#key_name,version=1,life=owner)]
            #vis struct #ty(#(#types),*);
            impl #row{
                #vis fn at(key:#args)->::core::result::Result<::worth_query_decl::EntityRef<Self>,::worth_query_decl::Error>{
                    #tuple
                    ::worth_query_decl::EntityRef::<Self>::keyed(Self::scope(),&key)
                }
            }
        });
        methods.extend(quote!{
            fn placement_key(&self)->::core::result::Result<Option<::worth_query_decl::lowering::RawBytes>,::worth_query_decl::Error>{
                #ty(#(self.#names.clone()),*).encode_key().map(Some)
            }
        });
    } else if let Ok(entry) = attrs.get("keyed") {
        let ty = entry.path()?;
        items.extend(quote!(impl #row{#vis fn at(key:#ty)->::core::result::Result<::worth_query_decl::EntityRef<Self>,::worth_query_decl::Error>{::worth_query_decl::EntityRef::<Self>::keyed(Self::scope(),&key)}}));
    }
    Ok((methods, items))
}
