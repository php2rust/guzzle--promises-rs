//! Port of EachPromise.php: a promise that iterates over promises (or
//! values) with optional concurrency, and of Each.php, its static helpers.
//!
//! The iterator sits behind its own lock. A callback that runs while the
//! iterator moves (a generator body that waits on a promise) and that asks
//! the iterator for more gets PHP's "Cannot resume an already running
//! generator" error instead of a deadlock.
//!
//! Upstream: guzzlehttp/promises src/EachPromise.php src/Each.php

#![expect(
    clippy::disallowed_types,
    reason = "PHP objects are handles: promises, callables and queues are shared by every copy, as in PHP"
)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::{fmt, mem};

use php2rs_compatibility_tools::value::{PhpArray, PhpObject, Thrown, Value};

use crate::create::{self, Iter};
use crate::exception::{self, Throws};
use crate::promise::Promise;
use crate::promise_interface::{
    PromiseInterface, PromiseRef, PromisorInterface, State, callback, thunk,
};
use crate::task_queue::task;
use crate::{non_serializable_trait, utils};

/// A `fulfilled` or `rejected` callback of [`EachPromise`]: it gets the
/// value or reason, the iterator key and the aggregate promise.
pub type EachFn = Arc<dyn Fn(Value, Value, PromiseRef) -> Throws<()> + Send + Sync>;

/// An [`EachFn`] from a closure.
pub fn each_fn(
    f: impl Fn(Value, Value, PromiseRef) -> Throws<()> + Send + Sync + 'static,
) -> EachFn {
    Arc::new(f)
}

/// The `concurrency` option: a number, or a callable that gets the number
/// of pending promises and returns the number allowed.
#[derive(Clone)]
pub enum Concurrency {
    /// An integer; 0 means no limit.
    Limit(i64),
    /// A callable.
    Dynamic(Arc<dyn Fn(usize) -> Throws<i64> + Send + Sync>),
}

impl Concurrency {
    /// A callable concurrency.
    pub fn dynamic(f: impl Fn(usize) -> Throws<i64> + Send + Sync + 'static) -> Self {
        Self::Dynamic(Arc::new(f))
    }

    /// PHP's truthiness of the option.
    const fn is_set(&self) -> bool {
        match self {
            Self::Limit(n) => *n != 0,
            Self::Dynamic(_) => true,
        }
    }
}

/// The `$config` array of `new EachPromise($iterable, $config)`.
#[derive(Clone, Default)]
pub struct Config {
    /// `concurrency`.
    pub concurrency: Option<Concurrency>,
    /// `fulfilled`.
    pub fulfilled: Option<EachFn>,
    /// `rejected`.
    pub rejected: Option<EachFn>,
}

struct EachState {
    pending: Option<BTreeMap<usize, PromiseRef>>,
    next_pending_index: usize,
    concurrency: Option<Concurrency>,
    on_fulfilled: Option<EachFn>,
    on_rejected: Option<EachFn>,
    aggregate: Option<Arc<Promise>>,
    lock: IterLock,
    /// `$currentDeferred`: whether the iterator already moved to an item
    /// that was not admitted.
    current_deferred: bool,
}

/// `$mutex` and `$stepWhileLocked`: whether the iterator is moving, and
/// whether a step was skipped while it moved.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IterLock {
    /// The iterator is free.
    Free,
    /// The iterator is moving.
    Locked,
    /// The iterator is moving and a step was skipped.
    SteppedWhileLocked,
}

struct Shared {
    state: Mutex<EachState>,
    iterable: Mutex<Option<Iter>>,
    /// Whether the key of an item is read before its promise is made.
    /// Making the promise of a thenable can run code that advances the
    /// iterator.
    key_first: bool,
}

/// `GuzzleHttp\Promise\EachPromise`: a promise that iterates over a list of
/// promises.
pub struct EachPromise {
    shared: Arc<Shared>,
}

