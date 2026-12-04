//! Bound a restart writer's time without progress, including before its first stage.
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::ExitStatus;
use std::time::{Duration, Instant};
use worth_query_testkit_host::facade::host::process_deadline::RunningChild;

pub(super) const STAGE_PREFIX: &str = "restart stage: ";
const STALL_BUDGET: Duration = Duration::from_secs(120);

pub(super) fn wait_for_ready(running: &mut RunningChild, ready: &Path, output: &Path) {
    let mut transcript = BufReader::new(File::open(output).unwrap());
    let mut progress = WriterProgress::new(Instant::now(), STALL_BUDGET);
    loop {
        let status = running.child.as_mut().unwrap().try_wait().unwrap();
        if status.is_some() {
            running.child.take(); // try_wait has already reaped the writer.
        }
        let ready = ready.is_file();
        progress.observe(&mut transcript, Instant::now());
        match progress.check(status, ready, Instant::now()) {
            Ok(true) => return,
            Ok(false) => std::thread::sleep(Duration::from_millis(10)),
            Err(reason) => {
                let transcript = fs::read(output).unwrap();
                panic!("{reason}\n{}", String::from_utf8_lossy(&transcript));
            }
        }
    }
}

struct WriterProgress {
    last_stage: String,
    partial_line: Vec<u8>,
    stall_budget: Duration,
    stall_at: Instant,
}

impl WriterProgress {
    fn new(started: Instant, stall_budget: Duration) -> Self {
        Self {
            last_stage: "<no stage reported>".into(),
            partial_line: Vec::new(),
            stall_budget,
            stall_at: started + stall_budget,
        }
    }

    fn observe(&mut self, transcript: &mut impl BufRead, now: Instant) {
        // A live file can hit EOF halfway through a line. Keep those bytes
        // for the next poll and renew the budget only on a complete new stage.
        while transcript
            .read_until(b'\n', &mut self.partial_line)
            .unwrap()
            != 0
            && self.partial_line.ends_with(b"\n")
        {
            if let Some(stage) = self.partial_line.strip_prefix(STAGE_PREFIX.as_bytes()) {
                let stage = std::str::from_utf8(stage).unwrap().trim_end();
                if stage != self.last_stage {
                    stage.clone_into(&mut self.last_stage);
                    self.stall_at = now + self.stall_budget;
                }
            }
            self.partial_line.clear();
        }
    }

    fn check(&self, status: Option<ExitStatus>, ready: bool, now: Instant) -> Result<bool, String> {
        if let Some(status) = status {
            return Err(format!(
                "writer exited ({status}) before OS termination at its durable observation; last stage: {}",
                self.last_stage
            ));
        }
        if !ready && now >= self.stall_at {
            return Err(format!(
                "writer stalled for {:?} before its durable observation; last stage: {}",
                self.stall_budget, self.last_stage
            ));
        }
        Ok(ready)
    }
}

#[test]
fn only_complete_new_writer_stages_renew_the_stall_budget() {
    let started = Instant::now();
    let budget = Duration::from_secs(5);
    let mut progress = WriterProgress::new(started, budget);
    let first = started + Duration::from_secs(4);
    progress.observe(&mut &b"restart stage: opened\n"[..], first);
    let second = started + Duration::from_secs(8);
    progress.observe(&mut &b"restart stage: mutation 3"[..], second);
    assert_eq!(progress.check(None, false, second), Ok(false));
    progress.observe(&mut &b"/37 starting\n"[..], second);
    progress.observe(
        &mut &b"unrelated diagnostic\nrestart stage: mutation 3/37 starting\nrestart stage: unfinished"[..],
        second + Duration::from_secs(4),
    );
    assert_eq!(
        progress.check(None, false, second + budget).unwrap_err(),
        "writer stalled for 5s before its durable observation; last stage: mutation 3/37 starting"
    );
}

#[test]
fn writer_exit_is_reported_with_the_last_stage_before_the_stall_deadline() {
    let started = Instant::now();
    let mut progress = WriterProgress::new(started, STALL_BUDGET);
    progress.observe(&mut &b"restart stage: opening\n"[..], started);
    let status = ExitStatus::default();
    assert_eq!(
        progress.check(Some(status), true, started).unwrap_err(),
        format!(
            "writer exited ({status}) before OS termination at its durable observation; last stage: opening"
        )
    );
}
