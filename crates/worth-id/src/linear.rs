//! Resources that reach exactly one terminal state.
//!
//! [`LinearResource::terminate`] takes `self`, so a second termination is a
//! program that does not compile rather than a runtime check. Rust has no
//! linear types: nothing forces a caller to terminate instead of dropping, so
//! the type is `#[must_use]` and an owner that must detect silent drops does
//! so in its own `Drop`. Owners mint resources inside their private
//! constructors; there is no registry here.

use std::fmt;

/// The closed set of ways one kind of resource can end.
// v2-guard: law-trait
pub trait TerminalState: 'static {
    fn label(&self) -> &'static str;
}

/// A resource value that exists once, ends once and is unusable afterwards.
#[must_use = "a LinearResource must reach a terminal state; dropping it is the leak this type makes visible"]
pub struct LinearResource<Id, Terminal: TerminalState> {
    id: Id,
    terminal: std::marker::PhantomData<fn() -> Terminal>,
}

impl<Id, Terminal: TerminalState> LinearResource<Id, Terminal> {
    pub fn new(id: Id) -> Self {
        Self {
            id,
            terminal: std::marker::PhantomData,
        }
    }

    pub fn id(&self) -> &Id {
        &self.id
    }

    /// Ends the resource at `terminal`.
    pub fn terminate(self, terminal: Terminal) -> TerminalReceipt<Id, Terminal> {
        TerminalReceipt {
            id: self.id,
            terminal,
        }
    }

    /// Ends the resource if `decide` names a terminal; otherwise hands the
    /// still-live resource back with the refusal, so exactly one live copy
    /// exists on every path.
    pub fn try_terminate<E>(
        self,
        decide: impl FnOnce(&Id) -> Result<Terminal, E>,
    ) -> Result<TerminalReceipt<Id, Terminal>, (Self, E)> {
        match decide(&self.id) {
            Ok(terminal) => Ok(self.terminate(terminal)),
            Err(error) => Err((self, error)),
        }
    }
}

impl<Id: fmt::Debug, Terminal: TerminalState> fmt::Debug for LinearResource<Id, Terminal> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("LinearResource").field(&self.id).finish()
    }
}

/// Evidence that one resource reached one terminal state.
#[must_use]
pub struct TerminalReceipt<Id, Terminal: TerminalState> {
    id: Id,
    terminal: Terminal,
}

impl<Id, Terminal: TerminalState> TerminalReceipt<Id, Terminal> {
    pub fn id(&self) -> &Id {
        &self.id
    }

    pub fn terminal(&self) -> &Terminal {
        &self.terminal
    }

    pub fn label(&self) -> &'static str {
        self.terminal.label()
    }

    pub fn into_parts(self) -> (Id, Terminal) {
        (self.id, self.terminal)
    }
}

impl<Id: fmt::Debug, Terminal: TerminalState> fmt::Debug for TerminalReceipt<Id, Terminal> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TerminalReceipt")
            .field("id", &self.id)
            .field("terminal", &self.terminal.label())
            .finish()
    }
}
