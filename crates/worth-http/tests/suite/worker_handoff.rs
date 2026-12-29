//! The bounded executor that the HTTP reactor and the network daemon share.
use super::bank::Test;
use std::{num::NonZeroUsize, sync::mpsc, sync::Arc, time::Duration};
use worth_http::{Error, Worker};

const PATIENCE: Duration = Duration::from_secs(5);
const ONE: NonZeroUsize = NonZeroUsize::MIN;

fn waker() -> Test<(mio::Poll, Arc<mio::Waker>)> {
    let poll = mio::Poll::new()?;
    let waker = mio::Waker::new(poll.registry(), mio::Token(0))?;
    Ok((poll, Arc::new(waker)))
}

#[test]
fn every_ticket_returns_with_its_own_result_within_the_bound() -> Test {
    let (mut poll, waker) = waker()?;
    let capacity = ONE.saturating_add(1);
    let mut worker = Worker::new("handoff", ONE, capacity, &waker, |_| false)?;
    let (release, released) = mpsc::channel::<()>();
    worker.submit('a', move || released.recv_timeout(PATIENCE).is_ok())?;
    worker.submit('b', || -> bool {
        std::panic::resume_unwind(Box::new("contained"))
    })?;
    assert!(matches!(worker.submit('c', || true), Err(Error::Busy)));
    assert_eq!(worker.completed()?, None);
    assert!(matches!(worker.drain(Duration::ZERO), Err(Error::Busy)));
    release.send(())?;
    let mut events = mio::Events::with_capacity(1);
    poll.poll(&mut events, Some(PATIENCE))?;
    assert!(!events.is_empty());
    assert_eq!(worker.drain(PATIENCE)?, Some(('a', Some(true))));
    assert_eq!(worker.drain(PATIENCE)?, Some(('b', None)));
    assert_eq!(worker.drain(Duration::ZERO)?, None);
    // Every slot is free again and the thread outlived the panic.
    worker.submit('c', || true)?;
    assert_eq!(worker.drain(PATIENCE)?, Some(('c', Some(true))));
    Ok(())
}

#[test]
fn nothing_queued_behind_a_last_result_runs() -> Test {
    let (_poll, waker) = waker()?;
    let mut worker = Worker::new("handoff", ONE, ONE.saturating_add(1), &waker, |result| {
        *result == Some(1)
    })?;
    let (ran, seen) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    worker.submit((), move || {
        u8::from(released.recv_timeout(PATIENCE).is_ok())
    })?;
    worker.submit((), move || u8::from(ran.send(()).is_ok()))?;
    release.send(())?;
    assert_eq!(worker.drain(PATIENCE)?, Some(((), Some(1))));
    assert!(matches!(worker.drain(PATIENCE), Err(Error::Transport)));
    assert!(seen.recv().is_err());
    Ok(())
}

#[test]
fn a_terminal_result_stops_the_other_thread_from_starting_queued_work() -> Test {
    let (_poll, waker) = waker()?;
    let mut worker = Worker::new(
        "handoff",
        ONE.saturating_add(1),
        ONE.saturating_add(2),
        &waker,
        |result| *result == Some(2),
    )?;
    let (release, released) = mpsc::channel::<()>();
    let (finish, finishing) = mpsc::channel::<()>();
    let (ran, seen) = mpsc::channel();
    let (started, running) = mpsc::channel();
    worker.submit(1, move || {
        u8::from(started.send(()).is_ok() && released.recv_timeout(PATIENCE).is_ok())
    })?;
    running.recv_timeout(PATIENCE)?;
    worker.submit(2, move || {
        if finishing.recv_timeout(PATIENCE).is_ok() {
            2
        } else {
            0
        }
    })?;
    worker.submit(3, move || u8::from(ran.send(()).is_ok()))?;
    finish.send(())?;
    assert_eq!(worker.drain(PATIENCE)?, Some((2, Some(2))));
    release.send(())?;
    assert_eq!(worker.drain(PATIENCE)?, Some((1, Some(1))));
    assert!(matches!(worker.drain(PATIENCE), Err(Error::Transport)));
    assert!(matches!(
        seen.recv_timeout(PATIENCE),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    Ok(())
}
