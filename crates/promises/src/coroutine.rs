//! Port of Coroutine.php: a promise driven by a generator that yields
//! promises and gets their values back.
//!
//! PHP's generator is an `async` block here: [`Coroutine::of`] takes a
//! function that gets a [`Co`] handle and returns the body. `co.yield_(x)`
//! is `yield $x`: it gives the value the coroutine sends back, or `Err`
//! with the exception it throws into the generator. A body that returns
//! `Err` threw out of the generator.
//!
//! Upstream: guzzlehttp/promises src/Coroutine.php

#![expect(
    clippy::disallowed_types,
    reason = "PHP objects are handles: promises, callables and queues are shared by every copy, as in PHP"
)]

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError, Weak};
use std::task::{Context, Poll, Waker};

use php2rs_compatibility_tools::value::{PhpArray, PhpObject, Thrown, Value};

use crate::exception::{self, Throws};
use crate::promise::Promise;
use crate::promise_interface::{
    Callback, PROMISE_INTERFACE, PromiseInterface, PromiseRef, State, callback, same_promise, thunk,
};
use crate::{create, non_serializable_trait};

/// The values that pass between a generator body and its driver.
#[derive(Default)]
struct Slot {
    /// What the body yielded last.
    yielded: Option<Value>,
    /// What the driver sends in (a value, or an exception to throw).
    input: Option<Throws<Value>>,
}

/// The generator handle a coroutine body yields through.
#[derive(Clone)]
pub struct Co {
    slot: Arc<Mutex<Slot>>,
}

impl fmt::Debug for Co {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Co").finish_non_exhaustive()
    }
}

impl Co {
    /// `yield $value`: gives what the driver sends back (`Ok`) or the
    /// exception it throws in (`Err`).
    pub fn yield_(&self, value: Value) -> impl Future<Output = Throws<Value>> + Send + 'static {
        if let Ok(mut slot) = self.slot.lock() {
            slot.yielded = Some(value);
        }
        Yield {
            slot: self.slot.clone(),
            suspended: false,
        }
    }
}

struct Yield {
    slot: Arc<Mutex<Slot>>,
    suspended: bool,
}

impl Future for Yield {
    type Output = Throws<Value>;

    fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
        if !self.suspended {
            self.suspended = true;
            return Poll::Pending;
        }
        let input = self.slot.lock().ok().and_then(|mut s| s.input.take());
        Poll::Ready(input.unwrap_or(Ok(Value::Null)))
    }
}

type Body = Pin<Box<dyn Future<Output = Throws<()>> + Send>>;

/// A generator over an `async` body: PHP's `\Generator` with `current()`,
/// `send()`, `throw()` and `valid()`.
struct Generator {
    body: Option<Body>,
    co: Co,
    current: Value,
}

impl Generator {
    fn new(body: Body, co: Co) -> Self {
        Self {
            body: Some(body),
            co,
            current: Value::Null,
        }
    }

    /// Runs the body until its next yield or its end.
    fn resume(&mut self) -> Throws<()> {
        let Some(body) = self.body.as_mut() else {
            self.current = Value::Null;
            return Ok(());
        };
        let mut cx = Context::from_waker(Waker::noop());
        match body.as_mut().poll(&mut cx) {
            Poll::Pending => {
                self.current = self
                    .co
                    .slot
                    .lock()
                    .ok()
                    .and_then(|mut s| s.yielded.take())
                    .unwrap_or_default();
                Ok(())
            }
            Poll::Ready(result) => {
                self.body = None;
                self.current = Value::Null;
                result
            }
        }
    }

    const fn valid(&self) -> bool {
        self.body.is_some()
    }

    /// `send($value)` or `throw($exception)`: the next yielded value.
    fn send(&mut self, input: Throws<Value>) -> Throws<Value> {
        if self.body.is_none() {
            return match input {
                Ok(_) => Ok(Value::Null),
                Err(e) => Err(e),
            };
        }
        if let Ok(mut slot) = self.co.slot.lock() {
            slot.input = Some(input);
        }
        self.resume()?;
        Ok(self.current.clone())
    }
}

/// `GuzzleHttp\Promise\Coroutine`: creates a promise that is resolved
/// using a generator that yields values or promises (somewhat similar to
/// C#'s async keyword).
pub struct Coroutine {
    this: Weak<Self>,
    current_promise: Mutex<Option<PromiseRef>>,
    generator: Mutex<Generator>,
    result: Mutex<PromiseRef>,
}

impl fmt::Debug for Coroutine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Coroutine").finish_non_exhaustive()
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "a callback that panicked leaves the state as it was, as PHP would stop there"
)]
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn running() -> Value {
    exception::from_thrown(Thrown::new(
        "Error",
        "Cannot resume an already running generator",
        0,
    ))
}

impl Coroutine {
    /// `GuzzleHttp\Promise\Coroutine`.
    pub const CLASS: &'static str = "GuzzleHttp\\Promise\\Coroutine";

