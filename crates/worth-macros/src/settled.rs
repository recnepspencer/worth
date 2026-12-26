//! A path row has one engine-filled partition and a separate callback value.
use crate::attr::Attrs;
use crate::fields::{emit_row, named_fields, position};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{DeriveInput, Error, Result};

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    let name = attrs.name("settled", "assembly.placed_path")?;
    let version = attrs.version()?;
    let mut fields = named_fields(&input, "settled row")?;
    let expected = || {
        Error::new(
            ident.span(),
            "a path declares key(root), witnessed_by(path)",
        )
    };
    let keys = attrs.take("key")?.ok_or_else(expected)?.names()?;
    let witnesses = attrs.take("witnessed_by")?.ok_or_else(expected)?.names()?;
    let ([key], [path]) = (keys.as_slice(), witnesses.as_slice()) else {
        return Err(expected());
    };
    if !path.is_ident("path") {
        return Err(expected());
    }
    attrs.finish("settled, version, key(root), witnessed_by(path)")?;
    let partition = position(&fields, key)?;
    let row = emit_row(ident, &name, version, &mut fields, true)?;
    let table = worth_id::TableId::derive(&name).get();
    let root = &fields.get(usize::from(partition)).ok_or_else(expected)?.ty;
    let open = format_ident!("{}Open", ident);
    let vis = &input.vis;
    let members = fields
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != usize::from(partition))
        .map(|(_, f)| {
            let (field, ty, visibility) = (&f.ident, &f.ty, &f.vis);
            quote!(#visibility #field: #ty)
        });
    let values = fields.iter().enumerate().map(|(i, f)| {
        let field = &f.ident;
        if i == usize::from(partition) {
            quote!(None)
        } else {
            quote!(::worth_query_decl::FieldType::write_slot(open.#field)?)
        }
    });
    let namespace = format!("{name}.open");
    Ok(quote! {
        #row
        #[derive(Eq, PartialEq, ::worth_query_decl::WorthBinaryValue)]
        #[worth(namespace = #namespace, version = #version)]
        #vis struct #open { #(#members),* }
        impl ::worth_query_decl::WorthSettledRow for #ident {
            const SETTLED: ::worth_query_decl::SettledDecl = ::worth_query_decl::SettledDecl::path(
                ::worth_query_decl::EntityDecl::new(#name, ::worth_query_decl::TableId::new(#table), #version,
                    ::worth_query_decl::RowScope::Branch).fields(<Self as ::worth_query_decl::WorthRow>::FIELDS), #partition);
            type Key = (#root, ::std::vec::Vec<::worth_query_decl::EntityId>);
            type Open = #open;
            type Detail = ::worth_query_decl::NoDetail;
            fn open_slots(open:Self::Open)->Result<Vec<Option<::worth_query_decl::Value>>,::worth_query_decl::Error>{
                Ok(vec![#(#values),*])
            }
        }
    })
}

/// Both step and container are fixed by the inward relation.
pub(crate) fn paths(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    if !named_fields(&input, "path producer")?.is_empty() {
        return Err(Error::new(ident.span(), "a path producer is a unit struct"));
    }
    let name = attrs.name("paths", "assembly.place")?;
    let version = attrs.version()?;
    let mut required = |key| {
        attrs
            .take(key)?
            .ok_or_else(|| Error::new(ident.span(), format!("a path producer requires `{key}`")))
    };
    let root = required("root")?.path()?.clone();
    let start = required("start")?.path()?.clone();
    let steps = required("steps")?.path()?.clone();
    let inward = required("inward")?.path()?.clone();
    let row = required("row")?.path()?.clone();
    let depth = required("max_depth")?.int::<u16>()?;
    let reads = attrs
        .take("reads")?
        .map(|e| e.names())
        .transpose()?
        .unwrap_or_default();
    let mut linked = Vec::new();
    for entry in attrs.take_all("linked") {
        let args = entry.names()?;
        let [relation, field] = args.as_slice() else {
            return Err(Error::new(
                entry.span(),
                "write linked(Relation, Target::FIELD)",
            ));
        };
        linked
            .push(quote!(::worth_query_decl::ProducerDecl::linked_field::<#relation,_,_>(#field)));
    }
    attrs.finish(
        "paths, version, root, start, steps, inward, row, max_depth, reads(..), linked(..)",
    )?;
    Ok(quote! {
        impl ::worth_query_decl::WorthPathProducer for #ident {
            const NAME: &'static str = #name;
            const PATHS: ::worth_query_decl::PathDecl = ::worth_query_decl::PathDecl::new::<Self,#inward,_>(#start,#depth)
                .with_version(#version).reads(&[#(#reads.id()),*]).linked(&[#(#linked),*]);
            type Root = #root;
            type Step = <#inward as ::worth_query_decl::WorthRelation>::From;
            type Container = <#inward as ::worth_query_decl::WorthRelation>::To;
            type Steps = #steps;
            type Row = #row;
        }
    })
}
