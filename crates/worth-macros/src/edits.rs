//! Opt-in edits are ordinary installed actions. Their declaration and
//! membership come from the row, so a program cannot forget an edit.
use crate::attr::{Attrs, Value};
use crate::fields::{constant, Field};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{spanned::Spanned, Error, Ident, Result, Visibility};

pub(crate) fn expand(
    row: &Ident,
    vis: &Visibility,
    name: &str,
    attrs: &mut Attrs,
    fields: &[Field],
    relation: bool,
) -> Result<(TokenStream, TokenStream)> {
    let Some(entry) = attrs.take("edits")? else {
        return Ok(Default::default());
    };
    let mut edits = Attrs::empty(entry.span());
    let Value::List(entries) = entry.value else {
        return Err(Error::new(
            entry.span(),
            "expected edits(insert, delete, set(field))",
        ));
    };
    if entries.is_empty() {
        return Err(Error::new(row.span(), "edits must declare a verb"));
    }
    for e in entries {
        edits.restore(e);
    }
    let mut output = TokenStream::new();
    let mut actions = Vec::new();
    let kind = if relation {
        quote!(Relation)
    } else {
        quote!(Entity)
    };
    let mut install = |ty: &Ident,
                       verb: &str,
                       members: TokenStream,
                       writes: TokenStream,
                       result: TokenStream,
                       body: TokenStream|
     -> Result<()> {
        let persisted = format!("{name}.{verb}");
        let operation = crate::fields::snake_to_pascal(&format_ident!("{verb}"));
        let decl = crate::action::derive_action(
            syn::parse_quote! {
                #[worth(name=#persisted,writes(#writes))]
                #vis struct #ty { #members }
            },
            quote!(.edit(::worth_query_decl::lowering::EditVerb::#operation)),
        )?;
        actions.push(quote!(<#ty as ::worth_query_decl::lowering::WorthAction>::ACTION));
        output.extend(quote! {
            #decl
            impl ::worth_query_decl::__macro::InlineEdit<::worth_query_decl::lowering::#kind,#row> for #ty {}
            impl<P> ::worth_query_decl::__macro::ListedIn<P,::worth_query_decl::lowering::Action> for #ty
            where #row: ::worth_query_decl::__macro::ListedIn<P,::worth_query_decl::lowering::#kind>{
                type Part=<#row as ::worth_query_decl::__macro::ListedIn<P,::worth_query_decl::lowering::#kind>>::Part;
                type At=<#row as ::worth_query_decl::__macro::ListedIn<P,::worth_query_decl::lowering::#kind>>::At;
            }
            impl<P: ::worth_query_decl::lowering::ProgramScope + ::worth_query_decl::lowering::Declares<::worth_query_decl::lowering::#kind,#row>> ::worth_query_host::InstalledAction<P> for #ty {
                type Made=#result;
                type Refusal=::worth_query_host::Error;
                fn apply(tx:&mut ::worth_query_host::Draft<'_,P,Self>, input:Self, _: &P::Resources)->::core::result::Result<Self::Made,Self::Refusal>{#body}
            }
        });
        Ok(())
    };
    let mut items = TokenStream::new();
    if relation {
        let from = attrs.get("from")?.path()?;
        let to = attrs.get("to")?.path()?;
        for (verb, prefix, method) in [
            ("link", "Link", quote!(relate)),
            ("unlink", "Unlink", quote!(unrelate)),
        ] {
            if attrs.has("identifiable") && edits.has(verb) {
                return Err(Error::new(edits.get(verb)?.span(),
                    format!("`{row}` needs an edge identity. Replace `edits({verb})` with an action that supplies it")));
            }
            if !edits.flag(verb)? {
                continue;
            }
            let ty = format_ident!("{prefix}{row}");
            let ctor = format_ident!("{verb}");
            let args = quote!(from: ::worth_query_decl::EntityRef<#from>,to: ::worth_query_decl::EntityRef<#to>);
            install(
                &ty,
                verb,
                args.clone(),
                quote!(#row),
                quote!(()),
                quote!(tx.#method::<#row>(input.from,input.to)),
            )?;
            items.extend(quote!{#vis struct #ty{#args} impl #row { #vis fn #ctor(#args)->#ty {#ty{from,to}} }});
        }
        edits.finish("link, unlink")?;
    } else {
        let reference = quote!(::worth_query_decl::EntityRef<#row>);
        if let Ok(insert) = edits.get("insert") {
            if attrs.has("owned_by") {
                return Err(Error::new(
                    insert.span(),
                    format!("`{row}` needs a parent. Remove `edits(insert)` and call `insert_owned` with its parent"),
                ));
            }
            if attrs.has("principal") {
                return Err(Error::new(insert.span(),
                    format!("`{row}` needs a registered identity. Remove `edits(insert)` and call `place_principal`")));
            }
        }
        if edits.flag("insert")? {
            let ty = if let Ok(new) = attrs.get("new") {
                syn::parse_str(&new.str()?)?
            } else {
                format_ident!("New{row}")
            };
            let args = fields
                .iter()
                .filter(|f| {
                    !f.attrs.has("initial") && !f.attrs.has("derived") && f.standing_for.is_none()
                })
                .map(|f| {
                    let (n, t) = (&f.ident, &f.ty);
                    quote!(#n:#t)
                });
            install(
                &ty,
                "insert",
                quote!(#(#args),*),
                quote!(#row),
                reference.clone(),
                quote!(tx.insert(input)),
            )?;
            items.extend(quote! {impl #row {#vis fn insert(input:#ty)->#ty{input}}});
        }
        if edits.flag("delete")? {
            let ty = format_ident!("Delete{row}");
            install(
                &ty,
                "delete",
                quote!(target:#reference),
                quote!(#row),
                quote!(()),
                quote!(tx.delete(input.target)),
            )?;
            items.extend(quote!{#vis struct #ty{target:#reference} impl #row {#vis fn delete(target:#reference)->#ty{#ty{target}}}});
        }
        if let Some(set) = edits.take("set")? {
            let ty = format_ident!("Edit{row}");
            let mut handles = Vec::new();
            let mut members = Vec::new();
            let mut defaults = Vec::new();
            let mut setters = Vec::new();
            let mut assignments = Vec::new();
            let keys = match attrs.get("key") {
                Ok(key) if matches!(key.value, Value::List(_)) => key.names()?,
                _ => Vec::new(),
            };
            for path in set.names()? {
                let i = crate::fields::position(fields, &path)?;
                let field = fields
                    .get(usize::from(i))
                    .ok_or_else(|| Error::new(set.span(), "missing field"))?;
                if keys.iter().any(|key| key.is_ident(&field.ident)) {
                    return Err(Error::new(path.span(),
                        format!("`{row}.{}` is a key. Remove it from `edits(set(...))` and insert a new `{row}` to change the key",field.ident)));
                }
                if field.attrs.has("derived") || field.standing_for.is_some() {
                    return Err(Error::new(
                        field.ident.span(),
                        "derived fields cannot appear in edits(set(..))",
                    ));
                }
                if field.attrs.has("written_by") {
                    return Err(Error::new(
                        field.ident.span(),
                        "written_by restricts this field to its named actions",
                    ));
                }
                let name = &field.ident;
                let value = &field.ty;
                let handle = constant(name);
                if handles.contains(&handle) {
                    return Err(Error::new(
                        name.span(),
                        "field is repeated in edits(set(..))",
                    ));
                }
                handles.push(handle.clone());
                let slot = format_ident!("value_{name}");
                defaults.push(quote!(#slot:None));
                // An optional field needs three states. A nested Option
                // would lose an explicit clear when lowered to row slots.
                let update = if crate::fields::option_inner(value).is_some() {
                    let supplied = format_ident!("set_{name}");
                    members.push(quote!(#supplied:bool,#slot:#value));
                    defaults.push(quote!(#supplied:false));
                    assignments.push(quote! {
                        if input.#supplied {tx.set(input.target,#row::#handle,input.#slot)?;}
                    });
                    quote! {self.#supplied=true;self.#slot=value;}
                } else {
                    members.push(quote!(#slot:Option<#value>));
                    assignments.push(quote! {
                        if let Some(value)=input.#slot {tx.set(input.target,#row::#handle,value)?;}
                    });
                    quote!(self.#slot=Some(value);)
                };
                setters.push(quote! {
                    #[must_use] #vis fn #name(mut self,value:#value)->Self{#update self}
                });
            }
            let args = quote!(target:#reference,#(#members),*);
            install(
                &ty,
                "set",
                args.clone(),
                quote!(#(#row::#handles),*),
                quote!(()),
                quote! {
                    #(#assignments)*
                    Ok(())
                },
            )?;
            items.extend(quote! {
                #vis struct #ty{#args}
                impl #row {#vis fn edit(target:#reference)->#ty{#ty{target,#(#defaults),*}}}
                impl #ty {#(#setters)*}
            });
        }
        edits.finish("insert, delete, set(..)")?;
    }
    Ok((
        quote!(#items #output),
        quote!(const EDITS:&'static [::worth_query_decl::lowering::ActionDecl]=&[#(#actions),*];),
    ))
}
