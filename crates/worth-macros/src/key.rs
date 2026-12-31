//! A nominal key with a fixed, ordered list of framed parts.
use crate::attr::Attrs;
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::{spanned::Spanned, Data, DeriveInput, Error, Member, Result};

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    let name = attrs.name("acme.key")?;
    let version: u16 = attrs
        .required("version", "declare the key version")?
        .int()?;
    if version == 0 || !worth_id::is_persisted_name(&name) {
        return Err(Error::new(
            ident.span(),
            "expected a dotted key name and positive version",
        ));
    }
    let owner = if let Some(entry) = attrs.take("life")? {
        if entry.word()? != "owner" {
            return Err(Error::new(entry.span(), "expected life = owner"));
        }
        true
    } else {
        false
    };
    attrs.finish("name, version, life")?;
    let Data::Struct(data) = input.data else {
        return Err(Error::new(ident.span(), "a key is a struct"));
    };
    let mut fingerprint =
        quote!(::worth_query_decl::lowering::TypeFingerprint::__derived_new(#name,#version));
    let mut writes = Vec::new();
    let mut reads = Vec::new();
    let mut visits = Vec::new();
    let mut lives = Vec::new();
    for (index, field) in data.fields.iter().enumerate() {
        let ty = &field.ty;
        let member = field
            .ident
            .clone()
            .map(Member::Named)
            .unwrap_or_else(|| Member::Unnamed(index.into()));
        let label = field
            .ident
            .as_ref()
            .map_or_else(|| index.to_string(), crate::fields::persisted);
        fingerprint.extend(quote!(.__derived_field(#label, <#ty as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT)));
        lives.push(
            quote_spanned!(ty.span()=> <#ty as ::worth_query_decl::lowering::KeyPart>::HAS_LIFE),
        );
        visits.push(quote_spanned!(ty.span()=> <#ty as ::worth_query_decl::lowering::KeyPart>::visit_part(&self.#member,visit);));
        writes.push(quote!(out.write_opaque(::worth_query_decl::lowering::encode_column(&self.#member)?.as_bytes(), ::worth_query_decl::lowering::ColumnWriter::MAX_OPAQUE_BYTES)?;));
        reads.push(quote!(#member: ::worth_query_decl::lowering::decode_admitted::<#ty>(&input.read_opaque(::worth_query_decl::lowering::ColumnWriter::MAX_OPAQUE_BYTES)?, ::worth_query_decl::lowering::DecodeBudget::STORED)?));
    }
    let (life, check) = if owner {
        (quote!(Owner), quote!())
    } else {
        (
            quote!(Authored),
            quote_spanned!(ident.span()=> const _: () = ::core::assert!(<#ident as ::worth_query_decl::lowering::KeyPart>::HAS_LIFE, "a WorthKey needs an authored EntityRef or life = owner");),
        )
    };
    Ok(quote! {
        #check
        impl ::worth_query_decl::WorthBinaryValue for #ident {
            const FINGERPRINT: ::worth_query_decl::lowering::TypeFingerprint = #fingerprint;
            const MIN_WIRE_BYTES: usize = 7 + #name.len();
            fn encode(&self,out:&mut ::worth_query_decl::lowering::ColumnWriter) -> ::core::result::Result<(),::worth_query_decl::lowering::ValueError> {
                out.write_tag_u8(1);
                out.write_opaque(#name.as_bytes(),::worth_query_decl::lowering::ColumnWriter::MAX_OPAQUE_BYTES)?;
                out.write_tag_u16(#version);
                #(#writes)*
                ::core::result::Result::Ok(())
            }
            fn decode(input:&mut ::worth_query_decl::lowering::ColumnReader<'_>) -> ::core::result::Result<Self,::worth_query_decl::lowering::ValueError> {
                if input.read_tag_u8()? != 1 || input.read_opaque(#name.len())? != #name.as_bytes() || input.read_tag_u16()? != #version {
                    return ::core::result::Result::Err(::worth_query_decl::lowering::ValueError::NonCanonical {reason:"wrong emission key header"});
                }
                ::core::result::Result::Ok(Self { #(#reads),* })
            }
        }
        impl ::worth_query_decl::__macro::__KeyRecord for #ident {
            const HAS_ORIGIN:bool = false #(|| #lives)*;
            fn origins(&self,visit:&mut impl FnMut(::worth_query_decl::lowering::TableId,::worth_query_decl::EntityId)) { #(#visits)* }
        }
        impl ::worth_query_decl::lowering::WorthKey for #ident {
            const KEY: ::worth_query_decl::lowering::KeyDecl = ::worth_query_decl::lowering::KeyDecl {
                name:#name, version:#version, fingerprint:<Self as ::worth_query_decl::WorthBinaryValue>::FINGERPRINT,
                life: ::worth_query_decl::lowering::KeyLife::#life
            };
        }
        #[allow(dead_code)]
        impl #ident {
            pub fn encode_key(&self) -> ::core::result::Result<::worth_query_decl::lowering::RawBytes, ::worth_query_decl::Error> {
                <Self as ::worth_query_decl::lowering::WorthKey>::encode_key(self)
            }
            pub fn decode_key(bytes: &::worth_query_decl::lowering::RawBytes) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                <Self as ::worth_query_decl::lowering::WorthKey>::decode_key(bytes)
            }
        }
    })
}
