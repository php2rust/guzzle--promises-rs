//! Port of Create.php: promises, rejections, exceptions and iterators from
//! values.
//!
//! Upstream: guzzlehttp/promises src/Create.php

use php2rs_compatibility_tools::value::iteration::{Generator, PairsIterator, PhpIterator};
use php2rs_compatibility_tools::value::object::Closure;
use php2rs_compatibility_tools::value::{PhpObject, Value};

use crate::exception::{self, Exception, Throws};
use crate::promise::Promise;
use crate::promise_interface::{
    PromiseInterface, PromiseRef, State, as_promise, has_method, thunk,
};
use crate::settled_promise::{FulfilledPromise, RejectedPromise};

/// `Create::promiseFor($value)`: a promise for a value, a thenable or a
/// promise.
pub fn promise_for(value: Value) -> PromiseRef {
    if let Some(promise) = as_promise(&value) {
        return promise;
    }

    // Return a Guzzle promise that shadows the given promise.
    if let Value::Object(object) = &value
        && has_method(&value, "then")
    {
        let wait_fn = has_method(&value, "wait").then(|| {
            let object = object.clone();
            thunk(move || call(&*object, "wait", &[Value::Bool(true)]))
        });
        let cancel_fn = has_method(&value, "cancel").then(|| {
            let object = object.clone();
            thunk(move || call(&*object, "cancel", &[]))
        });
        let promise = Promise::new(wait_fn, cancel_fn);
        let resolve = {
            let promise = promise.clone();
            Closure::object(move |args| {
                let _ = promise.resolve(args.first().cloned().unwrap_or_default());
                Value::Null
            })
        };
        let reject = {
            let promise = promise.clone();
            Closure::object(move |args| {
                let _ = promise.reject(args.first().cloned().unwrap_or_default());
                Value::Null
            })
        };
        if let Err(e) = call(&**object, "then", &[resolve, reject])
            && promise.get_state() == State::Pending
        {
            // The thenable may still hold the callbacks.
            let promise = Promise::pending();
            let _ = promise.reject(e);
            return promise;
        }
        return promise;
    }

    match FulfilledPromise::new(value) {
        Ok(promise) => promise,
        Err(e) => rejection_for(e),
    }
}

/// `$object->$method(...$arguments)`, with what it throws as an exception
/// object.
fn call(object: &dyn PhpObject, method: &str, arguments: &[Value]) -> Throws<()> {
    match object.call_method(method, arguments) {
        Some(Err(thrown)) => Err(exception::from_thrown(thrown)),
        _ => Ok(()),
    }
}

/// `Create::rejectionFor($reason)`: a rejected promise for a reason, or the
/// reason itself when it is a promise.
pub fn rejection_for(reason: Value) -> PromiseRef {
    if let Some(promise) = as_promise(&reason) {
        return promise;
    }
    match RejectedPromise::new(reason) {
        Ok(promise) => promise,
        // A thenable that is no promise: PHP throws the
        // InvalidArgumentException from here.
        Err(e) => RejectedPromise::new(e).map_or_else(|_| Promise::pending() as PromiseRef, |p| p),
    }
}

/// `Create::exceptionFor($reason)`: the reason when it is a `\Throwable`,
/// else a `RejectionException` for it.
pub fn exception_for(reason: Value) -> Value {
    if exception::is_throwable(&reason) {
        return reason;
    }
    Exception::rejection(reason, None).into_value()
}

/// An iterator over an iterable value: a Rust iterator of PHP's `\Iterator`
/// methods that can move to another thread with the promise that uses it.
pub type Iter = Box<dyn PhpIterator + Send>;

/// `Create::iterFor($value)`: an iterator over an array or a
/// `\Traversable` object (a `\Generator` keeps its own position).
pub fn iter_for(value: &Value) -> Throws<Iter> {
    match value {
        Value::Array(array) => Ok(Box::new(PairsIterator::new(
            array
                .iter()
                .map(|(k, v)| (Value::from(k.clone()), v.clone()))
                .collect(),
        ))),
        Value::Object(object) => {
            if let Some(generator) = object.downcast_ref::<Generator>() {
                return Ok(Box::new(generator.clone()));
            }
            // Another `\Iterator` or `\IteratorAggregate`: its pairs, read
            // now (only a generator is read lazily).
            if let Some(iterator) = object.iterator() {
                let from = exception::from_thrown;
                let mut iterator = iterator.map_err(from)?;
                let mut pairs = Vec::new();
                iterator.rewind().map_err(from)?;
                while iterator.valid().map_err(from)? {
                    let value = iterator.current().map_err(from)?;
                    pairs.push((iterator.key().map_err(from)?, value));
                    iterator.next().map_err(from)?;
                }
                return Ok(Box::new(PairsIterator::new(pairs)));
            }
            match object.traverse() {
                Some(Ok(pairs)) => Ok(Box::new(PairsIterator::new(pairs))),
                Some(Err(thrown)) => Err(exception::from_thrown(thrown)),
                None => Err(Exception::new(
                    "TypeError",
                    format!(
                        "GuzzleHttp\\Promise\\Create::iterFor(): Argument #1 ($value) must be of type iterable, {} given",
                        object.class()
                    ),
                )
                .into_value()),
            }
        }
        _ => Err(Exception::new(
            "TypeError",
            "GuzzleHttp\\Promise\\Create::iterFor(): Argument #1 ($value) must be of type iterable",
        )
        .into_value()),
    }
}
