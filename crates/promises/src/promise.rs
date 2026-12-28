//! Port of Promise.php: a Promises/A+ promise with a synchronous `wait()`.
//!
//! The promise lives behind an `Arc` (PHP object handles), and its state
//! sits behind a lock that is never held while a callback, a wait function
//! or a cancel function runs, since those may call back into the promise.
//!
//! Upstream: guzzlehttp/promises src/Promise.php

#![expect(
    clippy::disallowed_types,
    reason = "PHP objects are handles: promises, callables and queues are shared by every copy, as in PHP"
)]

use std::any::Any;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::{fmt, iter, mem};

use php2rs_compatibility_tools::value::object::Closure;
use php2rs_compatibility_tools::value::{Object, PhpArray, PhpObject, Thrown, Value};

use crate::exception::{self, Exception, Throws};
use crate::promise_interface::{
    Callback, PROMISE_INTERFACE, PromiseInterface, PromiseRef, State, Thunk, as_promise, callback,
    has_method, same_promise, thunk,
};
use crate::task_queue::task;
use crate::{create, non_serializable_trait, utils};

/// One `then()` registration: the promise it returned and its callbacks.
#[derive(Clone)]
struct Handler {
    promise: Arc<Promise>,
    on_fulfilled: Option<Callback>,
    on_rejected: Option<Callback>,
}

/// `$waitList`: the promises before a promise in its chain, the last one
/// first. The promises of a chain share their lists, so that a long chain
/// needs memory in proportion to its length.
struct WaitList {
    promise: Arc<Promise>,
    before: Option<Arc<Self>>,
}

impl WaitList {
    /// The promises, the first one of the chain first.
    fn promises(&self) -> Vec<Arc<Promise>> {
        let mut promises: Vec<Arc<Promise>> =
            iter::successors(Some(self), |list| list.before.as_deref())
                .map(|list| Arc::clone(&list.promise))
                .collect();
        promises.reverse();
        promises
    }
}

impl Drop for WaitList {
    /// Drops the lists before this one in a loop: a chain may be longer
    /// than the stack is deep.
    fn drop(&mut self) {
        let mut before = self.before.take();
        while let Some(mut list) = before.and_then(Arc::into_inner) {
            before = list.before.take();
        }
    }
}

/// `$cancelFn`.
enum CancelFn {
    /// The function given to the constructor.
    Function(Thunk),
    /// The promise whose `then()` returned this one.
    Parent(Arc<Promise>),
}

struct Inner {
    state: State,
    result: Value,
    cancel_fn: Option<CancelFn>,
    wait_fn: Option<Thunk>,
    wait_list: Option<Arc<WaitList>>,
    handlers_before: Option<Vec<Handler>>,
    handlers: Option<Vec<Handler>>,
}

/// `GuzzleHttp\Promise\Promise`.
pub struct Promise {
    this: Weak<Self>,
    inner: Mutex<Inner>,
}

impl fmt::Debug for Promise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Promise")
            .field("state", &self.get_state())
            .finish_non_exhaustive()
    }
}

impl Promise {
    /// `GuzzleHttp\Promise\Promise`.
    pub const CLASS: &'static str = "GuzzleHttp\\Promise\\Promise";

    /// `new Promise($waitFn, $cancelFn)`.
    pub fn new(wait_fn: Option<Thunk>, cancel_fn: Option<Thunk>) -> Arc<Self> {
        Self::with_cancel(wait_fn, cancel_fn.map(CancelFn::Function))
    }

