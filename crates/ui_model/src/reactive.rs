//! Optional, pull-based dependency tracking. No callbacks, I/O, global subscriptions or frame clock.
use std::{
    cell::{Cell, RefCell},
    ops::{Deref, DerefMut},
    rc::{Rc, Weak},
    sync::Arc,
};

thread_local! {
    static WRITING: Cell<usize> = const { Cell::new(0) };
    static COMPUTING: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    DuringBatch,
    DuringComputation,
    Cycle,
}

/// Scoped phase guards also restore the phase when a caller unwinds.
struct Phase(&'static std::thread::LocalKey<Cell<usize>>);
impl Phase {
    fn enter(key: &'static std::thread::LocalKey<Cell<usize>>) -> Self {
        key.set(key.get() + 1);
        Self(key)
    }
}
impl Drop for Phase {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

/// Writes complete before any derived read is allowed. The owning window publishes once afterwards.
pub fn batch<R>(update: impl FnOnce() -> R) -> Result<R, Error> {
    if COMPUTING.get() != 0 {
        return Err(Error::DuringComputation);
    }
    let _phase = Phase::enter(&WRITING);
    Ok(update())
}

/// Business-owned value. Deref is an untracked read; derived closures use Read::state explicitly.
pub struct State<T> {
    value: T,
    version: Rc<Cell<u64>>,
}
impl<T> State<T> {
    pub fn new(value: T) -> Self {
        Self {
            value,
            version: Rc::new(Cell::new(0)),
        }
    }
    pub fn version(&self) -> u64 {
        self.version.get()
    }
}
impl<T: Default> Default for State<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}
impl<T> Deref for State<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
impl<T: PartialEq> State<T> {
    pub fn set(&mut self, value: T) -> Result<bool, Error> {
        if COMPUTING.get() != 0 {
            return Err(Error::DuringComputation);
        }
        if value == self.value {
            return Ok(false);
        }
        self.value = value;
        self.version.set(
            self.version
                .get()
                .checked_add(1)
                .expect("state version exhausted"),
        );
        Ok(true)
    }
}
impl<T: Clone + PartialEq> State<T> {
    /// Mutate a collection without exposing an unchecked mutable reference. Even unwind invalidates.
    pub fn edit(&mut self) -> Result<Edit<'_, T>, Error> {
        if COMPUTING.get() != 0 {
            return Err(Error::DuringComputation);
        }
        let before = self.value.clone();
        Ok(Edit {
            state: self,
            before,
            _phase: Phase::enter(&WRITING),
        })
    }
}
pub struct Edit<'a, T: Clone + PartialEq> {
    state: &'a mut State<T>,
    before: T,
    _phase: Phase,
}
impl<T: Clone + PartialEq> Deref for Edit<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.state.value
    }
}
impl<T: Clone + PartialEq> DerefMut for Edit<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.state.value
    }
}
impl<T: Clone + PartialEq> Drop for Edit<'_, T> {
    fn drop(&mut self) {
        if self.before != self.state.value {
            self.state.version.set(
                self.state
                    .version
                    .get()
                    .checked_add(1)
                    .expect("state version exhausted"),
            );
        }
    }
}

#[derive(Clone)]
struct Dependency {
    version: Weak<Cell<u64>>,
    observed: u64,
}
impl Dependency {
    fn current(&self) -> bool {
        self.version
            .upgrade()
            .is_some_and(|version| version.get() == self.observed)
    }
}

/// Records only actually read inputs. Conditional branches replace their dependencies on recompute.
#[derive(Default)]
pub struct Read {
    dependencies: Vec<Dependency>,
}
impl Read {
    pub fn state<'a, T>(&mut self, state: &'a State<T>) -> &'a T {
        let version = Rc::downgrade(&state.version);
        if !self
            .dependencies
            .iter()
            .any(|dep| dep.version.ptr_eq(&version))
        {
            self.dependencies.push(Dependency {
                version,
                observed: state.version(),
            });
        }
        &state.value
    }
    /// Flatten child inputs so a parent detects invalidated grandchildren before using its cache.
    pub fn computed<T: PartialEq>(
        &mut self,
        derived: &Computed<T>,
        compute: impl FnOnce(&mut Read) -> Result<T, Error>,
    ) -> Result<Arc<T>, Error> {
        let value = derived.get(compute)?;
        let cache = derived.cache.borrow();
        for dep in &cache.as_ref().expect("derived value has cache").1 {
            if !self
                .dependencies
                .iter()
                .any(|old| old.version.ptr_eq(&dep.version))
            {
                self.dependencies.push(dep.clone());
            }
        }
        Ok(value)
    }
}

/// Pure memoized projection; the caller supplies its closure on read, so no captured owner cycle
/// or subscription survives closing a window. Existing callbacks and publication remain external.
pub struct Computed<T> {
    cache: RefCell<Option<(Arc<T>, Vec<Dependency>)>>,
    evaluating: Cell<bool>,
}
impl<T> Default for Computed<T> {
    fn default() -> Self {
        Self {
            cache: RefCell::new(None),
            evaluating: Cell::new(false),
        }
    }
}
impl<T: PartialEq> Computed<T> {
    pub fn get(
        &self,
        compute: impl FnOnce(&mut Read) -> Result<T, Error>,
    ) -> Result<Arc<T>, Error> {
        if WRITING.get() != 0 {
            return Err(Error::DuringBatch);
        }
        if self.evaluating.get() {
            return Err(Error::Cycle);
        }
        if let Some((value, deps)) = &*self.cache.borrow()
            && deps.iter().all(Dependency::current)
        {
            return Ok(value.clone());
        }
        struct Evaluation<'a>(&'a Cell<bool>);
        impl Drop for Evaluation<'_> {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }
        self.evaluating.set(true);
        let _evaluation = Evaluation(&self.evaluating);
        let _phase = Phase::enter(&COMPUTING);
        let mut read = Read::default();
        let next = compute(&mut read)?;
        let mut cache = self.cache.borrow_mut();
        let value = cache
            .as_ref()
            .filter(|(old, _)| old.as_ref() == &next)
            .map_or_else(|| Arc::new(next), |(old, _)| old.clone());
        *cache = Some((value.clone(), read.dependencies));
        Ok(value)
    }
    pub fn clear(&mut self) {
        self.cache.get_mut().take();
    }
}
