//! The ability expressions derives accept (`ability = Read`,
//! `deny_on(Approve, Acme::Publish)`, `capability = Acme::SeeSalary`): a
//! built-in word or a `#[derive(WorthAbilities)]` variant, lowered to a
//! constant expression.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, Ident, Path, Result};

const BUILTIN: [&str; 12] = [
    "Read",
    "ReadSensitive",
    "Reveal",
    "Write",
    "Merge",
    "Approve",
    "Enter",
    "Commit",
    "Fork",
    "Protect",
    "BreakGlass",
    "Delete",
];

/// One ability as a constant expression: a built-in word (`Read`,
/// `Ability::Read`) or a `WorthAbilities` variant (`Acme::Publish`).
pub(crate) fn ability(path: &Path) -> Result<TokenStream> {
    let segments: Vec<&Ident> = path.segments.iter().map(|s| &s.ident).collect();
    let builtin = match segments.as_slice() {
        [word] => Some(*word),
        [qualifier, word] if *qualifier == "Ability" => Some(*word),
        _ => None,
    };
    match builtin {
        Some(word) if BUILTIN.iter().any(|builtin| word == builtin) => {
            Ok(quote!(::worth_query_decl::Ability::#word))
        }
        Some(word) => Err(Error::new_spanned(
            path,
            format!("`{word}` is not an ability: use a built-in one ({}) or a #[derive(WorthAbilities)] variant such as `AcmeAbility::Publish`", BUILTIN.join(", ")),
        )),
        None => Ok(quote!((#path).ability())),
    }
}

/// The domain slot of `path`, a `#[derive(WorthAbilities)]` variant, as a
/// constant expression; a built-in ability is refused.
pub(crate) fn domain_slot(path: &Path) -> Result<TokenStream> {
    let segments: Vec<&Ident> = path.segments.iter().map(|s| &s.ident).collect();
    match segments.as_slice() {
        [_] => Err(Error::new_spanned(path, "a capability field is gated by a domain ability: name a #[derive(WorthAbilities)] variant such as `AcmeAbility::SeeSalary`")),
        [qualifier, _] if *qualifier == "Ability" => Err(Error::new_spanned(path, "a capability field is gated by a domain ability, not a built-in one: name a #[derive(WorthAbilities)] variant such as `AcmeAbility::SeeSalary`")),
        _ => Ok(quote!((#path).slot())),
    }
}

/// The rights holding `paths`, as a constant expression.
pub(crate) fn rights(paths: &[Path]) -> Result<TokenStream> {
    let abilities = paths.iter().map(ability).collect::<Result<Vec<_>>>()?;
    Ok(quote!(::worth_query_decl::Rights::NONE #(.with(#abilities))*))
}
