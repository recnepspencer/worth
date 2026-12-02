//! Serialized journal publication with nested access for synchronous coupled writers.
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::{Condvar, Mutex, PoisonError};
use std::thread::{self, ThreadId};

#[derive(Default)]
pub(super) struct PublicationDriver {
    owner: Mutex<Option<(ThreadId, usize)>>,
    released: Condvar,
}

impl PublicationDriver {
    pub(super) fn enter(&self) -> PublicationGuard<'_> {
        let current = thread::current().id();
        let mut owner = self.owner.lock().unwrap_or_else(PoisonError::into_inner);
        while owner.as_ref().is_some_and(|(thread, _)| *thread != current) {
            owner = self
                .released
                .wait(owner)
                .unwrap_or_else(PoisonError::into_inner);
        }
        owner.get_or_insert((current, 0)).1 += 1;
        PublicationGuard {
            driver: self,
            thread: PhantomData,
        }
    }
}

pub(super) struct PublicationGuard<'a> {
    driver: &'a PublicationDriver,
    thread: PhantomData<Rc<()>>,
}

impl Drop for PublicationGuard<'_> {
    fn drop(&mut self) {
        let mut owner = self
            .driver
            .owner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (_, depth) = owner
            .as_mut()
            .expect("the publication guard retains its owner");
        *depth -= 1;
        if *depth == 0 {
            *owner = None;
            self.driver.released.notify_one();
        }
    }
}
