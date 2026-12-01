//! One Home per storage medium, and what fork courts ask of it.
use std::path::PathBuf;
use std::sync::Arc;

use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_host::facade::forks::{AuthContext, Fork, ForkDenial, ForkSpec, Sandboxed};
use worth_query_host::facade::runtime::time::ControlledTime;
use worth_query_host::facade::WorthQueryHomeCloseOptions;

use super::program::{self, open_at, Principal, QmsHome, QmsProgram};
use super::*;

pub type SandboxFork = Fork<QmsProgram, Sandboxed>;

/// A Home on one medium, whose trusted clock the court moves.
pub struct ForkedHome {
    pub home: QmsHome,
    pub clock: WorthQueryAdmissionClock,
    pub time: Arc<ControlledTime>,
    path: Option<PathBuf>,
}

/// Run `court` once on a Memory Home and once on a Directory Home.
pub fn on_each_medium(label: &str, court: impl Fn(ForkedHome)) {
    for path in [None, Some(temp_home_path(label))] {
        let clock = WorthQueryAdmissionClock::system();
        let time = Arc::new(ControlledTime::at_unix_secs(1_800_000_000));
        court(ForkedHome {
            home: open_at(path.as_deref(), &clock, &time),
            clock,
            time,
            path,
        });
    }
}

/// Run `court` on two Homes of one medium, once in Memory and once on Directory:
/// paired worlds the court makes differ.
pub fn pair_on_each_medium(label: &str, court: impl Fn([ForkedHome; 2])) {
    for directory in [false, true] {
        let clock = WorthQueryAdmissionClock::system();
        let time = Arc::new(ControlledTime::at_unix_secs(1_800_000_000));
        court(["alike", "other"].map(|world| {
            let path = directory.then(|| temp_home_path(&format!("{label}-{world}")));
            ForkedHome {
                home: open_at(path.as_deref(), &clock, &time),
                clock: clock.clone(),
                time: Arc::clone(&time),
                path,
            }
        }));
    }
}

impl ForkedHome {
    pub fn principal(&self, subject: &str) -> Principal {
        program::principal(&self.home, &self.clock, subject)
    }

    pub fn session(&self, subject: &str) -> Session<'_> {
        self.home.session(self.principal(subject))
    }

    pub fn scope(&self) -> WorthQueryRequestScope {
        WorthQueryRequestScope::new(
            None,
            WorthQueryCancellationSource::new().token(),
            self.clock.clone(),
        )
    }

    pub fn auth(&self, subject: &str) -> AuthContext<QmsSchema> {
        AuthContext::new(self.principal(subject), &self.scope())
    }

    pub fn fork(
        &self,
        subject: &str,
        spec: ForkSpec<Sandboxed>,
    ) -> Result<SandboxFork, ForkDenial> {
        self.session(subject).branches().fork_environment(spec)
    }

    /// Close a Directory Home and open what it recorded. A Memory Home has
    /// nothing to open again and is returned as it is.
    pub fn reopened(self) -> Self {
        let Some(path) = self.path else {
            return Self { path: None, ..self };
        };
        self.home
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .expect("the Home closes");
        Self {
            home: open_at(Some(&path), &self.clock, &self.time),
            path: Some(path),
            clock: self.clock,
            time: self.time,
        }
    }
}
