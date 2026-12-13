//! The six temporal combinators, each a pure decision over explicit ticks.
//!
//! A gated node is registered by its first decision: registration counts as
//! its first change, so every combinator but a leading-edge throttle waits
//! before the node's first publication. Evaluating a candidate while
//! waiting lets the graph observe changes before publication.

use crate::time::{Gate, MissedTicks, Tick, TickSpan};

/// When a node may evaluate, as a function of when its inputs changed and
/// when it last evaluated.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Temporal {
    /// Evaluate `delay` after the first change since the last evaluation.
    After(TickSpan),
    /// Evaluate only at or after `tick`; ungated from then on.
    AtOrAfter(Tick),
    /// Evaluate once inputs have been quiet for the span: every change
    /// restarts the wait.
    Debounce(TickSpan),
    /// Evaluate at most once per window. A leading-edge throttle evaluates
    /// the first change at once; a trailing one at the end of its window.
    Throttle { window: TickSpan, leading: bool },
    /// Evaluate again whenever the value is the span old, changed or not.
    StaleAfter(TickSpan),
    /// Evaluate every period from registration, changed or not.
    Interval {
        period: TickSpan,
        missed: MissedTicks,
    },
}

/// What a combinator remembers between decisions.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TemporalState {
    registered: Option<Tick>,
    pending_since: Option<Tick>,
    due: Option<Tick>,
    last_fired: Option<Tick>,
}

impl TemporalState {
    /// When the gate last let an evaluation through.
    pub fn last_fired(&self) -> Option<Tick> {
        self.last_fired
    }

    /// When the oldest change not yet evaluated arrived.
    pub fn pending_since(&self) -> Option<Tick> {
        self.pending_since
    }
}

/// A gate decision, the state to keep, and when to ask again even if
/// nothing changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Decision {
    gate: Gate,
    state: TemporalState,
    wake: Option<Tick>,
    skipped: u64,
    overflow: bool,
}

impl Decision {
    /// An unrepresentable successor refuses the transition, preserving the prior state.
    pub fn overflowed(&self) -> bool {
        self.overflow
    }

    pub fn gate(&self) -> Gate {
        self.gate
    }

    pub fn state(&self) -> TemporalState {
        self.state
    }

    /// The tick at which the gate wants to be asked again.
    pub fn wake(&self) -> Option<Tick> {
        self.wake
    }

    /// Interval periods this decision skipped under its missed-tick policy.
    pub fn skipped(&self) -> u64 {
        self.skipped
    }
}

impl Temporal {
    /// The gate at `now` for a node in `state`, whose inputs `changed`
    /// since the gate was last asked.
    pub fn decide(&self, state: TemporalState, changed: bool, now: Tick) -> Decision {
        let mut next = state;
        let registering = next.registered.is_none();
        let registered = *next.registered.get_or_insert(now);
        if changed || registering {
            next.pending_since.get_or_insert(now);
        }
        let decision = match *self {
            Self::After(delay) => wait_from_first_change(next, delay, now),
            Self::AtOrAfter(at) => Some(at_or_after(next, at, now)),
            Self::Debounce(quiet) => debounce(next, quiet, changed || registering, now),
            Self::Throttle {
                window,
                leading: false,
            } => wait_from_first_change(next, window, now),
            Self::Throttle {
                window,
                leading: true,
            } => leading_throttle(next, window, now),
            Self::StaleAfter(age) => stale_after(next, age, registered, now),
            Self::Interval { period, missed } => interval(next, period, missed, registered, now),
        };
        decision.unwrap_or_else(|| Decision {
            overflow: true,
            ..suppress(state)
        })
    }
}

fn fire(mut state: TemporalState, now: Tick, wake: Option<Tick>, skipped: u64) -> Decision {
    state.pending_since = None;
    state.last_fired = Some(now);
    Decision {
        overflow: false,
        gate: Gate::Eligible,
        state,
        wake,
        skipped,
    }
}

fn defer(state: TemporalState, until: Tick) -> Decision {
    Decision {
        overflow: false,
        gate: Gate::Deferred { until },
        state,
        wake: Some(until),
        skipped: 0,
    }
}

fn suppress(state: TemporalState) -> Decision {
    Decision {
        overflow: false,
        gate: Gate::Suppressed,
        state,
        wake: None,
        skipped: 0,
    }
}

/// `After` and the trailing throttle: due a fixed span after the first
/// pending change, which later changes do not move.
fn wait_from_first_change(state: TemporalState, span: TickSpan, now: Tick) -> Option<Decision> {
    let Some(since) = state.pending_since else {
        return Some(suppress(state));
    };
    let due = since.after(span)?;
    Some(if now >= due {
        fire(state, now, None, 0)
    } else {
        defer(state, due)
    })
}

fn at_or_after(state: TemporalState, at: Tick, now: Tick) -> Decision {
    if now < at {
        defer(state, at)
    } else if state.pending_since.is_some() {
        fire(state, now, None, 0)
    } else {
        suppress(state)
    }
}

fn debounce(
    mut state: TemporalState,
    quiet: TickSpan,
    changed: bool,
    now: Tick,
) -> Option<Decision> {
    if state.pending_since.is_none() {
        return Some(suppress(state));
    }
    if changed {
        state.due = Some(now.after(quiet)?);
    }
    let due = state.due.unwrap_or(now);
    Some(if now >= due {
        state.due = None;
        fire(state, now, None, 0)
    } else {
        defer(state, due)
    })
}

fn leading_throttle(state: TemporalState, window: TickSpan, now: Tick) -> Option<Decision> {
    if state.pending_since.is_none() {
        return Some(suppress(state));
    }
    Some(match state.last_fired {
        Some(fired) if now < fired.after(window)? => defer(state, fired.after(window)?),
        _ => fire(state, now, None, 0),
    })
}

fn stale_after(
    state: TemporalState,
    age: TickSpan,
    registered: Tick,
    now: Tick,
) -> Option<Decision> {
    let due = state.last_fired.unwrap_or(registered).after(age)?;
    Some(if now >= due {
        fire(state, now, Some(now.after(age)?), 0)
    } else {
        defer(state, due)
    })
}

fn interval(
    mut state: TemporalState,
    period: TickSpan,
    missed: MissedTicks,
    registered: Tick,
    now: Tick,
) -> Option<Decision> {
    let due = state.due.unwrap_or(registered.after(period)?);
    state.due = Some(due);
    if now < due {
        return Some(defer(state, due));
    }
    let (next, skipped) = missed.successor(period, due, now)?;
    state.due = Some(next);
    Some(fire(state, now, Some(next), skipped))
}
