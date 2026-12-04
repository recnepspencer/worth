/// The one terminal effect owner refused a new physical attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryTerminalEffectRefusal {
    AlreadyCompleted,
    TerminalIndexUnavailable,
}
