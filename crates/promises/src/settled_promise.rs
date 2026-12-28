//! Port of FulfilledPromise.php and RejectedPromise.php: promises that
//! are settled when they are made.
//!
//! Upstream: guzzlehttp/promises src/FulfilledPromise.php src/RejectedPromise.php

#![expect(
    clippy::disallowed_types,
    reason = "PHP objects are handles: promises, callables and queues are shared by every copy, as in PHP"
)]

use std::fmt;
use std::sync::{Arc, Weak};

use php2rs_compatibility_tools::value::{PhpArray, PhpObject, Value};

use crate::exception::{self, Exception, Throws};
use crate::promise::Promise;
use crate::promise_interface::{
    Callback, PROMISE_INTERFACE, PromiseInterface, PromiseRef, State, has_method, thunk,
};
use crate::task_queue::task;
use crate::{create, utils};

/// `GuzzleHttp\Promise\FulfilledPromise`: a promise that has been
/// fulfilled.
pub struct FulfilledPromise {
    this: Weak<Self>,
    value: Value,
}

/// `GuzzleHttp\Promise\RejectedPromise`: a promise that has been rejected.
pub struct RejectedPromise {
    this: Weak<Self>,
    reason: Value,
}

impl fmt::Debug for FulfilledPromise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FulfilledPromise").finish_non_exhaustive()
    }
}

impl fmt::Debug for RejectedPromise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RejectedPromise").finish_non_exhaustive()
    }
}

impl FulfilledPromise {
    /// `GuzzleHttp\Promise\FulfilledPromise`.
    pub const CLASS: &'static str = "GuzzleHttp\\Promise\\FulfilledPromise";

    /// `new FulfilledPromise($value)`: a thenable value is an
    /// `\InvalidArgumentException`.
    pub fn new(value: Value) -> Throws<Arc<Self>> {
        if has_method(&value, "then") {
            return Err(Exception::new(
                "InvalidArgumentException",
                "You cannot create a FulfilledPromise with a promise.",
            )
            .into_value());
        }
        Ok(Arc::new_cyclic(|this| Self {
            this: this.clone(),
            value,
        }))
    }
}

impl RejectedPromise {
    /// `GuzzleHttp\Promise\RejectedPromise`.
    pub const CLASS: &'static str = "GuzzleHttp\\Promise\\RejectedPromise";

    /// `new RejectedPromise($reason)`: a thenable reason is an
    /// `\InvalidArgumentException`.
    pub fn new(reason: Value) -> Throws<Arc<Self>> {
        if has_method(&reason, "then") {
            return Err(Exception::new(
                "InvalidArgumentException",
                "You cannot create a RejectedPromise with a promise.",
            )
            .into_value());
        }
        Ok(Arc::new_cyclic(|this| Self {
            this: this.clone(),
            reason,
        }))
    }
}

/// The promise that `then()` returns for a settled promise: it runs
/// `callback` on `value` in the queue.
fn settled_then(value: &Value, callback: Callback) -> PromiseRef {
    let queue = utils::queue();
    let run = {
        let queue = Arc::clone(&queue);
        thunk(move || queue.run())
    };
    let p = Promise::new(Some(run), None);
    let value = value.clone();
    let promise = Arc::clone(&p);
    queue.add(task(move || {
        if promise.get_state() == State::Pending {
            match callback(value.clone()) {
                Ok(v) => {
                    if let Err(e) = promise.resolve(v)
                        && promise.get_state() == State::Pending
                    {
                        let _ = promise.reject(e);
                    }
                }
                Err(e) => {
                    if promise.get_state() == State::Pending {
                        let _ = promise.reject(e);
                    }
                }
            }
        }
        Ok(())
    }));
    p
}

impl PromiseInterface for FulfilledPromise {
    fn then(&self, on_fulfilled: Option<Callback>, _on_rejected: Option<Callback>) -> PromiseRef {
        // Return itself if there is no onFulfilled function.
        on_fulfilled.map_or_else(
            || {
                self.this.upgrade().map_or_else(
                    || create::promise_for(self.value.clone()),
                    |p| p as PromiseRef,
                )
            },
            |on_fulfilled| settled_then(&self.value, on_fulfilled),
        )
    }

    fn get_state(&self) -> State {
        State::Fulfilled
    }

    fn resolve(&self, value: Value) -> Throws<()> {
        if !value.identical(&self.value) {
            return Err(exception::logic_exception(
                "Cannot resolve a fulfilled promise",
            ));
        }
        Ok(())
    }

    fn reject(&self, _reason: Value) -> Throws<()> {
        Err(exception::logic_exception(
            "Cannot reject a fulfilled promise",
        ))
    }

    fn cancel(&self) -> Throws<()> {
        Ok(())
    }

    fn wait(&self, unwrap: bool) -> Throws<Value> {
        Ok(if unwrap {
            self.value.clone()
        } else {
            Value::Null
        })
    }

    fn to_value(&self) -> Value {
        self.this
            .upgrade()
            .map_or(Value::Null, |p| Value::Object(p))
    }
}

impl PromiseInterface for RejectedPromise {
    fn then(&self, _on_fulfilled: Option<Callback>, on_rejected: Option<Callback>) -> PromiseRef {
        // If there's no onRejected callback then just return self.
        on_rejected.map_or_else(
            || {
                self.this.upgrade().map_or_else(
                    || create::rejection_for(self.reason.clone()),
                    |p| p as PromiseRef,
                )
            },
            |on_rejected| settled_then(&self.reason, on_rejected),
        )
    }

    fn get_state(&self) -> State {
        State::Rejected
    }

    fn resolve(&self, _value: Value) -> Throws<()> {
        Err(exception::logic_exception(
            "Cannot resolve a rejected promise",
        ))
    }

    fn reject(&self, reason: Value) -> Throws<()> {
        if !reason.identical(&self.reason) {
            return Err(exception::logic_exception(
                "Cannot reject a rejected promise",
            ));
        }
        Ok(())
    }

    fn cancel(&self) -> Throws<()> {
        Ok(())
    }

    fn wait(&self, unwrap: bool) -> Throws<Value> {
        if unwrap {
            return Err(create::exception_for(self.reason.clone()));
        }
        Ok(Value::Null)
    }

    fn to_value(&self) -> Value {
        self.this
            .upgrade()
            .map_or(Value::Null, |p| Value::Object(p))
    }
}

impl PhpObject for FulfilledPromise {
    fn class(&self) -> &str {
        Self::CLASS
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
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

impl PhpObject for RejectedPromise {
    fn class(&self) -> &str {
        Self::CLASS
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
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