    fn with_cancel(wait_fn: Option<Thunk>, cancel_fn: Option<CancelFn>) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            inner: Mutex::new(Inner {
                state: State::Pending,
                result: Value::Null,
                cancel_fn,
                wait_fn,
                wait_list: None,
                handlers_before: Some(Vec::new()),
                handlers: Some(Vec::new()),
            }),
        })
    }

    /// `new Promise()`: no wait or cancel function.
    pub fn pending() -> Arc<Self> {
        Self::new(None, None)
    }

    /// A promise whose wait and cancel functions get the promise itself,
    /// as a PHP closure that captures `&$p`.
    pub fn with_self(
        wait_fn: Option<impl Fn(&Self) -> Throws<()> + Send + Sync + 'static>,
        cancel_fn: Option<impl Fn(&Self) -> Throws<()> + Send + Sync + 'static>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|this: &Weak<Self>| {
            let wait_fn = wait_fn.map(|f| {
                let this = this.clone();
                thunk(move || this.upgrade().map_or(Ok(()), |p| f(&p)))
            });
            let cancel_fn = cancel_fn.map(|f| {
                let this = this.clone();
                CancelFn::Function(thunk(move || this.upgrade().map_or(Ok(()), |p| f(&p))))
            });
            Self {
                this: this.clone(),
                inner: Mutex::new(Inner {
                    state: State::Pending,
                    result: Value::Null,
                    cancel_fn,
                    wait_fn,
                    wait_list: None,
                    handlers_before: Some(Vec::new()),
                    handlers: Some(Vec::new()),
                }),
            }
        })
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "a callback that panicked leaves the state as it was, as PHP would stop there"
    )]
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A callback that panicked leaves the state as it was: PHP would
        // have stopped, so the promise goes on from there.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn arc(&self) -> Option<Arc<Self>> {
        self.this.upgrade()
    }

    /// The settled value or reason (`$this->result`).
    pub fn result(&self) -> Value {
        self.lock().result.clone()
    }

    /// `resolve($value)` for a value, as `then()` callbacks return one.
    pub fn settle_with(&self, state: State, value: Value) -> Throws<()> {
        self.settle(state, value)
    }

    fn settle(&self, state: State, value: Value) -> Throws<()> {
        let (handlers, before) = {
            let mut inner = self.lock();
            if inner.state != State::Pending {
                // Ignore calls with the same resolution.
                if state == inner.state && value.identical(&inner.result) {
                    return Ok(());
                }
                return Err(exception::logic_exception(if inner.state == state {
                    format!("The promise is already {state}.")
                } else {
                    format!("Cannot change a {} promise to {state}", inner.state)
                }));
            }
            if let (Some(this), Some(other)) = (self.arc(), as_promise(&value)) {
                let this: PromiseRef = this;
                if same_promise(&this, &other) {
                    return Err(exception::logic_exception(
                        "Cannot fulfill or reject a promise with itself",
                    ));
                }
            }
            // Clear out the state of the promise but stash the handlers.
            inner.state = state;
            inner.result = value.clone();
            let handlers = inner.handlers.take().unwrap_or_default();
            let before = inner.handlers_before.take().unwrap_or_default();
            inner.wait_list = None;
            inner.wait_fn = None;
            inner.cancel_fn = None;
            drop(inner);
            (handlers, before)
        };

        if handlers.is_empty() {
            return Ok(());
        }

        if let Some(next) = concrete(&value)
            && next.get_state() == State::Pending
        {
            // We can just hand our handlers to the next promise. Merging
            // would copy both lists every time, so only the shorter one is
            // moved.
            let mut next_inner = next.lock();
            let next_handlers = next_inner.handlers.take().unwrap_or_default();
            let next_before = next_inner.handlers_before.take().unwrap_or_default();
            if next_handlers.is_empty() {
                next_inner.handlers = Some(handlers);
                next_inner.handlers_before = Some(before);
            } else if next_handlers.len() + next_before.len() < handlers.len() + before.len() {
                let mut before = before;
                before.extend(next_handlers.into_iter().rev());
                before.extend(next_before);
                next_inner.handlers = Some(handlers);
                next_inner.handlers_before = Some(before);
            } else {
                let mut merged = next_handlers;
                merged.extend(before.into_iter().rev());
                merged.extend(handlers);
                next_inner.handlers = Some(merged);
                next_inner.handlers_before = Some(next_before);
            }
            drop(next_inner);
            return Ok(());
        }

        let handlers = if before.is_empty() {
            handlers
        } else {
            let mut all: Vec<Handler> = before.into_iter().rev().collect();
            all.extend(handlers);
            all
        };

        if has_method(&value, "then") {
            Self::forward(&value, handlers);
        } else {
            // A value that is not a thenable: resolve the handlers in the
            // queue with the state's index.
            let id = if state == State::Fulfilled { 1 } else { 2 };
            utils::queue().add(task(move || {
                for handler in &handlers {
                    call_handler(id, &value, handler);
                }
                Ok(())
            }));
        }
        Ok(())
    }

    /// Resolves the handlers when the forwarded thenable settles.
    fn forward(thenable: &Value, handlers: Vec<Handler>) {
        let shared = Arc::new(Mutex::new(handlers));
        let on_value = {
            let shared = Arc::clone(&shared);
            move |id: u8, value: &Value| {
                let handlers = shared.lock().map_or_else(|_| Vec::new(), |h| h.clone());
                for handler in &handlers {
                    call_handler(id, value, handler);
                }
            }
        };
        let result = if let Some(promise) = as_promise(thenable) {
            let fulfilled = on_value.clone();
            let rejected = on_value;
            promise.then(
                Some(callback(move |v| {
                    fulfilled(1, &v);
                    Ok(Value::Null)
                })),
                Some(callback(move |r| {
                    rejected(2, &r);
                    Ok(Value::Null)
                })),
            );
            Ok(())
        } else {
            call_then(thenable, on_value)
        };
        if let Err(e) = result {
            let handlers = shared
                .lock()
                .map_or_else(|_| Vec::new(), |mut h| mem::take(&mut *h));
            utils::queue().add(task(move || {
                for handler in &handlers {
                    call_handler(2, &e, handler);
                }
                Ok(())
            }));
        }
    }

    /// Rejects a cancelled promise: with what its cancel function threw,
    /// or because it was cancelled.
    fn finish_cancel(&self, failure: Option<Value>) -> Throws<()> {
        if let Some(reason) = failure {
            self.reject(reason)?;
        }
        // Reject the promise only if it wasn't rejected in a then callback.
        if self.get_state() == State::Pending {
            self.reject(
                Exception::cancellation(Value::from("Promise has been cancelled")).into_value(),
            )?;
        }
        Ok(())
    }

    fn wait_if_pending(&self) -> Throws<()> {
        let (has_wait_fn, has_wait_list) = {
            let inner = self.lock();
            if inner.state != State::Pending {
                return Ok(());
            }
            (inner.wait_fn.is_some(), inner.wait_list.is_some())
        };
        if has_wait_fn {
            self.invoke_wait_fn()?;
        } else if has_wait_list {
            self.invoke_wait_list()?;
        } else {
            // If there's no wait function, then reject the promise.
            self.reject(Value::from(
                "Cannot wait on a promise that has no internal wait function. You must provide a wait function when constructing the promise to be able to wait on a promise.",
            ))?;
        }

        utils::queue().run()?;

        if self.get_state() == State::Pending {
            self.reject(Value::from(
                "Invoking the wait callback did not resolve the promise",
            ))?;
        }
        Ok(())
    }

    fn invoke_wait_fn(&self) -> Throws<()> {
        let wait_fn = self.lock().wait_fn.take();
        let Some(wait_fn) = wait_fn else {
            return Ok(());
        };
        if let Err(reason) = wait_fn() {
            if self.get_state() == State::Pending {
                // The promise has not been resolved yet, so reject the
                // promise with the exception.
                self.reject(reason)?;
            } else {
                // The promise was already resolved, so there's a problem in
                // the application.
                return Err(reason);
            }
        }
        Ok(())
    }

    fn invoke_wait_list(&self) -> Throws<()> {
        let wait_list = self.lock().wait_list.take();
        for promise in wait_list.map_or_else(Vec::new, |list| list.promises()) {
            let mut current = promise;
            let result = loop {
                current.wait_if_pending()?;
                let result = current.result();
                match concrete(&result) {
                    Some(next) => current = next,
                    None => break result,
                }
            };
            if let Some(promise) = as_promise(&result) {
                promise.wait(false)?;
            }
        }
        Ok(())
    }
}

