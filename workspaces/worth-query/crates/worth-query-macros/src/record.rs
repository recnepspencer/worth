//! `#[derive(WorthQueryRecord)]`: an aspect and its record from one row struct.
//!
//! Struct keys: `bindings = Codecs` (the fragment's binding set), `aspect =
//! Marker` (the aspect marker this derive declares), `name = ".."` (the
//! aspect's persisted name, default the marker name) and, together,
//! `fragment = F, entity = E` to also declare one `FieldSelection` alias per
//! column, named after the column, and nominal selectors under `Row::COL`.
//! Use `columns_only` to omit the compatibility aliases. Field keys: `column = ".."` (default the
//! field name in PascalCase), `equality`, `read_only` and `unique`.
//! `Option<T>` fields are optional columns of `T`.
use proc_macro2::TokenStream;
use syn::DeriveInput;

mod emit;
mod grammar;
mod selectors;
mod shape;
#[cfg(test)]
mod tests;

pub(crate) const DERIVE: &str = "WorthQueryRecord";

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let fields = crate::grammar::named_fields(input, DERIVE)?;
    let record = grammar::RecordDeclaration::parse(input, fields)?;
    Ok(emit::record(input, &record))
}
