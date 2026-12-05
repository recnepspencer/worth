//! Immutable commit ancestry and reachability for Runtime World history.

#![forbid(unsafe_code)]

mod dag;

pub mod facade;

#[cfg(test)]
mod tests;
