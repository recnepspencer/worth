//! Drives futures from synchronous courts without busy polling.
use std::{
    future::Future,
    pin::{pin, Pin},
    sync::{
        mpsc::{self, Receiver, SyncSender},
        Arc,
    },
    task::{Context, Poll, Wake, Waker},
};

struct PollWake(SyncSender<()>);

impl Wake for PollWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        // A queued wake already promises another poll.
        let _ = self.0.try_send(());
    }
}

fn wake_channel() -> (Waker, Receiver<()>) {
    let (wake, waiting) = mpsc::sync_channel(1);
    (Waker::from(Arc::new(PollWake(wake))), waiting)
}

/// Poll a pinned future once where the court explicitly controls progression.
pub fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    let (waker, _waiting) = wake_channel();
    future.poll(&mut Context::from_waker(&waker))
}

/// Run a future to completion, waiting for its wake before polling again.
pub fn block_on<F: Future>(future: F) -> F::Output {
    let (waker, waiting) = wake_channel();
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(result) => return result,
            Poll::Pending => waiting.recv().expect("the driver still owns the waker"),
        }
    }
}
