//! Staged members against a real filesystem Store home: adoption by the
//! final value, reclamation of aborted, dropped and reopened sessions, and
//! fail-closed authority. The state machine they exercise is modeled in
//! `specs/lean/anchored_staged_members`.

mod authority;
mod checkpoint_manifest_pins;
mod fixture;
mod lifecycle;
mod publication;
mod reclamation;
mod retention;
