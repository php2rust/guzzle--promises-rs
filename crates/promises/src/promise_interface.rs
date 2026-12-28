//! Port of PromiseInterface.php and PromisorInterface.php: the promise
//! contract, its callbacks and promises as PHP values.
//!
//! A promise is a PHP object: every promise type is also a [`PhpObject`],
//! and [`PromiseInterface::to_value`] gives the same object as a value, so
//! `===` on promises compares instances. [`as_promise`] answers
//! `$value instanceof PromiseInterface` and gives the promise back.
//!
//! Upstream: guzzlehttp/promises src/PromiseInterface.php src/PromisorInterface.php

#![expect(
    clippy::disallowed_types,
    reason = "PHP objects are handles: promises, callables and queues are shared by every copy, as in PHP"
)]

use std::any::Any;
use std::sync::{Arc, Mutex};
use std::{fmt, ptr};

use php2rs_compatibility_tools::value::{Object, PhpObject, Value};

use crate::exception::Throws;

/// The three states of a promise (`PromiseInterface::PENDING` and the
/// others).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// `'pending'`.
    Pending,
    /// `'fulfilled'`.
    Fulfilled,
    /// `'rejected'`.
    Rejected,
}

impl State {
    /// The state's string, as `getState()` returns it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Fulfilled => "fulfilled",
            Self::Rejected => "rejected",
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `GuzzleHttp\Promise\PromiseInterface`.
pub const PROMISE_INTERFACE: &str = "GuzzleHttp\\Promise\\PromiseInterface";

/// An `onFulfilled` or `onRejected` callback: it gets the value or the
/// reason and returns the next value, or throws.
pub type Callback = Arc<dyn Fn(Value) -> Throws<Value> + Send + Sync>;

/// A wait or cancel function: a callable that takes no argument.
pub type Thunk = Arc<dyn Fn() -> Throws<()> + Send + Sync>;

/// A promise of any type, as PHP holds a `PromiseInterface`.
pub type PromiseRef = Arc<dyn PromiseInterface>;

/// A callback from a closure.
pub fn callback(f: impl Fn(Value) -> Throws<Value> + Send + Sync + 'static) -> Callback {
    Arc::new(f)
}

/// A wait or cancel function from a closure.
pub fn thunk(f: impl Fn() -> Throws<()> + Send + Sync + 'static) -> Thunk {
    Arc::new(f)
}

/// `GuzzleHttp\Promise\PromiseInterface`: a promise represents the eventual
/// result of an asynchronous operation.
pub trait PromiseInterface: PhpObject {
    /// `then($onFulfilled, $onRejected)`: appends fulfillment and rejection
    /// handlers, and returns a new promise resolving to the return value
    /// of the called handler.
    fn then(&self, on_fulfilled: Option<Callback>, on_rejected: Option<Callback>) -> PromiseRef;

    /// `otherwise($onRejected)`: a rejection handler only.
    fn otherwise(&self, on_rejected: Callback) -> PromiseRef {
        self.then(None, Some(on_rejected))
    }

    /// `getState()`.
    fn get_state(&self) -> State;

    /// `resolve($value)`. Errors are the `\LogicException`s upstream
    /// throws.
    fn resolve(&self, value: Value) -> Throws<()>;

    /// `reject($reason)`.
    fn reject(&self, reason: Value) -> Throws<()>;

    /// `cancel()`: throws when the cancel function fails after it settled
    /// the promise.
    fn cancel(&self) -> Throws<()>;

    /// `wait($unwrap)`: waits until the promise completes and gives its
    /// value (`null` without unwrap); a rejection throws.
    fn wait(&self, unwrap: bool) -> Throws<Value>;

    /// The promise as a PHP value (the same object).
    fn to_value(&self) -> Value;
}

/// `GuzzleHttp\Promise\PromisorInterface`.
pub trait PromisorInterface {
    /// `promise()`.
    fn promise(&self) -> PromiseRef;
}

/// Gives the promise behind a PHP object of one promise type.
type Downcast = fn(&Object) -> Option<PromiseRef>;

static TYPES: Mutex<Vec<Downcast>> = Mutex::new(Vec::new());

/// Makes [`as_promise`] know the promise type `T`, as PHP knows every class
/// that implements `PromiseInterface`. This crate's types are registered
/// already.
pub fn register_promise_type<T: PromiseInterface>() {
    fn downcast<T: PromiseInterface>(object: &Object) -> Option<PromiseRef> {
        let object: Object = Arc::clone(object);
        let any: Arc<dyn Any + Send + Sync> = object;
        any.downcast::<T>().ok().map(|p| p as PromiseRef)
    }
    let Ok(mut types) = TYPES.lock() else {
        return;
    };
    let f: Downcast = downcast::<T>;
    if !types.iter().any(|g| ptr::fn_addr_eq(*g, f)) {
        types.push(f);
    }
}

/// `$value instanceof PromiseInterface`: the promise, for a promise.
pub fn as_promise(value: &Value) -> Option<PromiseRef> {
    let Value::Object(object) = value else {
        return None;
    };
    if let Some(promise) = crate::builtin_downcast(object) {
        return Some(promise);
    }
    let types = TYPES.lock().map_or_else(|_| Vec::new(), |t| t.clone());
    types.iter().find_map(|f| f(object))
}

/// Whether two promises are the same instance (`===`).
pub fn same_promise(a: &PromiseRef, b: &PromiseRef) -> bool {
    ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b))
}

/// `is_object($value) && method_exists($value, $method)`.
pub fn has_method(value: &Value, method: &str) -> bool {
    match value {
        Value::Object(o) => o.methods().iter().any(|m| m.eq_ignore_ascii_case(method)),
        _ => false,
    }
}
