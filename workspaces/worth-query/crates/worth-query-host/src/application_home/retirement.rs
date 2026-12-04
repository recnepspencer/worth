//! Retire a Home, or a refused Directory opening, under an execution policy
//! while keeping the owner across every refusal, so an application retries
//! one retirement instead of matching each close refusal itself.
use worth_execution::{
    report::{Disposition, Reportable, RetryHint},
    LeaseDenial,
};
use worth_foundational::facade::ExecutionRequestPolicy;
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaComposition,
};

use super::{
    WorthQueryApplicationHome, WorthQueryApplicationHomeCloseRefused,
    WorthQueryApplicationHomeOpenRefused, WorthQueryApplicationHomeOpeningCloseRefused,
    WorthQueryDirectoryOpenDenial, WorthQueryHomeClosePolicyRefused,
};

/// A Home on its way to retirement: still open, or a close Native must
/// continue. [`Self::try_retire`] returns the same retirement on refusal.
///
#[must_use = "a retirement retains the Home until it closes"]
pub enum WorthQueryHomeRetirement<Schema: ApplicationSchema, Program> {
    Open(Box<WorthQueryApplicationHome<Schema, Program>>),
    Closing(Box<WorthQueryApplicationHomeCloseRefused<Schema, Program>>),
}

/// Why one retirement attempt stopped; the retirement itself is returned.
#[derive(Debug)]
pub enum WorthQueryHomeRetirementStop {
    /// The policy's execution lease was refused before closing began.
    Admission(LeaseDenial),
    Interrupted(
        worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption,
    ),
    Close {
        phase: super::WorthQueryApplicationHomeClosePhase,
        cause: WorthQueryHomeRetirementDenialCause,
    },
}

/// The typed denial emitted by the owner of the stopped close phase.
#[derive(Debug)]
pub enum WorthQueryHomeRetirementDenialCause {
    World(std::sync::Arc<worth_store_application::ApplicationHomeCloseDenial>),
    Query(
        std::sync::Arc<
            worth_query_execution::facade::primary_graph::WorthQueryHomeRetirementDenial,
        >,
    ),
}

impl<Schema: ApplicationSchema, Program: 'static> WorthQueryHomeRetirement<Schema, Program> {
    /// Takes ownership of a Home for retirement and reclamation.
    pub fn new(home: WorthQueryApplicationHome<Schema, Program>) -> Self {
        Self::Open(Box::new(home))
    }

    /// Closes (or continues closing) the Home under `policy` and reclaims its
    /// retired Query resources. On refusal the retirement keeps the Home.
    pub fn try_retire(
        self,
        policy: ExecutionRequestPolicy,
    ) -> Result<(), (Self, WorthQueryHomeRetirementStop)> {
        use WorthQueryHomeClosePolicyRefused as Refused;
        let refused = match self {
            Self::Open(home) => match home.close_with(policy) {
                Ok(closed) => {
                    closed.reclaim();
                    return Ok(());
                }
                Err(Refused::Admission { owner, cause }) => (Self::Open(owner), cause),
                Err(Refused::Interrupted { owner, cause }) => {
                    return Err((
                        Self::Open(owner),
                        WorthQueryHomeRetirementStop::Interrupted(cause),
                    ))
                }
                Err(Refused::Close(closing)) => return Err(Self::continuing(closing)),
            },
            Self::Closing(closing) => match closing.try_close_with_policy(policy) {
                Ok(closed) => {
                    closed.reclaim();
                    return Ok(());
                }
                Err(Refused::Admission { owner, cause }) => (Self::Closing(owner), cause),
                Err(Refused::Interrupted { owner, cause }) => {
                    return Err((
                        Self::Closing(owner),
                        WorthQueryHomeRetirementStop::Interrupted(cause),
                    ))
                }
                Err(Refused::Close(closing)) => return Err(Self::continuing(closing)),
            },
        };
        Err((
            refused.0,
            WorthQueryHomeRetirementStop::Admission(refused.1),
        ))
    }

    /// Retries [`Self::try_retire`] with bounded exponential backoff until the
    /// Home retires, the owner reports a stop that waiting cannot resolve,
    /// or `timeout` elapses. A transient holder, such as a session or background call
    /// still releasing its runtime alias, is waited out here instead of in an
    /// application sleep loop. The last stop and the retained owner return
    /// on timeout or interruption; the sleep never exceeds what remains.
    pub fn retire_with_backoff(
        self,
        policy: ExecutionRequestPolicy,
        timeout: std::time::Duration,
    ) -> Result<(), (Self, WorthQueryHomeRetirementStop)> {
        let clock = worth_execution::MonotonicClock::system();
        let start = clock.now();
        let mut pause = RETIREMENT_FIRST_PAUSE;
        let mut retirement = self;
        loop {
            let (owner, stop) = match retirement.try_retire(policy) {
                Ok(()) => return Ok(()),
                Err(refused) if !refused.1.can_retry_after_backoff() => return Err(refused),
                Err(refused) => refused,
            };
            let remaining = timeout.saturating_sub(clock.now().saturating_duration_since(start));
            if remaining.is_zero() {
                return Err((owner, stop));
            }
            std::thread::sleep(pause.min(remaining));
            pause = pause.saturating_mul(2).min(RETIREMENT_PAUSE_CEILING);
            retirement = owner;
        }
    }

    fn continuing(
        closing: WorthQueryApplicationHomeCloseRefused<Schema, Program>,
    ) -> (Self, WorthQueryHomeRetirementStop) {
        let stop = closing.retirement_stop();
        (Self::Closing(Box::new(closing)), stop)
    }
}

