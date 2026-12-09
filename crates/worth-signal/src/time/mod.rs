//! Time as an input: readings of an explicit clock, and the six temporal
//! combinators that gate a node on them. Nothing here reads an OS clock;
//! every decision is a pure function of the ticks it is handed.

mod gate;
mod interval;
mod temporal;
mod tick;

pub use gate::Gate;
pub use interval::MissedTicks;
pub use temporal::{Decision, Temporal, TemporalState};
pub use tick::{Tick, TickSpan};