impl fmt::Debug for EachPromise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EachPromise").finish_non_exhaustive()
    }
}

fn running() -> Value {
    exception::from_thrown(Thrown::new(
        "Error",
        "Cannot resume an already running generator",
        0,
    ))
}

impl EachPromise {
    /// `GuzzleHttp\Promise\EachPromise`.
    pub const CLASS: &'static str = "GuzzleHttp\\Promise\\EachPromise";

    /// `new EachPromise($iterable, $config)`.
    pub fn new(iterable: &Value, config: Config) -> Throws<Self> {
        Ok(Self::from_iter(create::iter_for(iterable)?, config))
    }

    /// `new EachPromise($iterator, $config)` over an iterator.
    pub fn from_iter(iterable: Iter, config: Config) -> Self {
        Self::create(iterable, config, false)
    }

    /// As [`Self::from_iter()`], but the key of an item is the one that the
    /// iterator had when the item was read.
    pub(crate) fn with_key_first(iterable: Iter, config: Config) -> Self {
        Self::create(iterable, config, true)
    }

    fn create(iterable: Iter, config: Config, key_first: bool) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(EachState {
                pending: Some(BTreeMap::new()),
                next_pending_index: 0,
                concurrency: config.concurrency,
                on_fulfilled: config.fulfilled,
                on_rejected: config.rejected,
                aggregate: None,
                lock: IterLock::Free,
                current_deferred: false,
            }),
            iterable: Mutex::new(Some(iterable)),
            key_first,
        });
        Self { shared }
    }
}

impl EachPromise {
    /// Whether a private property is set (not `null`), for upstream's
    /// tests that read it by reflection (`PropertyHelper::get()`):
    /// `onFulfilled`, `onRejected`, `iterable`, `pending`, `concurrency`.
    #[doc(hidden)]
    pub fn property_is_set(&self, name: &str) -> bool {
        if name == "iterable" {
            return self.shared.with_iter(|_| Ok(())).is_ok_and(|i| i.is_some());
        }
        let state = self.shared.state();
        match name {
            "onFulfilled" => state.on_fulfilled.is_some(),
            "onRejected" => state.on_rejected.is_some(),
            "pending" => state.pending.is_some(),
            "concurrency" => state.concurrency.is_some(),
            _ => false,
        }
    }

    /// `count($this->pending)`, or `None` when `pending` is `null`.
    #[doc(hidden)]
    pub fn pending_count(&self) -> Option<usize> {
        self.shared.state().pending.as_ref().map(BTreeMap::len)
    }

    /// `$iterable->valid()` on the iterator the promise holds: `false`
    /// once it is used up and dropped.
    #[doc(hidden)]
    pub fn iterator_valid(&self) -> bool {
        self.shared.valid().unwrap_or(false)
    }
}

impl PromisorInterface for EachPromise {
    fn promise(&self) -> PromiseRef {
        Shared::promise(&self.shared)
    }
}

