//! A settled row: key fields the engine fills, the callback's open value and
//! at most one restricted field.
use crate::attr::Attrs;
use crate::fields::{emit_row, named_fields, position, RowMode};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{DeriveInput, Error, Path, Result};

/// What the row's key and witnesses say settles it.
enum Roles {
    Path(Path, Option<Path>),
    Pair(Path, Path),
}

impl Roles {
    fn parse(attrs: &mut Attrs) -> Result<Self> {
        let span = attrs.span();
        let expected = || {
            Error::new(
                span,
                "a path declares key(root) or key(root, terminal), witnessed_by(path); a pair declares key(left, right), witnessed_by(left, right)",
            )
        };
        let keys = attrs.take("key")?.ok_or_else(expected)?.names()?;
        let entry = attrs.take("witnessed_by")?.ok_or_else(expected)?;
        let witnesses = entry.names()?;
        match (keys.as_slice(), witnesses.as_slice()) {
            ([root], [path]) if path.is_ident("path") => Ok(Self::Path(root.clone(), None)),
            ([root, terminal], [path]) if path.is_ident("path") => Ok(Self::Path(root.clone(), Some(terminal.clone()))),
            ([left, right], [a, b]) if (a.get_ident(), b.get_ident()) == (left.get_ident(), right.get_ident()) => {
                Ok(Self::Pair(left.clone(), right.clone()))
            }
            ([_, _], _) => Err(Error::new(
                entry.span(),
                "a pair is computed from both of its ends, so both are its witnesses: write witnessed_by with the two fields of key, in order",
            )),
            _ => Err(expected()),
        }
    }
}

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    let name = attrs.name("assembly.placed_path")?;
    let version = attrs.version()?;
    let roles = Roles::parse(&mut attrs)?;
    attrs.finish("name, version, key(..), witnessed_by(..)")?;
    let mut fields = named_fields(&input, "settled row")?;
    let row = emit_row(&input, &name, version, &mut fields, RowMode::Settled)?;
    let type_of = |at: u16| fields.get(usize::from(at)).map(|field| &field.ty);
    let (keys, shape, args, key) = match &roles {
        Roles::Path(root, terminal) => {
            let root = position(&fields, root)?;
            let ty = type_of(root);
            let key = quote!((#ty, ::std::vec::Vec<::worth_query_decl::EntityId>));
            let terminal = terminal
                .as_ref()
                .map(|field| position(&fields, field))
                .transpose()?;
            let keys: Vec<_> = std::iter::once(root).chain(terminal).collect();
            let args = match terminal {
                Some(at) => quote!(#root, ::core::option::Option::Some(#at)),
                None => quote!(#root, ::core::option::Option::None),
            };
            (keys, quote!(path), args, key)
        }
        Roles::Pair(left, right) => {
            let (left, right) = (position(&fields, left)?, position(&fields, right)?);
            let (a, b) = (type_of(left), type_of(right));
            (
                vec![left, right],
                quote!(pair),
                quote!(#left, #right),
                quote!((#a, #b)),
            )
        }
    };
    let mut detail = None;
    let (mut members, mut values) = (Vec::new(), Vec::new());
    for (at, field) in (0u16..).zip(&fields) {
        let (member, ty, visibility) = (&field.ident, &field.ty, &field.vis);
        if keys.contains(&at) {
            values.push(quote!(::core::option::Option::None));
        } else if field.gated {
            if detail.replace((at, ty)).is_some() {
                return Err(Error::new(
                    member.span(),
                    "a settled row has one restricted field; put both values in its payload",
                ));
            }
            values.push(quote!(::core::option::Option::None));
        } else {
            members.push(quote!(#visibility #member: #ty));
            values.push(quote!(::worth_query_decl::lowering::FieldType::write_slot(open.#member)?));
        }
    }
    let payload = match detail {
        Some((_, ty)) => quote!(#ty),
        None => quote!(::worth_query_decl::lowering::NoDetail),
    };
    let with_detail = detail.map(|(at, _)| quote!(.with_detail(#at)));
    let table = worth_id::TableId::derive(&name).get();
    let open = format_ident!("{}Open", ident);
    let vis = &input.vis;
    let namespace = format!("{name}.open");
    Ok(quote! {
        #row
        #[derive(Eq, PartialEq, ::worth_query_decl::WorthBinaryValue)]
        #[worth(name = #namespace, version = #version)]
        #vis struct #open { #(#members),* }
        impl ::worth_query_decl::lowering::WorthSettledRow for #ident {
            const SETTLED: ::worth_query_decl::lowering::SettledDecl = ::worth_query_decl::lowering::SettledDecl::#shape(
                ::worth_query_decl::lowering::EntityDecl::new(#name, ::worth_query_decl::lowering::TableId::new(#table), #version,
                    ::worth_query_decl::lowering::RowScope::Branch).fields(<Self as ::worth_query_decl::lowering::WorthRow>::FIELDS), #args) #with_detail;
            type Key = #key;
            type Open = #open;
            type Detail = #payload;
            fn open_slots(open: Self::Open) -> ::core::result::Result<::std::vec::Vec<::core::option::Option<::worth_query_decl::lowering::Value>>, ::worth_query_decl::Error> {
                ::core::result::Result::Ok(::std::vec![#(#values),*])
            }
        }
    })
}
