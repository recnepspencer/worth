use crate::denial::{
    WorthQueryPackageArchiveDenial as Denial, WorthQueryPackageArchiveDenialKind as Kind,
};

pub(crate) fn validate_descriptive_text(value: &str) -> Result<(), Denial> {
    if value.trim().is_empty()
        || value.trim() != value
        || worth_foundational_identities::facade::has_control_characters(value)
    {
        return Err(Denial::new(Kind::InvalidEnvelopeText));
    }
    Ok(())
}