/// `$value instanceof Promise`: the [`Promise`] a value holds.
fn concrete(value: &Value) -> Option<Arc<Promise>> {
    let Value::Object(object) = value else {
        return None;
    };
    let object: Object = Arc::clone(object);
    let any: Arc<dyn Any + Send + Sync> = object;
    any.downcast::<Promise>().ok()
}

/// `$thenable->then($onFulfilled, $onRejected)` on an object that is no
/// `PromiseInterface`, with PHP closures; `id` 1 is fulfillment, 2 is
/// rejection.
fn call_then(
    thenable: &Value,
    on_value: impl Fn(u8, &Value) + Clone + Send + Sync + 'static,
) -> Throws<()> {
    let Value::Object(object) = thenable else {
        return Ok(());
    };
    let fulfilled = on_value.clone();
    let on_fulfilled = Closure::object(move |args| {
        fulfilled(1, args.first().unwrap_or(&Value::Null));
        Value::Null
    });
    let on_rejected = Closure::object(move |args| {
        on_value(2, args.first().unwrap_or(&Value::Null));
        Value::Null
    });
    match object.call_method("then", &[on_fulfilled, on_rejected]) {
        Some(Err(thrown)) => Err(exception::from_thrown(thrown)),
        _ => Ok(()),
    }
}

