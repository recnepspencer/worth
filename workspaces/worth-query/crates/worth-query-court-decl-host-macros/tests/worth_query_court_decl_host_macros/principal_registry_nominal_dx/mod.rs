//! A principal registry using nominal record columns. The
//! registry names the principal and directory columns as nominal
//! `Row::COL.field` selectors, and onboarding, status changes and the
//! account's uniqueness behave as with legacy selectors.
mod branch_status_court;
mod courts;
mod legacy;
mod migration_courts;
mod program;
mod schema;
