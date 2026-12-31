//! `#[derive(WorthReduction)]`: either over an explicit `group = MyGroup`,
//! or directly over a disclosure class owner via `on = ChildEntity, by = owner`.

use crate::attr::{Attrs, Value};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{DeriveInput, Error, Path, Result};

fn qualify_field(on: Option<&Path>, field: Path) -> Path {
    if field.segments.len() == 1
        && let Some(entity) = on
    {
        let mut qualified = entity.clone();
        if let Some(seg) = field.segments.into_iter().next() {
            qualified.segments.push(seg);
        }
        qualified
    } else {
        field
    }
}

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if !crate::fields::named_fields(&input, "reduction")?.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "a reduction is a unit struct",
        ));
    }
    let ident = &input.ident;
    let vis = &input.vis;
    let name = attrs.name("stock.on_hand")?;
    let summary = attrs.required("summary", "a reduction")?.path()?.clone();
    let on = attrs.take("on")?.map(|e| e.path().cloned()).transpose()?;
    let by = attrs.take("by")?;
    let explicit_group = attrs
        .take("group")?
        .map(|e| e.path().cloned())
        .transpose()?;
    let (group_ty, owner_group_def) = match (explicit_group, &on, by) {
        (Some(group), None, None) => (quote!(#group), TokenStream::new()),
        (None, Some(entity), Some(by_entry)) => {
            if by_entry.word()? != "owner" {
                return Err(Error::new(
                    by_entry.span(),
                    "inline reduction grouping supports `by = owner`; for custom keys declare `#[derive(WorthGroup)]` and pass `group = Group`",
                ));
            }
            let group_ident = format_ident!("__WorthOwnerGroup_{ident}", span = ident.span());
            let group_name = format!("{name}.owner");
            let def = quote! {
                #[allow(non_camel_case_types)]
                #[doc(hidden)]
                #vis struct #group_ident;
                impl ::worth_query_decl::lowering::WorthSubject for #group_ident {
                    type Ref = ::worth_query_decl::lowering::GroupRef<Self>;
                    type Input = #entity;
                    const GROUP: ::core::option::Option<::worth_query_decl::lowering::GroupDecl> =
                        ::core::option::Option::Some(::worth_query_decl::lowering::GroupDecl {
                            name: #group_name,
                            owner: <<#entity as ::worth_query_decl::lowering::ClassChild>::Owner as ::worth_query_decl::lowering::WorthEntity>::ENTITY,
                            fields: &[<#entity as ::worth_query_decl::lowering::ClassChild>::VIA],
                            components: ::core::option::Option::None,
                        });
                    fn bind(
                        owner: ::worth_query_decl::EntityId,
                        values: &[::worth_query_decl::lowering::Value],
                    ) -> ::core::result::Result<Self::Ref, ::worth_query_decl::Error> {
                        ::core::result::Result::Ok(::worth_query_decl::lowering::GroupRef::new(
                            ::worth_query_decl::EntityRef::new(owner)?,
                            ::worth_query_decl::lowering::GroupKey::from_values(values)?,
                        ))
                    }
                }
                impl ::worth_query_decl::lowering::WorthGroup for #group_ident {
                    type Row = #entity;
                    type Owner = <#entity as ::worth_query_decl::lowering::ClassChild>::Owner;
                    type Key = ::worth_query_decl::EntityRef<<#entity as ::worth_query_decl::lowering::ClassChild>::Owner>;
                    const NAME: &'static str = #group_name;
                }
            };
            (quote!(#group_ident), def)
        }
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
            return Err(Error::new(
                attrs.span(),
                "use either `group = Group` or `on = Entity, by = owner`, not both",
            ));
        }
        _ => {
            return Err(Error::new(
                attrs.span(),
                "a reduction requires `group = Group` or `on = Entity, by = owner`",
            ));
        }
    };
    let fields: Vec<Path> = attrs
        .required("leaf", "a reduction")?
        .names()?
        .into_iter()
        .map(|f| qualify_field(on.as_ref(), f))
        .collect();
    let order: Vec<Path> = match attrs.take("ordered_by")? {
        Some(entry) => match entry.value {
            Value::Path(p) => vec![qualify_field(on.as_ref(), p)],
            Value::Paths(p) => p
                .into_iter()
                .map(|f| qualify_field(on.as_ref(), f))
                .collect(),
            Value::Flag
            | Value::Str(_)
            | Value::Int(_)
            | Value::Float(_)
            | Value::Call(_)
            | Value::Types(_)
            | Value::Expr(_)
            | Value::Partitioned(..)
            | Value::GlobalBarrier(_)
            | Value::List(_) => entry
                .names()?
                .into_iter()
                .map(|f| qualify_field(on.as_ref(), f))
                .collect(),
        },
        None => Vec::new(),
    };
    attrs.finish("name, group, on, by, ordered_by, leaf(..), summary")?;
    let row = quote!(<#group_ty as ::worth_query_decl::lowering::WorthGroup>::Row);
    let all = order.iter().chain(&fields).collect::<Vec<_>>();
    let types = fields
        .iter()
        .map(|f| quote!(<#row as ::worth_query_decl::lowering::GroupField<{#f.position()}>>::Value))
        .collect::<Vec<_>>();
    let args = (0..fields.len())
        .map(|i| format_ident!("field_{i}"))
        .collect::<Vec<_>>();
    let values = types
        .iter()
        .zip(&args)
        .map(|(t, v)| quote!(<#t as ::worth_query_decl::lowering::FieldType>::from_value(#v)?));
    Ok(quote! {
        #owner_group_def
        #(const _: ::worth_query_decl::lowering::FieldRef<#row, <#row as ::worth_query_decl::lowering::GroupField<{#all.position()}>>::Value, {#all.position()}> = #all;)*
        const _: usize = ::worth_query_decl::lowering::summary_wire_bound::<#summary>();
        impl ::worth_query_decl::lowering::WorthReduction for #ident {
            type Group = #group_ty;
            type Input = (#(#types),*);
            type Summary = #summary;
            const NAME: &'static str = #name;
            const ORDER: &'static [u16] = &[#(#order.group_position()),*];
            const LEAF: &'static [u16] = &[#(#fields.position()),*];
            fn project(values: &[::worth_query_decl::lowering::Value]) -> ::core::result::Result<Self::Summary, ::worth_query_decl::Error> {
                let [#(#args),*] = values else {
                    return ::core::result::Result::Err(::worth_query_decl::Error::InvalidDeclaration {
                        item: Self::NAME.into(),
                        reason: "invalid reduction leaf".into(),
                    });
                };
                ::core::result::Result::Ok(
                    <Self::Summary as ::worth_query_decl::ReductionLeaf<Self::Input>>::leaf((#(#values),*))
                )
            }
        }
    })
}
