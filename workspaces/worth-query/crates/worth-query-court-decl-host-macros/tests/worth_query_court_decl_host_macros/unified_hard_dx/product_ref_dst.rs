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

    fn branch_authorization(
    ) -> Option<worth_query_host::facade::branches::BranchAuthorization<DaymarkSchema>> {
        use super::authorization::governs;
        use worth_query_host::facade::branches::BranchAuthorization;
        Some(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .merging(governs())
                .deleting(governs())
                .administering(governs()),
        )
    }

    fn fork_authorization(
    ) -> Option<worth_query_host::facade::forks::ForkAuthorization<DaymarkSchema>> {
        Some(worth_query_host::facade::forks::ForkAuthorization::forking(
            super::authorization::governs(),
        ))
    }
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
            let mut witness = ProductWitness::new(runner.trace(), selected(&self.session(&home)));
            let acked = self.integrate(&home, edited, &mut witness, directory.is_some())?;
            if let Some(path) = directory {
                self.restart_without_preview(home, path, edited, acked.unwrap(), &mut witness)?;
            } else {
                retire_memory_home(home);
            }
            Ok::<_, std::io::Error>(())
        })
        .unwrap()
    }

    fn integrate(
        &self,
        home: &DaymarkHome,
        edited: &str,
        witness: &mut ProductWitness<'_>,
        directory: bool,
    ) -> std::io::Result<Option<ProductRef>> {
        let main = self.session(home);
        let (before, advanced) = Self::refuse_stale_preview(home, &main, witness)?;
        assert_eq!(before.is_some(), directory);

        let fresh = main.workspace().begin_gesture("Integrate").unwrap();
        let current = fresh.product_ref().unwrap();
        assert_eq!(fresh.source().selected_commit().ordinal(), advanced);
        if let Some((before, current)) = before.zip(current) {
            assert_eq!(current.incarnation(), before.incarnation());
            assert!(current.generation().get() > before.generation().get());
            assert_eq!(current.selected_commit().ordinal(), advanced);
        }
        witness.fork(selected(&main), fresh.source().selected_commit().ordinal())?;

        let preview = fresh.select_workspace_target();
        preview
            .run(SetTaskState {
                task: 3,
                state: edited.to_owned(),
            })
            .unwrap();
        let candidate = selected(&preview);
        assert!(candidate > advanced);
        assert_eq!(state(&main, 3), "OPEN");
        let previous = home.branches().adopt_preview(fresh.complete()).unwrap();
        let active = self.session(home);
        let adopted = selected(&active);
        assert_eq!(adopted, candidate);
        assert_eq!(state(&active, 3), edited);
        witness.publish("Integrate", adopted)?;

        let previous_head = selected(&self.session(home).on_branch(previous));
        assert_eq!(previous_head, advanced);
        let retired = home.branches().close_branch(previous).unwrap();
        assert_eq!(retired.product_branch(), previous);
        assert!(retired.is_complete());
        assert!(self
            .session(home)
            .on_branch(previous)
            .pin_snapshot()
            .is_err());
        witness.close_branch(selected(&active), previous_head, retired.is_complete())?;
        let repeated = home.branches().close_branch(previous);
        assert!(repeated.is_err());
        witness.close_branch(
            selected(&active),
            previous_head,
            repeated.is_ok_and(|receipt| receipt.is_complete()),
        )?;

        let observer = active.workspace().begin_gesture("Observe").unwrap();
        let acked = observer.product_ref().unwrap();
        observer.cancel().unwrap();
        assert_eq!(acked.is_some(), directory);
        Ok(acked)
    }

    fn refuse_stale_preview(
        home: &DaymarkHome,
        main: &DaymarkSession<'_>,
        witness: &mut ProductWitness<'_>,
    ) -> std::io::Result<(Option<ProductRef>, u64)> {
        let initial = selected(main);
        let stale = main.workspace().begin_gesture("Stale").unwrap();
        let before = stale.product_ref().unwrap();
        assert_eq!(stale.source().selected_commit().ordinal(), initial);
        witness.fork(selected(main), stale.source().selected_commit().ordinal())?;

        main.run(SetTaskState {
            task: 1,
            state: "DONE".to_owned(),
        })
        .unwrap();
        let advanced = selected(main);
        assert!(advanced > initial);
        assert_eq!(state(main, 1), "DONE");
        witness.publish("Advance", advanced)?;

        let (stale, denial) = home
            .branches()
            .adopt_preview(stale.complete())
            .unwrap_err()
            .into_parts();
        assert!(denial.is_stale_head());
        let after_refusal = selected(main);
        assert_eq!(after_refusal, advanced);
        witness.head("RefuseStale", after_refusal)?;
        home.branches().discard_preview(stale).unwrap();
        witness.head("Discard", selected(main))?;
        Ok((before, advanced))
    }

    fn restart_without_preview(
        &self,
        home: DaymarkHome,
        path: &Path,
        edited: &str,
        acked: ProductRef,
        witness: &mut ProductWitness<'_>,
    ) -> std::io::Result<()> {
        {
            let active = self.session(&home);
            let abandoned = active.workspace().begin_gesture("Unpublished").unwrap();
            let preview = abandoned.select_workspace_target();
            preview
                .run(SetTaskState {
                    task: 3,
                    state: "OPEN".to_owned(),
                })
                .unwrap();
            let source = abandoned.source().selected_commit().ordinal();
            assert!(selected(&preview) > source);
            assert_eq!(state(&active, 3), edited);
            witness.fork(selected(&active), source)?;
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
        witness.head("Restart", selected(&active))?;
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

fn selected(session: &DaymarkSession<'_>) -> u64 {
    session.pin_snapshot().unwrap().selected_commit().ordinal()
}

/// A memory-only close hands the adopted fork's published records back as
/// retirement work (#634), so the Home retires once the preview is adopted and
/// its previous branch closed. An unpublished sibling still refuses the close;
/// World's retirement courts own that refusal.
fn retire_memory_home(home: DaymarkHome) {
    home.retire(DEFAULT_HOST_EXECUTION_POLICY)
        .unwrap_or_else(|refused| panic!("Memory retirement: {:?}", refused.cause()));
}

// Normalize commit ordinals by the order of observed active publications.
// A nonpublishing operation must resolve to an already observed ordinal.
struct ProductWitness<'trace> {
    trace: &'trace mut Trace,
    publications: Vec<u64>,
}

impl<'trace> ProductWitness<'trace> {
    fn new(trace: &'trace mut Trace, initial: u64) -> Self {
        Self {
            trace,
            publications: vec![initial],
        }
    }

    fn revision(&self, ordinal: u64) -> usize {
        self.publications
            .binary_search(&ordinal)
            .expect("observed publication")
    }

    fn publish(&mut self, action: &str, ordinal: u64) -> std::io::Result<()> {
        assert!(ordinal > *self.publications.last().unwrap());
        self.publications.push(ordinal);
        self.head(action, ordinal)
    }

    fn head(&mut self, action: &str, selected: u64) -> std::io::Result<()> {
        let head = self.revision(selected);
        self.trace
            .push_json(&format!(r#"{{"action":"{action}","head":{head}}}"#))
    }

    fn fork(&mut self, selected: u64, source: u64) -> std::io::Result<()> {
        let head = self.revision(selected);
        let expected = self.revision(source);
        self.trace.push_json(&format!(
            r#"{{"action":"Fork","head":{head},"expected":{expected}}}"#
        ))
    }

    fn close_branch(&mut self, selected: u64, previous: u64, closed: bool) -> std::io::Result<()> {
        let action = if closed {
            "CloseBranch"
        } else {
            "RefuseCloseBranch"
        };
        let head = self.revision(selected);
        let branch = self.revision(previous);
        self.trace.push_json(&format!(
            r#"{{"action":"{action}","head":{head},"branch":{branch}}}"#
        ))
    }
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

#[test]
fn clean_directory_retirement_reopens_for_a_first_gesture_and_adoption() {
    let driver = DualMediumDriver {
        clock: WorthQueryAdmissionClock::system(),
        path: temp_home_path("clean-retire-first-gesture"),
    };
    let home = driver.open(Some(&driver.path));
    let main = driver.session(&home);
    main.run(SetTaskState {
        task: 1,
        state: "DONE".to_owned(),
    })
    .unwrap();
    let retired_head = selected(&main);
    drop(main);
    home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();

    let home = driver.open(Some(&driver.path));
    assert_eq!(
        home.open_disposition(),
        WorthQueryHomeOpenDisposition::Opened
    );
    let main = driver.session(&home);
    let gesture = main
        .workspace()
        .begin_gesture("After Retirement")
        .expect("the first Directory gesture after clean retirement should open");
    assert_eq!(gesture.source().selected_commit().ordinal(), retired_head);
    assert_eq!(state(&main, 1), "DONE");
    let preview = gesture.select_workspace_target();
    preview
        .run(SetTaskState {
            task: 3,
            state: "LATER".to_owned(),
        })
        .unwrap();
    let candidate = selected(&preview);
    assert!(candidate > retired_head);
    assert_eq!(state(&main, 3), "OPEN");
    home.branches().adopt_preview(gesture.complete()).unwrap();
    assert_eq!(selected(&driver.session(&home)), candidate);
    assert_eq!(state(&driver.session(&home), 3), "LATER");
    drop(main);
    home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
    std::fs::remove_dir_all(&driver.path).unwrap();
}
