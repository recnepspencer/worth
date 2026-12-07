use crate::facade_paths::declaration;
use crate::grammar::{unknown_key, value, visit_keys, Once};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Expr, Type};

const DERIVE: &str = "WorthCrossBranchProjection";
const KEYS: &[&str] = &["schema", "ability"];

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut schema = Once::<Type>::new("schema");
    let mut ability = Once::<Expr>::new("ability");
    visit_keys(&input.attrs, |key, meta| match key {
        "schema" => schema.set(meta, value(meta)?),
        "ability" => ability.set(meta, value(meta)?),
        _ => Err(unknown_key(meta, DERIVE, KEYS)),
    })?;
    let name = &input.ident;
    let schema = schema.required(name.span(), DERIVE)?;
    let ability = ability.required(name.span(), DERIVE)?;
    let (generics, arguments, constraints) = input.generics.split_for_impl();
    let declaration = declaration();
    Ok(quote! {
        impl #generics #declaration::cross_branch_projection::CrossBranchProjectionDeclaration
            for #name #arguments #constraints
        {
            type Schema = #schema;

            const ABILITY: #declaration::cross_branch_projection::CrossBranchProjectionAbility<Self::Schema> =
                #declaration::cross_branch_projection::CrossBranchProjectionAbility::declared(#ability);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_ability_reports_the_required_attribute() {
        let input = syn::parse_quote! {
            #[worth_query(schema = Schema)]
            struct Projection;
        };
        let error = expand(&input).unwrap_err();
        assert_eq!(
            error.to_string(),
            "#[derive(WorthCrossBranchProjection)] requires `#[worth_query(ability = ..)]`"
        );
    }
}
