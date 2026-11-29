use crate::domain_computation::WorthQueryGraphProviderStepRetainedEvidence;

pub(super) struct WorthQueryManagedYieldSafePoint {
    checkpoint_available: bool,
    retained: WorthQueryGraphProviderStepRetainedEvidence,
}

impl WorthQueryManagedYieldSafePoint {
    pub(super) const fn new(
        checkpoint_available: bool,
        retained: WorthQueryGraphProviderStepRetainedEvidence,
    ) -> Self {
        Self {
            checkpoint_available,
            retained,
        }
    }

    pub(super) const fn checkpoint_available(&self) -> bool {
        self.checkpoint_available
    }

    pub(super) const fn retained(&self) -> WorthQueryGraphProviderStepRetainedEvidence {
        self.retained
    }
}

pub(super) enum YieldPreflightDenial {
    InstallationGenerationStale,
    YieldNotInstalled,
    CheckpointUnavailable,
}

pub(super) fn preflight_yield(
    installation_current: bool,
    yield_installed: impl FnOnce() -> bool,
    safe_point: &WorthQueryManagedYieldSafePoint,
) -> Result<(), YieldPreflightDenial> {
    if !installation_current {
        return Err(YieldPreflightDenial::InstallationGenerationStale);
    }
    if !yield_installed() {
        return Err(YieldPreflightDenial::YieldNotInstalled);
    }
    if !safe_point.checkpoint_available() {
        return Err(YieldPreflightDenial::CheckpointUnavailable);
    }
    Ok(())
}

impl YieldPreflightDenial {
    pub(super) fn detail(&self, installation_stale_detail: &'static str) -> &'static str {
        match self {
            Self::InstallationGenerationStale => installation_stale_detail,
            Self::YieldNotInstalled => {
                "the admitted resource envelope does not install provider checkpoint yield"
            }
            Self::CheckpointUnavailable => {
                "the consumed provider safe point reported no checkpoint availability"
            }
        }
    }
}

macro_rules! yield_preflight_kind {
    ($kind:ident, $denial:expr) => {
        match $denial {
            YieldPreflightDenial::InstallationGenerationStale => $kind::InstallationGenerationStale,
            YieldPreflightDenial::YieldNotInstalled => $kind::YieldNotInstalled,
            YieldPreflightDenial::CheckpointUnavailable => $kind::CheckpointUnavailable,
        }
    };
}

pub(super) use yield_preflight_kind;
