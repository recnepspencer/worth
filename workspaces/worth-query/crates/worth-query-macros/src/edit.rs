//! Lowers a typed patch to the same checked edit used by fragment writers.
use crate::facade_paths::fragment;
use crate::grammar::{named_fields, unknown_key, value, visit_keys, Header, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Expr, Type};

const DERIVE: &str = "WorthQueryEdit";

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut fragment_type = Once::<Type>::new("fragment");
    let mut entity = Once::<Type>::new("entity");
    let mut aspect = Once::<Type>::new("aspect");
    visit_keys(&input.attrs, |key, meta| match key {
        "fragment" => fragment_type.set(meta, value(meta)?),
        "entity" => entity.set(meta, value(meta)?),
        "aspect" => aspect.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, DERIVE, &["fragment", "entity", "aspect"])),
    })?;
    let header = Header::new(input);
    let (name, vis) = (header.ident, header.visibility);
    let (parameters, arguments, constraints) = header.split();
    let span = name.span();
    let fragment_type = fragment_type.required(span, DERIVE)?;
    let entity = entity.required(span, DERIVE)?;
    let aspect = aspect.required(span, DERIVE)?;
    let mut changes = Vec::new();
    for field in &named_fields(input, DERIVE)?.named {
        if crate::grammar::is_phantom_data(&field.ty) {
            continue;
        }
        let member = field.ident.as_ref().expect("named edit field");
        let mut column = Once::<Expr>::new("column");
        let mut record = Once::<Expr>::new("optional_record");
        visit_keys(&field.attrs, |key, meta| match key {
            "column" => column.set(meta, value(meta)?),
            "optional_record" => record.set(meta, value(meta)?),
            _ => Err(unknown_key(meta, DERIVE, &["column", "optional_record"])),
        })?;
        column.refuse_unless(!record.is_set(), "an optional record edit")?;
        changes.push(if let Some(record) = record.optional() {
            quote!(.optional_record(#record, self.#member)?)
        } else {
            let column = column.required(member.span(), DERIVE)?;
            quote!(.field(#column, self.#member)?)
        });
    }
    let frag = fragment();
    Ok(quote! {
        impl #parameters #name #arguments #constraints {
            #vis fn into_edit(self) -> ::core::result::Result<
                #frag::EntityEdit<#fragment_type, #entity, #aspect>, #frag::RecordRefusal,
            > {
                ::core::result::Result::Ok(#frag::EntityEdit::new() #(#changes)*)
            }
        }
    })
}
