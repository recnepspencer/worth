//! An exclusive enum's cases lower to the existing fragment case roster.
//!
//! `bindings` is needed by inline cases, whose rows, columns and aspects are
//! declared in the module `cases_mod` (default `{row}_cases`). `fragment` and
//! `entity` also give every inline case its `Row::COL` selectors and present
//! the enum to `View::write_one_of`, one-of access clauses and projections.
use crate::case::snake_case;
use crate::facade_paths::{declaration, fragment};
use crate::grammar::{
    enum_variants, member_name, unknown_key, value, visit_keys, wire_name, Header, Once,
};
use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use std::collections::BTreeSet;
use syn::{DeriveInput, Fields, Ident, LitStr, Type, Variant};

const DERIVE: &str = "WorthQueryOneOf";
const KEYS: &[&str] = &["group", "bindings", "fragment", "entity", "cases_mod"];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut group = Once::<Ident>::new("group");
    let mut bindings = Once::<Type>::new("bindings");
    let mut fragment_type = Once::<Type>::new("fragment");
    let mut entity = Once::<Type>::new("entity");
    let mut cases_mod = Once::<Ident>::new("cases_mod");
    visit_keys(&input.attrs, |key, meta| match key {
        "group" => group.set(meta, value(meta)?),
        "bindings" => bindings.set(meta, value(meta)?),
        "fragment" => fragment_type.set(meta, value(meta)?),
        "entity" => entity.set(meta, value(meta)?),
        "cases_mod" => cases_mod.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let owner_span = fragment_type.span().or(entity.span());
    let owner = match (fragment_type.optional(), entity.optional()) {
        (Some(fragment), Some(entity)) => Some((fragment, entity)),
        (None, None) => None,
        _ => {
            return Err(syn::Error::new(
                owner_span.unwrap_or(input.ident.span()),
                "`fragment` and `entity` declare the one-of's owner together",
            ))
        }
    };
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
    let module = cases_mod.optional().unwrap_or_else(|| {
        format_ident!("{}_cases", snake_case(&member_name(row)), span = row.span())
    });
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
            declarations.push(case.inline(
                &header,
                bindings,
                owner.as_ref(),
                &decl,
                &case_row,
                &marker,
            ));
        }
    }
    let conversions = cases.iter().map(|case| case.conversion(&header, &module));
    let value = owner
        .as_ref()
        .map(|owner| value_impl(&header, &group, owner, &cases, &module));
    let roster = case_roster(&frag, &markers);
    let group_declaration = if header.generics.params.is_empty() {
        quote!(#vis struct #group;)
    } else {
        quote!(
            #vis struct #group #parameters
                (::core::marker::PhantomData<fn() -> #row #arguments>) #constraints;
        )
    };
    let module_doc = format!("The inline case rows and aspects of [`{row}`].");
    Ok(quote! {
        #group_declaration
        #[doc = #module_doc]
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
        #value
    })
}

/// The enum presents its active case as that case's own row.
fn value_impl(
    header: &Header<'_>,
    group: &Ident,
    (fragment_type, entity): &(Type, Type),
    cases: &[Case<'_>],
    module: &Ident,
) -> TokenStream {
    let frag = fragment();
    let row = header.ident;
    let (parameters, arguments, constraints) = header.split();
    let arms = cases.iter().map(|case| case.visit(header, module));
    quote! {
        impl #parameters #frag::DeclaredOneOf for #group #arguments #constraints {
            const NAME: &'static str = stringify!(#group);

            type Fragment = #fragment_type;
            type Entity = #entity;
        }
        impl #parameters #frag::WorthQueryOneOfValue<#fragment_type, #entity>
            for #row #arguments #constraints
        {
            type Group = #group #arguments;
            fn visit_case<__WorthVisitor: #frag::OneOfCaseVisitor<#fragment_type>>(
                &self,
                __worth_visitor: __WorthVisitor,
            ) -> __WorthVisitor::Output {
                match self { #(#arms)* }
            }
        }
    }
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
        owner: Option<&(Type, Type)>,
        decl: &TokenStream,
        case_row: &Ident,
        marker: &Ident,
    ) -> TokenStream {
        let row = header.ident;
        let name = &self.name;
        let (parameters, arguments, constraints) = header.split();
        let fields = self.variant.fields.iter().map(|field| {
            let (attrs, name, ty) = (&field.attrs, &field.ident, &field.ty);
            quote!(#(#attrs)* pub #name: #ty)
        });
        let phantom = (!header.generics.params.is_empty()).then(|| {
            quote!(
                __worth_case_owner: ::core::marker::PhantomData<fn() -> #row #arguments>,
            )
        });
        let owner =
            owner.map(|(fragment, entity)| quote!(, fragment = #fragment, entity = #entity));
        let doc = format!("The stored row of case `{}`.", self.variant.ident);
        quote! {
            #[doc = #doc]
            #[derive(#decl::WorthQueryRecord)]
            #[worth_query(bindings = #bindings, aspect = #marker, name = #name #owner)]
            pub struct #case_row #parameters #constraints {
                #(#fields,)*
                #phantom
            }
        }
    }

    fn visit(&self, header: &Header<'_>, module: &Ident) -> TokenStream {
        let variant = &self.variant.ident;
        if let Some(aspect) = &self.aspect {
            return quote! {
                Self::#variant(value) => __worth_visitor.case::<#aspect>(value),
            };
        }
        let (_, arguments, _) = header.split();
        let (case_row, marker) = case_names(self.variant);
        let members: Vec<_> = self
            .variant
            .fields
            .iter()
            .map(|field| &field.ident)
            .collect();
        let binders: Vec<_> = (0..members.len())
            .map(|index| Ident::new(&format!("__worth_case_field_{index}"), Span::mixed_site()))
            .collect();
        let pattern = match &self.variant.fields {
            Fields::Unit => quote!(Self::#variant),
            _ => quote!(Self::#variant { #(#members: #binders,)* }),
        };
        let phantom = (!header.generics.params.is_empty())
            .then(|| quote!(__worth_case_owner: ::core::marker::PhantomData,));
        quote! {
            #pattern => __worth_visitor.case::<#module::#marker #arguments>(
                &#module::#case_row {
                    #(#members: ::core::clone::Clone::clone(#binders),)*
                    #phantom
                },
            ),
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
