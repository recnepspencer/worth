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
) -> Result<TokenStream> {
    if !fields.iter().any(|field| {
        field.attrs.has("derived") || field.standing_for.is_some() || field.attrs.has("initial")
    }) {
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
            values.push(quote!(#name: #expr));
        } else {
            members.push(quote!(#visibility #name: #ty));
            values.push(quote!(#name: self.#name));
        }
    }
    Ok(quote! {
        /// The authored fields of a new row (omitting derived and `initial` fields).
        #vis struct #new { #(#members),* }
        impl #new {
            /// Build the row for insertion. The commit computes derived fields and
            /// checks `initial` values for `written_by`-guarded fields.
            #vis fn build(self) -> ::core::result::Result<#ident, ::worth_query_decl::Error> {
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
