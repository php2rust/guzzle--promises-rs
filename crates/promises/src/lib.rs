//! Port of guzzlehttp/promises 3.2.0: Promises/A+ promises with a
//! synchronous `wait()`, a per-thread task queue, and helpers over
//! iterables of promises.
//!
//! Promise values and rejection reasons are PHP values (php-value's
//! [`Value`]); a promise is itself a PHP object, so a promise can be
//! resolved with another promise or a thenable object. Callbacks throw by
//! returning `Err` with the exception object ([`exception::Throws`]).
//!
//! guzzlehttp/promises copyright (c) 2015 Michael Dowling, Graham
//! Campbell, Tobias Nyholm and Tobias Schultze; MIT.
//!
//! Upstream: none

#![expect(
    clippy::disallowed_types,
    reason = "PHP objects are handles: a promise is shared by every copy, as in PHP"
)]
#![forbid(unsafe_code)]

use std::any::Any;
use std::sync::Arc;

use php2rs_compatibility_tools::value::{Object, Value};

pub mod coroutine;
pub mod create;
pub mod each_promise;
pub mod exception;
pub mod non_serializable_trait;
pub mod promise;
pub mod promise_interface;
pub mod settled_promise;
pub mod state;
pub mod task_queue;
pub mod utils;

pub use coroutine::{Co, Coroutine};
pub use each_promise::{Concurrency, Config, EachFn, EachPromise, each_fn};
pub use exception::{Exception, Throws};
pub use php2rs_compatibility_tools::value::Value as PhpValue;
pub use promise::Promise;
pub use promise_interface::{
    Callback, PromiseInterface, PromiseRef, PromisorInterface, State, Thunk, as_promise, callback,
    register_promise_type, thunk,
};
pub use settled_promise::{FulfilledPromise, RejectedPromise};
pub use task_queue::{TaskQueue, TaskQueueInterface};

/// The methods of `PromiseInterface`, which `method_exists()` finds on
/// every promise.
const PROMISE_METHODS: &[&str] = &[
    "then",
    "otherwise",
    "wait",
    "getState",
    "resolve",
    "reject",
    "cancel",
];

/// The promise behind an object of one of this crate's promise types.
fn builtin_downcast(object: &Object) -> Option<PromiseRef> {
    let object: Object = Arc::clone(object);
    let any: Arc<dyn Any + Send + Sync> = object;
    let any = match any.downcast::<Promise>() {
        Ok(p) => return Some(p),
        Err(any) => any,
    };
    let any = match any.downcast::<FulfilledPromise>() {
        Ok(p) => return Some(p),
        Err(any) => any,
    };
    let any = match any.downcast::<RejectedPromise>() {
        Ok(p) => return Some(p),
        Err(any) => any,
    };
    any.downcast::<Coroutine>().ok().map(|p| p as PromiseRef)
}

/// `$promise` as a PHP value.
pub fn value_of(promise: &PromiseRef) -> Value {
    promise.to_value()
}
