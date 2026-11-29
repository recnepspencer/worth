//! Seeded parity of live preview custody and Directory product reference recovery.

use std::path::{Path, PathBuf};
use std::time::Duration;

use worth_dst::{DstRunner, Seed, Spec, Trace};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::{
            WorthQueryAdmissionClock, WorthQueryLocalProcessPrincipal,
        },
        workspace::ProductRef,
        WorthQueryHomeOpenDisposition, DEFAULT_HOST_EXECUTION_POLICY,
    },
    Home, HomeConfig, InstallableProgram, Session,
};

use super::actions::SetTaskState;
use super::courts::{build_id, temp_home_path};
use super::program::{
    owner_identity, seed, DaymarkProgram, DaymarkRuntime, HostAudience, LocalProcessMethod,
};
use super::queries::ReadTaskDetails;
use super::schema::DaymarkSchema;

impl InstallableProgram for DaymarkProgram {
    type Schema = DaymarkSchema;
}

type DaymarkHome = Home<DaymarkProgram>;
type DaymarkSession<'home> = Session<'home, DaymarkProgram>;

struct DualMediumDriver {
    clock: WorthQueryAdmissionClock,
    path: PathBuf,
}

impl DualMediumDriver {
    fn open(&self, directory: Option<&Path>) -> DaymarkHome {
        let config = HomeConfig::new(build_id(), (DaymarkRuntime::new(),))
            .with_clock(self.clock.clone())
            .with_initial_state(|_, graph, installed| seed(graph, installed));
        match directory {
            Some(path) => Home::open_directory(path, config),
            None => Home::open_memory(config),
        }
        .unwrap()
    }

