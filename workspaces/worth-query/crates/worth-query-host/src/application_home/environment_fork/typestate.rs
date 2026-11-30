//! What a fork may reach, and what may become of it, as types.

use worth_foundational::facade::EnvironmentPosture;

/// No effect leaves the fork unless its outbound posture says otherwise.
pub struct Sandboxed(());
/// The fork's own effects reach their external owners.
pub struct Live(());

/// The fork's changes may be promoted into a Home of its program.
pub struct Promotable(());
/// The fork exists to try a migration. Nothing promotes it.
pub struct DryRunOnly(());

mod sealed {
    pub trait Posture {}
    impl Posture for super::Sandboxed {}
    impl Posture for super::Live {}
}

/// A fork's posture. The recorded posture must equal it when a fork is opened.
pub trait ForkPosture: sealed::Posture + 'static {
    #[doc(hidden)]
    const POSTURE: EnvironmentPosture;
}

impl ForkPosture for Sandboxed {
    const POSTURE: EnvironmentPosture = EnvironmentPosture::Sandboxed;
}

impl ForkPosture for Live {
    const POSTURE: EnvironmentPosture = EnvironmentPosture::Live;
}
