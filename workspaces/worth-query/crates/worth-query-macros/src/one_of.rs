//! An exclusive enum's cases lower to the existing fragment case roster.
use crate::facade_paths::{declaration, fragment};
use crate::grammar::{enum_variants, unknown_key, value, visit_keys, wire_name, Header, Once};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use std::collections::BTreeSet;
use syn::{DeriveInput, Fields, Ident, LitStr, Type, Variant};

const DERIVE: &str = "WorthQueryOneOf";

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut group = Once::<Ident>::new("group");
    let mut bindings = Once::<Type>::new("bindings");
    visit_keys(&input.attrs, |key, meta| match key {
        "group" => group.set(meta, value(meta)?),
        "bindings" => bindings.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, DERIVE, &["group", "bindings"])),
    })?;
    let header = Header::new(input);
    let (row, vis) = (header.ident, header.visibility);
    let (parameters, arguments, constraints) = header.split();
    let group = group
        .optional()
        .unwrap_or_else(|| format_ident!("{row}Cases"));
    let bindings = bindings.optional();
    let variants = enum_variants(input, DERIVE, "a record case")?;
    let mut names = BTreeSet::new();
    let cases = variants
        .iter()
        .map(|variant| Case::parse(variant, &mut names))
        .collect::<syn::Result<Vec<_>>>()?;
    let module = format_ident!("__worth_cases_{row}");
    let (decl, frag) = (declaration(), fragment());
    let mut markers = Vec::new();
    let mut declarations = Vec::new();
    for case in &cases {
        if let Some(marker) = &case.aspect {
            markers.push(quote!(#marker));
        } else {
            let Some(bindings) = &bindings else {
                return Err(syn::Error::new_spanned(
                    case.variant,
                    "inline cases require `bindings = ..`",
                ));
            };
            let (case_row, marker) = case_names(case.variant);
            markers.push(quote!(#module::#marker #arguments));
            declarations.push(case.inline(&header, bindings, &decl, &case_row, &marker));
        }
    }
    let conversions = cases.iter().map(|case| case.conversion(&header, &module));
    let roster = case_roster(&frag, &markers);
    let group_declaration = if header.generics.params.is_empty() {
        quote!(#vis struct #group;)
    } else {
        quote!(
            #vis struct #group #parameters
                (::core::marker::PhantomData<fn() -> #row #arguments>) #constraints;
        )
    };
    Ok(quote! {
        #group_declaration
        #[doc(hidden)]
        #[allow(non_snake_case)]
        #vis mod #module {
            #[allow(unused_imports)]
            use super::*;
            #(#declarations)*
        }
        impl #parameters #frag::OneOf for #group #arguments #constraints {
            type Row = #row #arguments;
            type Cases = #roster;
        }
        #(#conversions)*
    })
}

struct Case<'a> {
    variant: &'a Variant,
    name: LitStr,
    aspect: Option<Type>,
}

impl<'a> Case<'a> {
    fn parse(variant: &'a Variant, names: &mut BTreeSet<String>) -> syn::Result<Self> {
        let mut name = Once::<LitStr>::new("rename");
        let mut aspect = Once::<Type>::new("case");
        visit_keys(&variant.attrs, |key, meta| match key {
            "rename" => name.set(meta, value(meta)?),
            "case" => aspect.set(meta, value(meta)?),
            _ => Err(unknown_key(meta, DERIVE, &["rename", "case"])),
        })?;
        let kind = aspect.is_set();
        name.refuse_unless(!kind, "a case whose aspect already owns its name")?;
        match &variant.fields {
            Fields::Unit | Fields::Named(_) if !kind => {}
            Fields::Unnamed(fields) if fields.unnamed.len() == 1 && kind => {}
            _ => return Err(syn::Error::new_spanned(
                variant,
                "use a unit or named-field case, or `#[worth_query(case = Aspect)] Variant(Row)`",
            )),
        }
        let name = wire_name(name.optional(), &variant.ident, "case")?;
        if !kind && !names.insert(name.value()) {
            return Err(syn::Error::new_spanned(&name, "duplicate case name"));
        }
        Ok(Self {
            variant,
            name,
            aspect: aspect.optional(),
        })
    }

    fn inline(
        &self,
        header: &Header<'_>,
        bindings: &Type,
        decl: &TokenStream,
        case_row: &Ident,
        marker: &Ident,
    ) -> TokenStream {
        let row = header.ident;
        let name = &self.name;
        let (parameters, arguments, constraints) = header.split();
        let fields = self.variant.fields.iter().map(|field| {
            let (attrs, name, ty) = (&field.attrs, &field.ident, &field.ty);
            quote!(#(#attrs)* pub(super) #name: #ty)
        });
        let phantom = (!header.generics.params.is_empty()).then(|| {
            quote!(
                __worth_case_owner: ::core::marker::PhantomData<fn() -> #row #arguments>,
            )
        });
        quote! {
            #[derive(#decl::WorthQueryRecord)]
            #[worth_query(bindings = #bindings, aspect = #marker, name = #name)]
            pub struct #case_row #parameters #constraints {
                #(#fields,)*
                #phantom
            }
        }
    }

    fn conversion(&self, header: &Header<'_>, module: &Ident) -> TokenStream {
        let (parameters, arguments, constraints) = header.split();
        let enum_name = header.ident;
        let variant = &self.variant.ident;
        let (case_row, _) = case_names(self.variant);
        let (row, convert) = match &self.variant.fields {
            Fields::Unnamed(fields) => {
                let ty = &fields.unnamed[0].ty;
                (quote!(#ty), quote!(Self::#variant(value)))
            }
            Fields::Named(fields) => {
                let members = fields.named.iter().map(|field| &field.ident);
                (
                    quote!(#module::#case_row #arguments),
                    quote!(Self::#variant { #(#members: value.#members,)* }),
                )
            }
            Fields::Unit => (
                quote!(#module::#case_row #arguments),
                quote!({ let _ = value; Self::#variant }),
            ),
        };
        quote! {
            impl #parameters ::core::convert::From<#row> for #enum_name #arguments #constraints {
                fn from(value: #row) -> Self { #convert }
            }
        }
    }
}

fn case_names(variant: &Variant) -> (Ident, Ident) {
    let name = crate::grammar::member_name(&variant.ident);
    (format_ident!("{name}Row"), format_ident!("{name}Aspect"))
}

fn case_roster(fragment: &TokenStream, cases: &[TokenStream]) -> TokenStream {
    let mut groups = cases.chunks(8).map(|group| quote!((#(#group,)*)));
    let first = groups.next().expect("one-of has at least one case");
    groups.fold(
        first,
        |left, right| quote!(#fragment::JoinCases<#left, #right>),
    )
}
