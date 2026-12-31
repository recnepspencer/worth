//! Holds a running recipe at a point of its own choosing while a test acts
//! beside it.
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(20);

struct Gate {
    left: usize,
    arrived: Sender<()>,
    resume: Arc<Mutex<Receiver<()>>>,
}

/// Shared by a test and the recipe it installed.
#[derive(Clone, Default)]
pub struct Interlude(Arc<Mutex<Option<Gate>>>);

impl Interlude {
    /// Called by the recipe. It carries on at once unless a test waits.
    pub fn pause(&self) {
        let resume = {
            let mut gate = self.0.lock().unwrap();
            let Some(gate) = gate.as_mut().filter(|gate| gate.left > 0) else {
                return;
            };
            gate.left -= 1;
            gate.arrived.send(()).unwrap();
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
            resume: Arc::new(Mutex::new(resume)),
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
