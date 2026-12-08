use std::{io, sync::mpsc};

use tokio::{runtime::Handle, sync::oneshot};

type Call = Box<dyn FnOnce() + Send>;

/// Keep Query's thread-affine execution basis on its opening thread through finalization.
#[derive(Clone)]
pub(crate) struct LiveWorker(mpsc::Sender<Call>);

impl LiveWorker {
    #[expect(
        clippy::disallowed_methods,
        reason = "Own the thread-affine Query live execution basis"
    )]
    pub(crate) fn start() -> io::Result<Self> {
        let (sender, receiver) = mpsc::channel::<Call>();
        std::thread::Builder::new()
            .name("worth-http-live".into())
            .spawn(move || {
                while let Ok(call) = receiver.recv() {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(call));
                }
            })?;
        Ok(Self(sender))
    }

    pub(crate) async fn run<T: Send + 'static>(
        &self,
        call: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, oneshot::error::RecvError> {
        let runtime = Handle::current();
        let (reply, result) = oneshot::channel();
        self.submit(move || {
            let _runtime = runtime.enter();
            if !reply.is_closed() {
                let _ = reply.send(call());
            }
        });
        result.await
    }

    // Each admitted source has one awaited call and one final release at most.
    // Both carry that connection's request lease until their work settles.
    pub(super) fn submit(&self, call: impl FnOnce() + Send + 'static) {
        let _ = self.0.send(Box::new(call));
    }
}