impl WorthQueryHomeRetirementStop {
    fn can_retry_after_backoff(&self) -> bool {
        self.disposition() == Disposition::Retry(RetryHint::AfterBackoff)
    }
}

const RETIREMENT_FIRST_PAUSE: std::time::Duration = std::time::Duration::from_millis(1);
const RETIREMENT_PAUSE_CEILING: std::time::Duration = std::time::Duration::from_millis(50);

/// Outcome of [`WorthQueryDirectoryOpenDenial::retire_opening`].
#[must_use = "a refused retirement retains the opening owner"]
pub enum WorthQueryDirectoryOpenRetired<Schema: ApplicationSchemaComposition, Program> {
    /// Opening refused before any Home existed; the denial is unchanged.
    Unretained(WorthQueryDirectoryOpenDenial<Schema, Program>),
    /// The refused opening's Home closed and was reclaimed; `refusal`
    /// describes why opening failed.
    Retired { refusal: String },
    /// Closing the refused opening refused; its owner or continuation is kept.
    RetirementRefused {
        refusal: String,
        close: WorthQueryHomeClosePolicyRefused<
            WorthQueryApplicationHomeOpenRefused<Schema, Program>,
            WorthQueryApplicationHomeOpeningCloseRefused<Schema, Program>,
        >,
    },
}

impl<Schema: ApplicationSchemaComposition, Program: 'static>
    WorthQueryDirectoryOpenDenial<Schema, Program>
{
    /// Releases the Directory a refused opening still holds: closes its Home
    /// under `policy` and reclaims it, keeping why opening failed.
    pub fn retire_opening(
        self,
        policy: ExecutionRequestPolicy,
    ) -> WorthQueryDirectoryOpenRetired<Schema, Program> {
        let refused = match self.into_home_refusal() {
            Ok(refused) => refused,
            Err(unretained) => return WorthQueryDirectoryOpenRetired::Unretained(unretained),
        };
        let refusal = refused.detail();
        match refused.close(policy) {
            Ok(closed) => {
                closed.reclaim();
                WorthQueryDirectoryOpenRetired::Retired { refusal }
            }
            Err(close) => WorthQueryDirectoryOpenRetired::RetirementRefused { refusal, close },
        }
    }
}

impl<Schema: ApplicationSchemaComposition, Program> std::fmt::Display
    for WorthQueryDirectoryOpenRetired<Schema, Program>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unretained(_) => formatter.write_str("The Home did not open."),
            Self::Retired { refusal } => {
                write!(
                    formatter,
                    "the Home did not open and was released: {refusal}"
                )
            }
            Self::RetirementRefused { refusal, .. } => write!(
                formatter,
                "the Home did not open ({refusal}) and releasing it was refused"
            ),
        }
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryHomeRetirementDenialCause, "query.host.retirement.close", "The Home close owner refused retirement.",
    match {
        Self::World(cause) => (from cause.as_ref()),
        Self::Query(cause) => (from cause.as_ref()),
    }
);

worth_query_admission::query_denial_report!(
    WorthQueryHomeRetirementStop, "query.host.retirement", "The Home could not retire.",
    match {
        Self::Admission(cause) => (from cause),
        Self::Interrupted(cause) => (from cause),
        Self::Close { cause, .. } => (from cause),
    }
);