impl PhpObject for EachPromise {
    fn class(&self) -> &str {
        Self::CLASS
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn serialize_exception(&self) -> Option<Thrown> {
        Some(non_serializable_trait::serialize_exception(Self::CLASS))
    }

    fn instance_of(&self, class: &str) -> bool {
        matches!(
            class.trim_start_matches('\\'),
            Self::CLASS | "GuzzleHttp\\Promise\\PromisorInterface"
        )
    }
}

impl Shared {
    #[expect(
        clippy::disallowed_methods,
        reason = "a callback that panicked leaves the state as it was, as PHP would stop there"
    )]
    fn state(&self) -> MutexGuard<'_, EachState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn aggregate(&self) -> Option<Arc<Promise>> {
        self.state().aggregate.clone()
    }

    fn aggregate_rejected(&self) -> bool {
        self.aggregate()
            .is_some_and(|a| a.get_state() == State::Rejected)
    }

    fn aggregate_settled(&self) -> bool {
        self.aggregate()
            .is_none_or(|a| a.get_state() != State::Pending)
    }

    /// Runs `f` on the iterator, or gives PHP's error for a generator that
    /// is already running.
    fn with_iter<T>(&self, f: impl FnOnce(&mut Iter) -> Result<T, Thrown>) -> Throws<Option<T>> {
        #[expect(
            clippy::disallowed_methods,
            reason = "a generator body that panicked leaves the iterator as it was"
        )]
        let mut guard = match self.iterable.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::WouldBlock) => return Err(running()),
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
        };
        guard.as_mut().map_or_else(
            || Ok(None),
            |iter| f(iter).map(Some).map_err(exception::from_thrown),
        )
    }

    fn valid(&self) -> Throws<bool> {
        Ok(self.with_iter(|i| i.valid())?.unwrap_or(false))
    }

    fn promise(this: &Arc<Self>) -> PromiseRef {
        if let Some(aggregate) = this.aggregate() {
            return aggregate;
        }

        let aggregate = Self::create_promise(this);
        let result = (|| {
            this.with_iter(|i| i.rewind())?;
            Self::refill_pending(this)?;
            let empty = this.state().pending.as_ref().is_none_or(BTreeMap::is_empty);
            if empty {
                let this = Arc::clone(this);
                utils::queue().add(task(move || {
                    let Some(aggregate) = this.aggregate() else {
                        return Ok(());
                    };
                    if aggregate.get_state() != State::Pending {
                        return Ok(());
                    }
                    if let Err(e) = this.check_if_finished() {
                        let _ = aggregate.reject(e);
                    }
                    Ok(())
                }));
            }
            Ok::<(), Value>(())
        })();
        if let Err(e) = result
            && !this.aggregate_rejected()
        {
            let _ = aggregate.reject(e);
        }
        aggregate
    }

    fn create_promise(this: &Arc<Self>) -> Arc<Promise> {
        let wait = {
            let this = Arc::clone(this);
            thunk(move || this.wait_all())
        };
        let aggregate = Promise::new(Some(wait), None);
        {
            let mut state = this.state();
            state.lock = IterLock::Free;
            state.aggregate = Some(Arc::clone(&aggregate));
        }

        // Clear the references when the promise is resolved.
        let clear = {
            let this = Arc::clone(this);
            callback(move |_| {
                {
                    let mut state = this.state();
                    state.concurrency = None;
                    state.pending = None;
                    state.on_fulfilled = None;
                    state.on_rejected = None;
                    state.next_pending_index = 0;
                }
                if let Ok(mut iterable) = this.iterable.try_lock() {
                    *iterable = None;
                }
                Ok(Value::Null)
            })
        };
        aggregate.then(Some(clear.clone()), Some(clear));
        aggregate
    }

    /// The aggregate's wait function.
    fn wait_all(self: &Arc<Self>) -> Throws<()> {
        loop {
            if self.check_if_finished()? {
                return Ok(());
            }
            // Consume a potentially fluctuating list of promises while
            // ensuring that indexes are maintained (precluding
            // array_shift).
            let mut cursor: Option<usize> = None;
            loop {
                let next = {
                    let state = self.state();
                    state.pending.as_ref().and_then(|pending| {
                        pending
                            .range(cursor.map_or(0, |c| c + 1)..)
                            .next()
                            .map(|(idx, p)| (*idx, Arc::clone(p)))
                    })
                };
                let Some((idx, promise)) = next else {
                    break;
                };
                cursor = Some(idx);
                promise.wait(true)?;
                if self.aggregate_settled() {
                    return Ok(());
                }
            }
            // Refill and re-sweep; give up only when nothing remains.
            if let Err(e) = Self::refill_pending(self)
                && !self.aggregate_rejected()
            {
                return Err(e);
            }
            let empty = self.state().pending.as_ref().is_none_or(BTreeMap::is_empty);
            if self.aggregate_settled() || empty {
                return Ok(());
            }
        }
    }

    fn refill_pending(this: &Arc<Self>) -> Throws<()> {
        let (concurrency, pending_count) = {
            let state = this.state();
            (
                state.concurrency.clone().filter(Concurrency::is_set),
                state.pending.as_ref().map_or(0, BTreeMap::len),
            )
        };
        let Some(concurrency) = concurrency else {
            // Add all pending promises.
            while Self::add_pending(this)? && this.advance_iterator()? {}
            return Ok(());
        };

        // Add only up to N pending promises.
        let concurrency = match concurrency {
            Concurrency::Limit(n) => n,
            Concurrency::Dynamic(f) => f(pending_count)?,
        };
        // The callable can settle the aggregate; admit nothing more.
        if this.aggregate_settled() {
            return Ok(());
        }
        let pending_count = this.state().pending.as_ref().map_or(0, BTreeMap::len);
        let mut concurrency =
            (concurrency - i64::try_from(pending_count).unwrap_or(i64::MAX)).max(0);
        // Concurrency may be set to 0 to disallow new promises.
        if concurrency == 0 {
            return Ok(());
        }
        // Add the first pending promise.
        Self::add_pending(this)?;
        // Note this is special handling for concurrency=1 so that we do
        // not advance the iterator after adding the first promise. This
        // helps work around issues with generators that might not have the
        // next value to yield until promise callbacks are called.
        loop {
            concurrency -= 1;
            if concurrency == 0 || !this.advance_iterator()? || !Self::add_pending(this)? {
                break;
            }
        }
        Ok(())
    }

    fn add_pending(this: &Arc<Self>) -> Throws<bool> {
        this.state().current_deferred = false;
        if !this.valid()? {
            return Ok(false);
        }
        let read_key = || Ok::<_, Value>(this.with_iter(|i| i.key())?.unwrap_or_default());
        let current = this.with_iter(|i| i.current())?.unwrap_or_default();
        let first_key = this.key_first.then(read_key).transpose()?;
        let promise = create::promise_for(current);
        let key = first_key.map_or_else(read_key, Ok)?;

        // Iterable keys may not be unique, so we use a counter to guarantee
        // uniqueness.
        let idx = {
            let mut state = this.state();
            let idx = state.next_pending_index;
            state.next_pending_index += 1;
            idx
        };

        let on_fulfilled = {
            let this = Arc::clone(this);
            let key = key.clone();
            callback(move |value| {
                Self::step(&this, idx, key.clone(), value, State::Fulfilled)?;
                Ok(Value::Null)
            })
        };
        let on_rejected = {
            let this = Arc::clone(this);
            callback(move |reason| {
                Self::step(&this, idx, key.clone(), reason, State::Rejected)?;
                Ok(Value::Null)
            })
        };
        let chained = promise.then(Some(on_fulfilled), Some(on_rejected));
        if let Some(pending) = this.state().pending.as_mut() {
            pending.insert(idx, chained);
        }
        Ok(true)
    }

    fn advance_iterator(&self) -> Throws<bool> {
        // Place a lock on the iterator so that we ensure to not recurse,
        // preventing fatal generator errors.
        {
            let mut state = self.state();
            if state.lock != IterLock::Free {
                state.lock = IterLock::SteppedWhileLocked;
                return Ok(false);
            }
            state.lock = IterLock::Locked;
        }

        let moved = self.with_iter(|i| i.next());
        let skipped = {
            let mut state = self.state();
            state.current_deferred |= moved.is_ok();
            mem::replace(&mut state.lock, IterLock::Free) == IterLock::SteppedWhileLocked
        };
        // Advancing can settle the aggregate; admit nothing more.
        if self.aggregate_settled() {
            return Ok(false);
        }
        if let Err(e) = moved {
            if let Some(aggregate) = self.aggregate() {
                aggregate.reject(e)?;
            }
            return Ok(false);
        }

        // Run the completion check that locked steps skipped.
        if skipped {
            self.check_if_finished()?;
        }
        Ok(true)
    }

    /// `step($idx, $key, $value, $fulfilled)`: `state` is what the item
    /// became.
    fn step(this: &Arc<Self>, idx: usize, key: Value, value: Value, state: State) -> Throws<()> {
        let Err(e) = Self::run_step(this, idx, key, value, state) else {
            return Ok(());
        };
        match this.aggregate() {
            Some(aggregate) if aggregate.get_state() == State::Pending => aggregate.reject(e),
            // Only an earlier failure may hide this one.
            Some(aggregate) if aggregate.get_state() == State::Rejected => Ok(()),
            _ => Err(e),
        }
    }

    fn run_step(
        this: &Arc<Self>,
        idx: usize,
        key: Value,
        value: Value,
        state: State,
    ) -> Throws<()> {
        let (callback, aggregate) = {
            let each = this.state();
            let callback = if state == State::Fulfilled {
                each.on_fulfilled.clone()
            } else {
                each.on_rejected.clone()
            };
            (callback, each.aggregate.clone())
        };
        if let (Some(callback), Some(aggregate)) = (callback, aggregate) {
            callback(value, key, aggregate)?;
        }

        // If the promise was already resolved, then ignore this step.
        if this.aggregate_settled() {
            return Ok(());
        }

        if let Some(pending) = this.state().pending.as_mut() {
            pending.remove(&idx);
        }

        // Only refill pending promises if we are not locked, preventing the
        // EachPromise to recursively invoke the provided iterator, which
        // cause a fatal error: "Cannot resume an already running generator"
        let deferred = this.state().current_deferred;
        if (deferred || this.advance_iterator()?) && !this.check_if_finished()? {
            // Add more pending promises if possible.
            Self::refill_pending(this)?;
        }
        Ok(())
    }

    fn check_if_finished(&self) -> Throws<bool> {
        let empty = self.state().pending.as_ref().is_none_or(BTreeMap::is_empty);
        if empty && !self.valid()? {
            // Resolve the promise if there's nothing left to do.
            if let Some(aggregate) = self.aggregate() {
                aggregate.resolve(Value::Null)?;
            }
            return Ok(true);
        }
        Ok(false)
    }
}

