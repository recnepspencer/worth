use syn::LitStr;

pub(crate) fn validate_identifier_token(lit: &LitStr, key: &str) -> syn::Result<()> {
    require_identifier_text(lit, || {
        format!("`{key}` must be non-empty and contain no whitespace")
    })
}

pub(crate) fn require_identifier_text(
    lit: &LitStr,
    message: impl FnOnce() -> String,
) -> syn::Result<()> {
    if worth_foundational_identities::facade::is_valid_identifier_text(&lit.value()) {
        Ok(())
    } else {
        Err(syn::Error::new(lit.span(), message()))
    }
}
