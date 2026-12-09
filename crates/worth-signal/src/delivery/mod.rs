//! Bounded delivery of published items to subscribers that read at their
//! own pace.
//!
//! A [`DeliveryWindow`] retains the newest `capacity` items. Publishing is
//! constant work and never waits for, or is refused by, a subscriber: a
//! subscriber that falls more than `capacity` items behind is told exactly
//! how many it missed and resumes at the oldest item retained.

mod signal;
mod window;

pub use signal::Wakes;
pub use window::{Delivery, DeliveryWindow, SubscriberId};
