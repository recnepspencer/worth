//! Holds a running recipe at a point of its own choosing while a test acts
//! beside it.
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(20);

struct Gate {
    left: usize,
    arrived: Sender<()>,
    arrived_rx: Option<Receiver<()>>,
    resume: Arc<Mutex<Receiver<()>>>,
    go: Option<Sender<()>>,
}

/// Shared by a test and the recipe or action it installed.
#[derive(Clone, Default)]
pub struct Interlude(Arc<Mutex<Option<Gate>>>);

impl Interlude {
    /// An interlude pre-armed for one `pause()` / `wait_entered()` / `release()` cycle.
    pub fn blocking() -> Self {
        let interlude = Self::default();
        interlude.arm();
        interlude
    }

    /// Arm a single pause gate so the next `pause()` blocks until `release()`.
    pub fn arm(&self) {
        let (arrived, arrived_rx) = channel();
        let (go, resume) = channel();
        *self.0.lock().unwrap() = Some(Gate {
            left: 1,
            arrived,
            arrived_rx: Some(arrived_rx),
            resume: Arc::new(Mutex::new(resume)),
            go: Some(go),
        });
    }

    /// Wait for the armed thread to enter `pause()`.
    pub fn wait_entered(&self) {
        let rx = self
            .0
            .lock()
            .unwrap()
            .as_mut()
            .and_then(|gate| gate.arrived_rx.take())
            .expect("interlude was armed before wait_entered");
        rx.recv_timeout(PATIENCE)
            .expect("the paused action reaches its pause");
    }

    /// Alias for [`wait_entered`](Self::wait_entered).
    pub fn wait_until_paused(&self) {
        self.wait_entered();
    }

    /// Release the paused thread and disarm the gate.
    pub fn release(&self) {
        let go = self
            .0
            .lock()
            .unwrap()
            .take()
            .and_then(|mut gate| gate.go.take());
        if let Some(go) = go {
            let _ = go.send(());
        }
    }

    /// Called by the recipe or action. Carries on at once unless armed.
    pub fn pause(&self) {
        let resume = {
            let mut gate = self.0.lock().unwrap();
            let Some(gate) = gate.as_mut().filter(|gate| gate.left > 0) else {
                return;
            };
            gate.left -= 1;
            let _ = gate.arrived.send(());
            gate.resume.clone()
        };
        // A test that failed meanwhile is gone.
        let _ = resume.lock().unwrap().recv();
    }

    /// `ask`'s answer, once `meanwhile` ran while its recipe was held.
    pub fn during<T: Send>(&self, ask: impl FnOnce() -> T + Send, meanwhile: impl FnOnce()) -> T {
        let mut meanwhile = Some(meanwhile);
        self.during_each(1, ask, |_| meanwhile.take().unwrap()())
    }

    /// The same for the recipe's first `pauses` pauses, one by one.
    pub fn during_each<T: Send>(
        &self,
        pauses: usize,
        ask: impl FnOnce() -> T + Send,
        mut meanwhile: impl FnMut(usize),
    ) -> T {
        let (arrived, arrivals) = channel();
        let (go, resume) = channel();
        *self.0.lock().unwrap() = Some(Gate {
            left: pauses,
            arrived,
            arrived_rx: None,
            resume: Arc::new(Mutex::new(resume)),
            go: None,
        });
        std::thread::scope(|scope| {
            let go = go;
            let asking = scope.spawn(ask);
            for at in 0..pauses {
                arrivals
                    .recv_timeout(PATIENCE)
                    .expect("the recipe reaches its pause");
                meanwhile(at);
                go.send(()).unwrap();
            }
            asking
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }
}
