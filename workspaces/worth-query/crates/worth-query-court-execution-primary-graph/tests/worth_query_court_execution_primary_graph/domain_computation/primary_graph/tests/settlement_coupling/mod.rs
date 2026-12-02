//! A settlement roots its coupled producers in its own commit: sources come
//! from the candidate's write footprint, and Native binds only their owners.
mod admission;
mod coupling;
mod sources;

mod publication;
mod staged_publication;
