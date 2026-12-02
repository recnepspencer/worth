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
            quote!(.optional_record(#record, self.#member))
        } else {
            let column = column.required(member.span(), DERIVE)?;
            quote!(.field(#column, self.#member))
        });
    }
    let frag = fragment();
    // Every change but the last propagates its refusal; the last change's
    // result is the edit's, so no `Ok(..?)` reaches a consumer's clippy.
    let body = match changes.split_last() {
        Some((last, earlier)) => quote!(#frag::EntityEdit::new() #(#earlier?)* #last),
        None => quote!(::core::result::Result::Ok(#frag::EntityEdit::new())),
    };
    Ok(quote! {
        impl #parameters #name #arguments #constraints {
            #vis fn into_edit(self) -> ::core::result::Result<
                #frag::EntityEdit<#fragment_type, #entity, #aspect>, #frag::RecordRefusal,
            > {
                #body
            }
        }
    })
}

#[cfg(test)]
mod tests {
    fn into_edit_body(fields: &str) -> String {
        let source = format!(
            "#[worth_query(fragment = Fragment, entity = Task, aspect = Facts)] struct Patch {{ {fields} }}"
        );
        let input = syn::parse_str(&source).expect("the patch is a Rust item");
        let expansion = super::expand(&input)
            .expect("the patch expands")
            .to_string();
        let (_, body) = expansion
            .split_once("RecordRefusal , > {")
            .expect("into_edit returns the edit or its refusal");
        body.to_owned()
    }

    /// The last change's result is the edit's result: rewrapping it as
    /// `Ok(..?)` is what clippy reports as `needless_question_mark` in every
    /// consumer crate that derives an edit.
    #[test]
    fn the_last_change_is_returned_without_rewrapping_its_result() {
        let body = into_edit_body(
            "#[worth_query(column = TITLE)] title: FieldEdit<String>, \
             #[worth_query(optional_record = Row::COL.schedule)] schedule: FieldEdit<Schedule>,",
        );
        assert!(
            body.contains(
                ". field (TITLE , self . title) ? . optional_record (Row :: COL . schedule , self . schedule) }"
            ),
            "{body}"
        );
        assert!(!body.contains("Ok"), "{body}");

        let single = into_edit_body("#[worth_query(column = TITLE)] title: FieldEdit<String>,");
        assert!(
            single.contains("EntityEdit :: new () . field (TITLE , self . title) }"),
            "{single}"
        );

        let empty = into_edit_body("marker: ::core::marker::PhantomData<()>,");
        assert!(
            empty.contains(":: core :: result :: Result :: Ok (") && !empty.contains('?'),
            "{empty}"
        );
    }
}