    /// `new Coroutine($generatorFn)`, or `Coroutine::of($generatorFn)`.
    pub fn of<F, Fut>(generator_fn: F) -> Arc<Self>
    where
        F: FnOnce(Co) -> Fut,
        Fut: Future<Output = Throws<()>> + Send + 'static,
    {
        let co = Co {
            slot: Arc::new(Mutex::new(Slot::default())),
        };
        let body: Body = Box::pin(generator_fn(co.clone()));
        let coroutine = Arc::new_cyclic(|this: &Weak<Self>| {
            let wait = {
                let this = this.clone();
                thunk(move || {
                    while let Some(current) = this.upgrade().and_then(|c| c.current()) {
                        current.wait(true)?;
                    }
                    Ok(())
                })
            };
            let cancel = {
                let this = this.clone();
                thunk(move || {
                    if let Some(current) = this.upgrade().and_then(|c| c.current()) {
                        current.cancel()?;
                    }
                    Ok(())
                })
            };
            let result: PromiseRef = Promise::new(Some(wait), Some(cancel));
            Self {
                this: this.clone(),
                current_promise: Mutex::new(None),
                generator: Mutex::new(Generator::new(body, co)),
                result: Mutex::new(result),
            }
        });
        let first = {
            let mut generator = lock(&coroutine.generator);
            generator.resume().map(|()| generator.current.clone())
        };
        match first {
            Ok(current) => coroutine.next_coroutine(current),
            Err(e) => {
                let _ = coroutine.result().reject(e);
            }
        }
        coroutine
    }

    fn current(&self) -> Option<PromiseRef> {
        lock(&self.current_promise).clone()
    }

    fn result(&self) -> PromiseRef {
        lock(&self.result).clone()
    }

    /// Replaces the promise the coroutine settles (the `result` property
    /// that upstream's tests set by reflection).
    #[doc(hidden)]
    pub fn replace_result(&self, result: PromiseRef) {
        *lock(&self.result) = result;
    }

    /// Replaces the promise the coroutine waits on (the `currentPromise`
    /// property, which upstream's tests set and read by reflection).
    #[doc(hidden)]
    pub fn replace_current_promise(&self, current: Option<PromiseRef>) {
        *lock(&self.current_promise) = current;
    }

    /// The promise the coroutine waits on (`currentPromise`).
    #[doc(hidden)]
    pub fn current_promise(&self) -> Option<PromiseRef> {
        self.current()
    }

    fn next_coroutine(&self, yielded: Value) {
        // The handlers hold the coroutine, as PHP's `[$this, '_handleSuccess']`
        // does: a caller may keep only a promise chained to it. The yielded
        // promise drops them once it settles.
        let this = self.this.upgrade();
        let on_success: Callback = callback({
            let this = this.clone();
            move |value| {
                if let Some(c) = &this {
                    c.handle_success(value);
                }
                Ok(Value::Null)
            }
        });
        let on_failure: Callback = callback(move |reason| {
            if let Some(c) = &this {
                c.handle_failure(reason);
            }
            Ok(Value::Null)
        });
        let current = create::promise_for(yielded).then(Some(on_success), Some(on_failure));
        *lock(&self.current_promise) = Some(current);
    }

    fn send(&self, input: Throws<Value>) -> Throws<(Value, bool)> {
        let mut generator = match self.generator.try_lock() {
            Ok(g) => g,
            Err(TryLockError::WouldBlock) => return Err(running()),
            #[expect(
                clippy::disallowed_methods,
                reason = "a generator body that panicked leaves the generator as it was"
            )]
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
        };
        let next = generator.send(input)?;
        Ok((next, generator.valid()))
    }

    /// `_handleSuccess($value)`.
    fn handle_success(&self, value: Value) {
        *lock(&self.current_promise) = None;
        let result = self.send(Ok(value.clone())).and_then(|(next, valid)| {
            if valid {
                self.next_coroutine(next);
                Ok(())
            } else {
                self.result().resolve(value)
            }
        });
        if let Err(e) = result {
            let _ = self.result().reject(e);
        }
    }

    /// `_handleFailure($reason)`.
    fn handle_failure(&self, reason: Value) {
        *lock(&self.current_promise) = None;
        let result = self
            .send(Err(create::exception_for(reason)))
            // The throw was caught, so keep iterating on the coroutine.
            .map(|(next, _)| self.next_coroutine(next));
        if let Err(e) = result {
            let _ = self.result().reject(e);
        }
    }
}

impl PromiseInterface for Coroutine {
    fn then(&self, on_fulfilled: Option<Callback>, on_rejected: Option<Callback>) -> PromiseRef {
        self.result().then(on_fulfilled, on_rejected)
    }

    fn otherwise(&self, on_rejected: Callback) -> PromiseRef {
        self.result().otherwise(on_rejected)
    }

    fn get_state(&self) -> State {
        self.result().get_state()
    }

    fn resolve(&self, value: Value) -> Throws<()> {
        self.result().resolve(value)
    }

    fn reject(&self, reason: Value) -> Throws<()> {
        self.result().reject(reason)
    }

    fn cancel(&self) -> Throws<()> {
        if let Some(current) = self.current() {
            current.cancel()?;
            let mut promise = lock(&self.current_promise);
            if promise.as_ref().is_some_and(|p| same_promise(p, &current)) {
                // Keep the result's cancel function from cancelling it
                // again.
                *promise = None;
            }
        }
        self.result().cancel()
    }

    fn wait(&self, unwrap: bool) -> Throws<Value> {
        self.result().wait(unwrap)
    }

    fn to_value(&self) -> Value {
        self.this
            .upgrade()
            .map_or(Value::Null, |p| Value::Object(p))
    }
}

impl PhpObject for Coroutine {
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
            Self::CLASS | PROMISE_INTERFACE
        )
    }

    fn methods(&self) -> Vec<String> {
        crate::PROMISE_METHODS
            .iter()
            .map(|m| (*m).to_owned())
            .collect()
    }
}
