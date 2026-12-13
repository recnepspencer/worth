//! Bounded delivery of published items to subscribers that read at their
//! own pace.
//!
//! A [`DeliveryWindow`] retains the newest `capacity` items, and at most
//! `max_bytes` of their charged bytes when it has a byte bound. Publishing
//! never waits for, or is refused by, a subscriber: a subscriber that falls
//! behind what the window retains is told exactly how many items it missed
//! and resumes at the oldest item retained.

mod shared;
mod signal;
pub use shared::{DeliveryCursor, SharedWindow};
mod window;

pub use signal::{DirtySignal, Wakes};
pub use window::{Delivery, DeliveryWindow, SubscriberId};
