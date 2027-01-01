//! Answer rows expose their subject, never raw evidence or unchecked values.
use crate::attr::{Attrs, Entry, Value};
use crate::fields::{constant, persisted, Field};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, GenericArgument, Path, PathArguments, Result, Type};

fn argument<'a>(ty: &'a Type, wrapper: &str) -> Result<&'a Type> {
    if let Type::Path(path) = ty
        && let Some(last) = path.path.segments.last()
        && last.ident == wrapper
        && let PathArguments::AngleBracketed(args) = &last.arguments
        && args.args.len() == 1
        && let Some(GenericArgument::Type(inner)) = args.args.first()
    {
        return Ok(inner);
    }
    Err(Error::new_spanned(ty, format!("expected {wrapper}<T>")))
}

/// The marker of who supplies the value, and what the declaration records.
fn supplier(entry: &Entry) -> Result<(TokenStream, TokenStream)> {
    if matches!(entry.value, Value::Flag) {
        return Ok((
            quote!(::worth_query_decl::lowering::Computed),
            TokenStream::new(),
        ));
    }
    let marker = match entry.word()?.as_str() {
        "person" => quote!(::worth_query_decl::lowering::Person),
        "job" => {
            quote!(::worth_query_decl::lowering::ByJob<::worth_query_decl::lowering::JobAnswered>)
        }
        _ => {
            return Err(Error::new(
                entry.span(),
                "an answer is computed (`answer`), or supplied by `person` or `job`",
            ))
        }
    };
    Ok((marker, quote!(.__awaited())))
}

pub(crate) fn derive(
    input: &syn::DeriveInput,
    name: &str,
    version: u16,
    question: &Path,
    mut attrs: Attrs,
    fields: Vec<Field>,
) -> Result<TokenStream> {
    let (ident, row_vis) = (&input.ident, &input.vis);
    if let Some(scope) = attrs.take("scope")?
        && scope.word()? != "branch"
    {
        return Err(Error::new(scope.span(), "an answer is a branch entity"));
    }
    attrs.finish("name, version, scope = branch, answers = Question")?;
    let mut subject = None;
    let mut evidence = None;
    let mut answer = None;
    let mut source = None;
    let mut worker = false;
    for mut field in fields {
        let slot = if field.attrs.flag("evidence")? {
            &mut evidence
        } else if let Some(entry) = field.attrs.take("answer")? {
            worker = matches!(&entry.value,Value::Path(path) if path.is_ident("job"));
            source = Some(supplier(&entry)?);
            &mut answer
        } else {
            &mut subject
        };
        field
            .attrs
            .finish("one subject, #[worth(evidence)] and #[worth(answer)], #[worth(answer = person)] or #[worth(answer = job)]")?;
        if slot.is_some() {
            return Err(Error::new(
                field.ident.span(),
                "duplicate answer row field role",
            ));
        }
        *slot = Some((field.ident, field.ty, field.vis));
    }
    let (
        Some((subject, reference, vis)),
        Some((asked, proof, _)),
        Some((value, optional, _)),
        Some((supplier, awaited)),
    ) = (subject, evidence, answer, source)
    else {
        return Err(Error::new(ident.span(), "an answer requires one EntityRef subject, #[worth(evidence)] EvidenceRef<Question> and #[worth(answer)] Option<Value>"));
    };
    let owner = argument(&reference, "EntityRef")?;
    argument(&proof, "EvidenceRef")?;
    let output = argument(&optional, "Option")?;
    let handle = constant(&subject);
    let marker = crate::fields::field_marker(ident, &subject);
    let subject_name = persisted(&subject);
    let evidence_name = persisted(&asked);
    let table = worth_id::TableId::derive(name).get();
    Ok(quote! {
        impl ::worth_query_decl::__macro::__SingleWorthRole for #ident {}
        const _: () = { let _ = <#ident as ::worth_query_decl::lowering::WorthEntity>::ENTITY; };
        const _: fn(&#ident) = |row| {
            let _: &::worth_query_decl::EntityRef<#owner> = &row.#subject;
            let _: ::core::marker::PhantomData<::worth_query_decl::EvidenceRef<#question>> =
                ::core::marker::PhantomData::<#proof>;
            let _ = &row.#asked;
            let _: &::core::option::Option<#output> = &row.#value;
            fn typed<A: ::worth_query_decl::lowering::WorthAnswer>() {}
            typed::<#ident>();
        };
        #[doc(hidden)] #[allow(non_camel_case_types)] #row_vis struct #marker;
        impl ::worth_query_decl::lowering::FieldMarker for #marker {
            type Slot = ::worth_query_decl::__macro::FieldSlot<#ident, 0>;
            const POSITION: u16=0;
        }
        impl ::worth_query_decl::lowering::GroupField<0> for #ident {type Marker=#marker;type Value=#reference;type Key=#reference;}
        impl #ident {
            #vis const #handle: ::worth_query_decl::lowering::FieldRef<Self, #reference,#marker> =
                ::worth_query_decl::lowering::FieldRef::new(0);
        }
        impl ::worth_query_decl::lowering::WorthRow for #ident {
            type Kind = ();
            const DISPATCHES_JOB:bool=#worker;
            const ROW_NAME: &'static str = #name;
            const VERSION: u16 = #version;
            const FIELDS: &'static [::worth_query_decl::lowering::FieldDecl] = &[
                ::worth_query_decl::lowering::FieldDecl::of::<#reference>(#subject_name).weak_ref("historical subject of a witnessed question"),
                ::worth_query_decl::lowering::FieldDecl::of::<[u8; 32]>(#evidence_name),
            ];
            fn into_slots(self) -> ::core::result::Result<::std::vec::Vec<::core::option::Option<::worth_query_decl::lowering::Value>>, ::worth_query_decl::Error> {
                ::core::result::Result::Err(::worth_query_decl::Error::Withheld { field: #evidence_name })
            }
            fn from_slots(_: &[::core::option::Option<::worth_query_decl::lowering::Value>]) -> ::core::result::Result<Self, ::worth_query_decl::Error> {
                ::core::result::Result::Err(::worth_query_decl::Error::Withheld { field: #evidence_name })
            }
        }
        impl ::worth_query_decl::lowering::WorthEntity for #ident {
            type Origin = ::worth_query_decl::lowering::AnswerOrigin<#question, #owner, #output, #supplier>;
            type Profile = ::worth_query_decl::lowering::Ordinary;
            type Key = ::worth_query_decl::lowering::NoKey;
            type Openness = ::worth_query_decl::lowering::Openness<false>;
            type View = #reference;
            const ENTITY: ::worth_query_decl::lowering::EntityDecl = ::worth_query_decl::lowering::EntityDecl::new(
                #name, ::worth_query_decl::lowering::TableId::new(#table), #version, ::worth_query_decl::lowering::RowScope::Branch
            ).fields(<Self as ::worth_query_decl::lowering::WorthRow>::FIELDS).__answers::<#question, #owner>() #awaited;
            fn view(slots: &[::core::option::Option<::worth_query_decl::lowering::DisclosedField>]) -> ::core::result::Result<Self::View, ::worth_query_decl::Error> {
                ::worth_query_decl::lowering::disclosed_slot(slots.first().and_then(::core::option::Option::as_ref), #subject_name)?
                    .present().ok_or(::worth_query_decl::Error::Withheld { field: #subject_name })
            }
        }
    })
}
