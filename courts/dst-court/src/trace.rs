//! The operation log a simulator keeps while it runs. On failure the
//! runner prints it beside the seed and the failing step, so a reader sees
//! exactly which sequence of operations broke the invariant.

use std::fmt::{self, Display};

/// The ordered log of one seed's operations.
#[derive(Debug, Default)]
pub struct Trace {
    step: usize,
    lines: Vec<String>,
}

impl Trace {
    /// Starts step `step` and records what it does.
    pub fn op(&mut self, step: usize, what: impl Display) {
        self.step = step;
        self.lines.push(format!("#{step:>4} {what}"));
    }

    /// Records a detail of the current step without advancing it.
    pub fn note(&mut self, what: impl Display) {
        self.lines.push(format!("       . {what}"));
    }

    /// The step the simulator was executing.
    pub fn step(&self) -> usize {
        self.step
    }

    /// Number of logged operations and notes.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether nothing has been logged yet.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

impl Display for Trace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for line in &self.lines {
            writeln!(f, "{line}")?;
        }
        Ok(())
    }
}