/// `Each::of($iterable, $onFulfilled, $onRejected, $config)`: the
/// aggregate promise over the iterable, with the given callbacks and
/// `concurrency` from `$config`.
pub fn of(
    iterable: &Value,
    on_fulfilled: Option<EachFn>,
    on_rejected: Option<EachFn>,
    concurrency: Option<Concurrency>,
) -> Throws<PromiseRef> {
    let each = EachPromise::new(
        iterable,
        Config {
            concurrency,
            fulfilled: on_fulfilled,
            rejected: on_rejected,
        },
    )?;
    Ok(each.promise())
}

/// `Each::ofLimit($iterable, $concurrency, $onFulfilled, $onRejected)`.
pub fn of_limit(
    iterable: &Value,
    concurrency: Concurrency,
    on_fulfilled: Option<EachFn>,
    on_rejected: Option<EachFn>,
) -> Throws<PromiseRef> {
    of(iterable, on_fulfilled, on_rejected, Some(concurrency))
}

/// `Each::ofLimitAll($iterable, $concurrency, $onFulfilled)`: the first
/// rejection rejects the aggregate.
pub fn of_limit_all(
    iterable: &Value,
    concurrency: Concurrency,
    on_fulfilled: Option<EachFn>,
) -> Throws<PromiseRef> {
    of_limit(
        iterable,
        concurrency,
        on_fulfilled,
        Some(each_fn(|reason, _idx, aggregate| {
            if aggregate.get_state() == State::Pending {
                aggregate.reject(reason)?;
            }
            Ok(())
        })),
    )
}