    fn session<'home>(&self, home: &'home DaymarkHome) -> DaymarkSession<'home> {
        let principal = WorthQueryLocalProcessPrincipal::new(
            owner_identity(),
            HostAudience,
            LocalProcessMethod,
            Duration::from_secs(600),
        )
        .unwrap();
        home.local_session(principal, &self.clock).unwrap()
    }

    fn run(&self, spec: &Spec, directory: Option<&Path>) -> Trace {
        DstRunner::run(spec, |_, runner| {
            let home = self.open(directory);
            let edited = runner.rng().pick(&["DONE", "LATER"]);
            let trace = runner.trace();
            let acked = self.integrate(&home, edited, trace, directory.is_some())?;
            if let Some(path) = directory {
                self.restart_without_preview(home, path, edited, acked.unwrap(), trace)?;
            }
            // The Memory Home leaves scope with the adopted branch still active.
            // Its World cannot close while it owns that fork's live custody.
            Ok::<_, std::io::Error>(())
        })
        .unwrap()
    }

    fn integrate(
        &self,
        home: &DaymarkHome,
        edited: &str,
        trace: &mut Trace,
        directory: bool,
    ) -> std::io::Result<Option<ProductRef>> {
        let main = self.session(home);
        let (before, advanced) = Self::refuse_stale_preview(home, &main, trace)?;
        assert_eq!(before.is_some(), directory);

        let fresh = main.workspace().begin_gesture("Integrate").unwrap();
        let current = fresh.product_ref().unwrap();
        assert_eq!(fresh.source().selected_commit().ordinal(), advanced);
        if let Some((before, current)) = before.zip(current) {
            assert_eq!(current.incarnation(), before.incarnation());
            assert!(current.generation().get() > before.generation().get());
            assert_eq!(current.selected_commit().ordinal(), advanced);
        }
        row(trace, "Fork", 1, 0)?;

        let preview = fresh.select_workspace_target();
        preview
            .run(SetTaskState {
                task: 3,
                state: edited.to_owned(),
            })
            .unwrap();
        let candidate = preview.snapshot().unwrap().selected_commit().ordinal();
        assert!(candidate > advanced);
        assert_eq!(state(&main, 3), "OPEN");
        let previous = home.branches().adopt_preview(fresh.complete()).unwrap();
        let active = self.session(home);
        assert_eq!(
            active.snapshot().unwrap().selected_commit().ordinal(),
            candidate
        );
        assert_eq!(state(&active, 3), edited);
        row(trace, "Integrate", 2, 0)?;

        let retired = home.branches().close_branch(previous).unwrap();
        assert_eq!(retired.product_branch(), previous);
        assert!(retired.is_complete());
        assert!(self.session(home).on_branch(previous).snapshot().is_err());
        trace.push_json(r#"{"action":"Reclaim","head":2,"reclaims":1,"branch":1}"#)?;
        assert!(home.branches().close_branch(previous).is_err());
        trace.push_json(r#"{"action":"RefuseReclaim","head":2,"reclaims":1,"branch":1}"#)?;

        let observer = active.workspace().begin_gesture("Observe").unwrap();
        let acked = observer.product_ref().unwrap();
        observer.cancel().unwrap();
        assert_eq!(acked.is_some(), directory);
        Ok(acked)
    }

    fn refuse_stale_preview(
        home: &DaymarkHome,
        main: &DaymarkSession<'_>,
        trace: &mut Trace,
    ) -> std::io::Result<(Option<ProductRef>, u64)> {
        let initial = main.snapshot().unwrap().selected_commit().ordinal();
        let stale = main.workspace().begin_gesture("Stale").unwrap();
        let before = stale.product_ref().unwrap();
        assert_eq!(stale.source().selected_commit().ordinal(), initial);
        row(trace, "Fork", 0, 0)?;

        main.run(SetTaskState {
            task: 1,
            state: "DONE".to_owned(),
        })
        .unwrap();
        let advanced = main.snapshot().unwrap().selected_commit().ordinal();
        assert!(advanced > initial);
        assert_eq!(state(main, 1), "DONE");
        row(trace, "Advance", 1, 0)?;

        let (stale, denial) = home
            .branches()
            .adopt_preview(stale.complete())
            .unwrap_err()
            .into_parts();
        assert!(denial.is_stale_head());
        assert_eq!(
            main.snapshot().unwrap().selected_commit().ordinal(),
            advanced
        );
        row(trace, "RefuseStale", 1, 0)?;
        home.branches().discard_preview(stale).unwrap();
        row(trace, "Discard", 1, 0)?;
        Ok((before, advanced))
    }

    fn restart_without_preview(
        &self,
        home: DaymarkHome,
        path: &Path,
        edited: &str,
        acked: ProductRef,
        trace: &mut Trace,
    ) -> std::io::Result<()> {
        {
            let active = self.session(&home);
            let abandoned = active.workspace().begin_gesture("Unpublished").unwrap();
            abandoned
                .select_workspace_target()
                .run(SetTaskState {
                    task: 3,
                    state: "OPEN".to_owned(),
                })
                .unwrap();
            row(trace, "Fork", 2, 1)?;
            assert_eq!(state(&active, 3), edited);
            drop(abandoned);
        }
        // Lose all live owners without acknowledging Home close.
        drop(home);
        let home = self.open(Some(path));
        assert_eq!(
            home.open_disposition(),
            WorthQueryHomeOpenDisposition::Opened
        );
        let active = self.session(&home);
        assert_eq!(state(&active, 1), "DONE");
        assert_eq!(state(&active, 3), edited);
        let observer = active.workspace().begin_gesture("Recovered").unwrap();
        assert_eq!(observer.product_ref().unwrap().unwrap(), acked);
        observer.cancel().unwrap();
        row(trace, "Restart", 2, 1)?;
        drop(active);
        home.retire(DEFAULT_HOST_EXECUTION_POLICY)
            .unwrap_or_else(|refused| {
                panic!("reopened Directory retirement: {:?}", refused.cause())
            });
        Ok(())
    }
}

fn state(session: &DaymarkSession<'_>, task: u64) -> String {
    session.query(ReadTaskDetails { task }).unwrap()[0]
        .state
        .clone()
}

fn row(trace: &mut Trace, action: &str, head: u32, reclaims: u32) -> std::io::Result<()> {
    trace.push_json(&format!(
        r#"{{"action":"{action}","head":{head},"reclaims":{reclaims}}}"#
    ))
}

#[test]
fn product_ref_dst_preserves_preview_custody_in_both_media() {
    let driver = DualMediumDriver {
        clock: WorthQueryAdmissionClock::system(),
        path: temp_home_path("product-ref-dst"),
    };
    let spec = Spec::new(Seed::new(112), 0, 1);
    let memory = driver.run(&spec, None);
    let directory = driver.run(&spec, Some(&driver.path));
    assert!(directory.as_bytes().starts_with(memory.as_bytes()));
    std::fs::remove_dir_all(&driver.path).unwrap();
    if let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") {
        let path = PathBuf::from(dir);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(
            path.join("product-ref-directory.ndjson"),
            directory.as_bytes(),
        )
        .unwrap();
        std::fs::write(path.join("product-ref-memory.ndjson"), memory.as_bytes()).unwrap();
    }
}