/// `callHandler($index, $value, $handler)`.
fn call_handler(index: u8, value: &Value, handler: &Handler) {
    let promise = &handler.promise;

    // The promise may have been cancelled or resolved before placing this
    // thunk in the queue.
    if promise.get_state() != State::Pending {
        return;
    }

    let callback = if index == 1 {
        handler.on_fulfilled.as_ref()
    } else {
        handler.on_rejected.as_ref()
    };
    let result = match callback {
        Some(f) => f(value.clone()).and_then(|v| promise.resolve(v)),
        // Forward resolution values as-is.
        None if index == 1 => promise.resolve(value.clone()),
        // Forward rejections down the chain.
        None => promise.reject(value.clone()),
    };
    if let Err(reason) = result {
        // The handler may have settled the promise itself.
        if promise.get_state() == State::Pending {
            let _ = promise.reject(reason);
        }
    }
}

impl PromiseInterface for Promise {
    fn then(&self, on_fulfilled: Option<Callback>, on_rejected: Option<Callback>) -> PromiseRef {
        let state = {
            let mut inner = self.lock();
            if inner.state == State::Pending {
                let this = self.arc();
                let p = Self::with_cancel(None, this.clone().map(CancelFn::Parent));
                if let Some(handlers) = inner.handlers.as_mut() {
                    handlers.push(Handler {
                        promise: Arc::clone(&p),
                        on_fulfilled,
                        on_rejected,
                    });
                }
                let before = inner.wait_list.clone();
                p.lock().wait_list = this.map(|promise| Arc::new(WaitList { promise, before }));
                return p;
            }
            (inner.state, inner.result.clone())
        };

        match state {
            (State::Fulfilled, result) => {
                create::promise_for(result).then(on_fulfilled, on_rejected)
            }
            (_, result) => {
                let rejection = create::rejection_for(result);
                match on_rejected {
                    Some(on_rejected) => rejection.then(None, Some(on_rejected)),
                    None => rejection,
                }
            }
        }
    }

    fn get_state(&self) -> State {
        self.lock().state
    }

    fn resolve(&self, value: Value) -> Throws<()> {
        self.settle(State::Fulfilled, value)
    }

    fn reject(&self, reason: Value) -> Throws<()> {
        self.settle(State::Rejected, reason)
    }

    fn cancel(&self) -> Throws<()> {
        // A loop, not a recursion: a chain may be longer than the stack is
        // deep.
        let mut chain = Vec::new();
        let mut failure = None;
        let mut next = self.arc();
        while let Some(promise) = next.take() {
            let cancel_fn = {
                let mut inner = promise.lock();
                if inner.state != State::Pending {
                    break;
                }
                inner.wait_fn = None;
                inner.wait_list = None;
                inner.cancel_fn.take()
            };
            chain.push(promise);
            match cancel_fn {
                Some(CancelFn::Parent(parent)) => next = Some(parent),
                Some(CancelFn::Function(f)) => failure = f().err(),
                None => {}
            }
        }

        while let Some(promise) = chain.pop() {
            failure = promise.finish_cancel(failure.take()).err();
        }
        failure.map_or(Ok(()), Err)
    }

    fn wait(&self, unwrap: bool) -> Throws<Value> {
        self.wait_if_pending()?;

        let (state, result) = {
            let inner = self.lock();
            (inner.state, inner.result.clone())
        };
        if let Some(promise) = as_promise(&result) {
            return promise.wait(unwrap);
        }
        if unwrap {
            if state == State::Fulfilled {
                return Ok(result);
            }
            // It's rejected so "unwrap" and throw an exception.
            return Err(create::exception_for(result));
        }
        Ok(Value::Null)
    }

    fn to_value(&self) -> Value {
        self.arc().map_or(Value::Null, |p| Value::Object(p))
    }
}

impl PhpObject for Promise {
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
