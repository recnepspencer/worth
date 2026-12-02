//! A principal registry over records that declare no `legacy_aliases`: the
//! registry names the principal and directory columns as nominal
//! `Row::COL.field` selectors, and onboarding, status changes and the
//! account's uniqueness behave as with legacy selectors.
mod courts;
mod program;
mod schema;
