use crate::attr::{Attrs, Value};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{DeriveInput, Error, Result};

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if !crate::fields::named_fields(&input, "reduction")?.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "a reduction is a unit struct",
        ));
    }
    let name = attrs.name("stock.on_hand")?;
    let group = attrs.required("group", "a reduction")?.path()?.clone();
    let summary = attrs.required("summary", "a reduction")?.path()?.clone();
    let fields = attrs.required("leaf", "a reduction")?.names()?;
    let order = match attrs.take("ordered_by")? {
        Some(entry) => match entry.value {
            Value::Path(p) => vec![p],
            Value::Paths(p) => p,
            Value::Flag
            | Value::Str(_)
            | Value::Int(_)
            | Value::Float(_)
            | Value::Call(_)
            | Value::Partitioned(..)
            | Value::GlobalBarrier(_)
            | Value::List(_) => entry.names()?,
        },
        None => Vec::new(),
    };
    attrs.finish("name, group, ordered_by, leaf(..), summary")?;
    let ident = input.ident;
    let row = quote!(<#group as ::worth_query_decl::WorthGroup>::Row);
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
        .map(|(t, v)| quote!(<#t as ::worth_query_decl::FieldType>::from_value(#v)?));
    Ok(quote! {
        #(const _: ::worth_query_decl::FieldRef<#row, <#row as ::worth_query_decl::lowering::GroupField<{#all.position()}>>::Value, {#all.position()}> = #all;)*
        const _: usize = ::worth_query_decl::lowering::summary_wire_bound::<#summary>();
        impl ::worth_query_decl::WorthReduction for #ident {
            type Group=#group;
            type Input=(#(#types),*);
            type Summary=#summary;
            const NAME:&'static str=#name;
            const ORDER:&'static [u16]=&[#(#order.group_position()),*];
            const LEAF:&'static [u16]=&[#(#fields.position()),*];
            fn project(values:&[::worth_query_decl::Value])->::core::result::Result<Self::Summary,::worth_query_decl::Error> {
                let [#(#args),*]=values else {
                    return ::core::result::Result::Err(::worth_query_decl::Error::InvalidDeclaration{item:Self::NAME.into(),reason:"invalid reduction leaf".into()});
                };
                ::core::result::Result::Ok(<Self::Summary as ::worth_query_decl::ReductionLeaf<Self::Input>>::leaf((#(#values),*)))
            }
        }
    })
}
