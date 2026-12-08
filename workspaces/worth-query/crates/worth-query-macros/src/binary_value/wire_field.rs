//! Emits the binary column field shape and its symmetric field traversal.

use super::grammar::{BinaryCase, BinaryValueDeclaration};
use super::hygiene::HygienicNames;
use crate::grammar::Header;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Ident, Index, LitInt, Member};

pub(super) fn emit_wire_field(
    header: &Header<'_>,
    spec: &BinaryValueDeclaration,
    names: &HygienicNames,
    aschema: &TokenStream,
) -> TokenStream {
    let name = header.ident;
    let binding = &spec.binding;
    let (parameters, arguments, constraints) = header.split();
    let writer = &names.writer_param;
    let input = &names.reader_param;
    let value = &names.value_param;
    let field = quote!(#aschema::BinaryColumnField);
    let derived = quote!(#aschema::DerivedBinaryColumn);
    let denial = quote!(#aschema::ValueCodecDenial);
    let shape = emit_shape(spec, aschema, &field);
    let max = spec.max_bytes.map_or_else(
        || quote!(::core::option::Option::None),
        |bound| quote!(::core::option::Option::Some(#bound)),
    );
    let mut cases = spec
        .cases
        .iter()
        .map(|case| emit_case(case, names, &field, name, spec.tag_repr.as_ref()));
    let (encode, decode) = if let Some(repr) = &spec.tag_repr {
        let tag = &names.tag_local;
        let repr = quote!(::core::primitive::#repr);
        let (encodes, decodes): (Vec<_>, Vec<_>) = cases.unzip();
        (
            quote!(match self { #(#encodes),* }),
            quote! {
                let #tag = <#repr as #field>::read_field(#input)?;
                match #tag {
                    #(#decodes,)*
                    _ => return ::core::result::Result::Err(#denial::NonCanonicalEncoding),
                }
            },
        )
    } else {
        let (encode, decode) = cases.next().expect("a struct has one case");
        (quote!(match self { #encode }), decode)
    };
    let check = header.generics.params.is_empty().then(|| {
        quote! {
            const _: ::core::primitive::usize = <#name as #derived>::MAXIMUM_WIRE_BYTES;
        }
    });

    quote! {
        #check

        impl #parameters #derived for #name #arguments #constraints {
            const MAXIMUM_WIRE_BYTES: ::core::primitive::usize = <Self as #field>::SHAPE.maximum(#max);

            fn write_payload(
                &self,
                #writer: &mut dyn #aschema::BinaryValueWriter,
            ) -> ::core::result::Result<(), #denial> {
                let #writer = &mut #aschema::BinaryColumnWriter::new(
                    #writer, <Self as #derived>::MAXIMUM_WIRE_BYTES,
                );
                #encode
                ::core::result::Result::Ok(())
            }

            fn read_payload(
                #input: &mut #aschema::BinaryColumnReader<'_, '_, '_>,
            ) -> ::core::result::Result<Self, #denial> {
                #input.within(<Self as #derived>::MAXIMUM_WIRE_BYTES, |#input| {
                    ::core::result::Result::Ok({ #decode })
                })
            }
        }

        impl #parameters #field for #name #arguments #constraints {
            const SHAPE: #aschema::BinaryColumnShape = #shape;

            fn write_field(
                &self,
                #writer: &mut dyn #aschema::BinaryValueWriter,
            ) -> ::core::result::Result<(), #denial> {
                <#binding #arguments as #aschema::ApplicationScalarValueBinding>::validate(self)
                    .map_err(|_| #denial::Malformed)?;
                <Self as #derived>::write_payload(self, #writer)
            }

            fn read_field(
                #input: &mut #aschema::BinaryColumnReader<'_, '_, '_>,
            ) -> ::core::result::Result<Self, #denial> {
                let #value = <Self as #derived>::read_payload(#input)?;
                <#binding #arguments as #aschema::ApplicationScalarValueBinding>::validate(&#value)
                    .map_err(|_| #denial::Malformed)?;
                ::core::result::Result::Ok(#value)
            }
        }
    }
}

fn emit_shape(
    spec: &BinaryValueDeclaration,
    aschema: &TokenStream,
    field: &TokenStream,
) -> TokenStream {
    let empty = quote!(#aschema::BinaryColumnShape::EMPTY);
    let mut footprints = spec.cases.iter().map(|case| {
        let fields = case.fields.iter().map(|field| &field.ty);
        quote!(#empty #(.then(<#fields as #field>::SHAPE))*)
    });
    let first = footprints
        .next()
        .expect("a binary value has at least one case");
    let variants = quote!(#first #(.or(#footprints))*);
    spec.tag_repr.as_ref().map_or_else(
        || variants.clone(),
        |repr| quote!(<::core::primitive::#repr as #field>::SHAPE.then(#variants)),
    )
}

fn emit_case(
    case: &BinaryCase,
    names: &HygienicNames,
    field: &TokenStream,
    name: &Ident,
    tag_repr: Option<&Ident>,
) -> (TokenStream, TokenStream) {
    let prefix = case
        .variant
        .as_ref()
        .map_or_else(|| quote!(#name), |variant| quote!(#name::#variant));
    let locals = &names.field_locals[..case.fields.len()];
    let members = case.fields.iter().enumerate().map(|(i, item)| {
        item.ident
            .clone()
            .map_or_else(|| Member::Unnamed(Index::from(i)), Member::Named)
    });
    let constructor = quote!(#prefix { #(#members: #locals),* });
    let writer = &names.writer_param;
    let input = &names.reader_param;
    let writes = case.fields.iter().zip(locals).map(|(item, local)| {
        let ty = &item.ty;
        quote_spanned!(ty.span()=> <#ty as #field>::write_field(#local, #writer)?;)
    });
    let reads = case.fields.iter().zip(locals).map(|(item, local)| {
        let ty = &item.ty;
        quote_spanned!(ty.span()=> let #local = <#ty as #field>::read_field(#input)?;)
    });
    if let Some(tag) = case.tag {
        let repr = tag_repr.expect("enum tag representation");
        let tag = LitInt::new(&format!("{tag}{repr}"), name.span());
        (
            quote!(#constructor => { #field::write_field(&#tag, #writer)?; #(#writes)* }),
            quote!(#tag => { #(#reads)* #constructor }),
        )
    } else {
        (
            quote!(#constructor => { #(#writes)* }),
            quote!({ #(#reads)* #constructor }),
        )
    }
}
