//! Borrows the original typed allocation behind a declared Send + Sync boundary.
use std::{
    fmt,
    ops::Deref,
    sync::{Arc, Weak},
};

trait ArcBacking<T>: Send + Sync {
    fn get(&self) -> &T;
    fn get_mut(&mut self) -> &mut T;
    fn into_arc(self: Arc<Self>) -> Arc<T>;
}

impl<T: Send + Sync> ArcBacking<T> for T {
    fn get(&self) -> &T {
        self
    }

    fn get_mut(&mut self) -> &mut T {
        self
    }

    fn into_arc(self: Arc<Self>) -> Arc<T> {
        self
    }
}

pub struct ThreadSafeArc<T>(Arc<dyn ArcBacking<T>>);
pub struct ThreadSafeWeak<T>(Weak<dyn ArcBacking<T>>);

impl<T: Send + Sync + 'static> ThreadSafeArc<T> {
    pub fn new(value: T) -> Self {
        Arc::new(value).into()
    }

    pub fn from_arc(value: Arc<T>) -> Self {
        Self(value)
    }
}

impl<T: Send + Sync + 'static> From<Arc<T>> for ThreadSafeArc<T> {
    fn from(value: Arc<T>) -> Self {
        Self::from_arc(value)
    }
}

impl<T> ThreadSafeArc<T> {
    pub fn get_mut(&mut self) -> Option<&mut T> {
        Arc::get_mut(&mut self.0).map(ArcBacking::get_mut)
    }

    pub fn into_arc(self) -> Arc<T> {
        ArcBacking::into_arc(self.0)
    }

    pub fn to_arc(&self) -> Arc<T> {
        self.clone().into_arc()
    }

    pub fn downgrade(&self) -> ThreadSafeWeak<T> {
        ThreadSafeWeak(Arc::downgrade(&self.0))
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> ThreadSafeWeak<T> {
    pub fn strong_count(&self) -> usize {
        self.0.strong_count()
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }

    pub fn upgrade(&self) -> Option<ThreadSafeArc<T>> {
        self.0.upgrade().map(ThreadSafeArc)
    }
}

impl<T> Clone for ThreadSafeArc<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Deref for ThreadSafeArc<T> {
    type Target = T;

    fn deref(&self) -> &T {
        ArcBacking::get(&*self.0)
    }
}

impl<T: fmt::Debug> fmt::Debug for ThreadSafeArc<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.deref().fmt(formatter)
    }
}

impl<T> Clone for ThreadSafeWeak<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> fmt::Debug for ThreadSafeWeak<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl<T: PartialEq> PartialEq for ThreadSafeArc<T> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: Eq> Eq for ThreadSafeArc<T> {}
