//! Derives a canonical, metered binding for binary column values.
mod emit;
mod grammar;
mod hygiene;
#[cfg(test)]
mod tests;
mod wire_field;

use proc_macro2::TokenStream;
use syn::DeriveInput;

pub(crate) const DERIVE: &str = "WorthBinaryValue";

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let spec = grammar::BinaryValueDeclaration::parse(input)?;
    Ok(emit::binary_value(input, &spec))
}
