//! Port of Utils.php: the task queue, and functions over promises and
//! iterables of promises.
//!
//! Upstream: guzzlehttp/promises src/Utils.php

#![expect(
    clippy::disallowed_types,
    reason = "PHP objects are handles: promises, callables and queues are shared by every copy, as in PHP"
)]

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use php2rs_compatibility_tools::value::iteration::PhpIterator;
use php2rs_compatibility_tools::value::{Key, PhpArray, PhpString, Thrown, Value};

use crate::create::{self, Iter};
use crate::each_promise::{self, Concurrency, Config, EachPromise, each_fn};
use crate::exception::{self, Exception, Throws};
use crate::promise::Promise;
use crate::promise_interface::{
    PromiseInterface, PromiseRef, PromisorInterface, State, as_promise, callback, thunk,
};
use crate::task_queue::{self, TaskQueue, TaskQueueInterface};

/// The task queue of this thread.
pub type Queue = Arc<dyn TaskQueueInterface>;

thread_local! {
    static QUEUE: RefCell<Option<Queue>> = const { RefCell::new(None) };
}

/// `Utils::queue()`: the global task queue (one per thread here), made on
/// first use.
pub fn queue() -> Queue {
    QUEUE.with(|q| {
        q.borrow_mut()
            .get_or_insert_with(|| {
                let queue: Queue = Arc::new(TaskQueue::new(true));
                queue
            })
            .clone()
    })
}

/// `Utils::queue($assign)`: sets the task queue of this thread.
pub fn set_queue(assign: Queue) -> Queue {
    QUEUE.with(|q| *q.borrow_mut() = Some(assign.clone()));
    assign
}

/// `Utils::task($task)`: a promise for the result of `task`, run in the
/// task queue.
pub fn task(task: impl FnOnce() -> Throws<Value> + Send + 'static) -> PromiseRef {
    let queue = queue();
    let run = {
        let queue = queue.clone();
        thunk(move || queue.run())
    };
    let promise = Promise::new(Some(run), None);
    let p = promise.clone();
    let task = Mutex::new(Some(task));
    queue.add(task_queue::task(move || {
        let task = task.lock().ok().and_then(|mut t| t.take());
        if let Some(task) = task
            && p.get_state() == State::Pending
        {
            match task() {
                Ok(value) => {
                    if let Err(e) = p.resolve(value)
                        && p.get_state() == State::Pending
                    {
                        let _ = p.reject(e);
                    }
                }
                Err(e) => {
                    if p.get_state() == State::Pending {
                        let _ = p.reject(e);
                    }
                }
            }
        }
        Ok(())
    }));
    promise
}

fn state_entry(state: State) -> (Key, Value) {
    (Key::from("state"), Value::from(state.as_str()))
}

fn result_array(state: State, key: &str, value: Value) -> PhpArray {
    let mut array = PhpArray::new();
    let (k, v) = state_entry(state);
    array.insert(k, v);
    array.insert(key, value);
    array
}

/// `Utils::inspect($promise)`: `['state' => 'fulfilled', 'value' => ...]`
/// or `['state' => 'rejected', 'reason' => ...]`, waiting for the promise.
pub fn inspect(promise: &PromiseRef) -> PhpArray {
    let result: Arc<Mutex<Option<PhpArray>>> = Arc::new(Mutex::new(None));
    let get = {
        let result = Arc::clone(&result);
        move || result.lock().ok().and_then(|r| r.clone())
    };
    let inspection = {
        let fulfilled = Arc::clone(&result);
        let rejected = Arc::clone(&result);
        promise.then(
            Some(callback(move |value| {
                if let Ok(mut r) = fulfilled.lock() {
                    *r = Some(result_array(State::Fulfilled, "value", value));
                }
                Ok(Value::Null)
            })),
            Some(callback(move |reason| {
                if let Ok(mut r) = rejected.lock() {
                    *r = Some(result_array(State::Rejected, "reason", reason));
                }
                Ok(Value::Null)
            })),
        )
    };
    if let Err(e) = inspection.wait(false) {
        if let Some(settled) = get() {
            return settled;
        }
        if let Err(queue_error) = queue().run() {
            return result_array(State::Rejected, "reason", queue_error);
        }
        return get().unwrap_or_else(|| result_array(State::Rejected, "reason", e));
    }
    get().unwrap_or_else(|| {
        let mut array = PhpArray::new();
        let (k, v) = state_entry(promise.get_state());
        array.insert(k, v);
        array
    })
}

/// The pairs of an iterable of promises.
fn pairs(promises: &Value) -> Throws<Vec<(Value, Value)>> {
    let mut iter = create::iter_for(promises)?;
    let mut pairs = Vec::new();
    let from = exception::from_thrown;
    iter.rewind().map_err(from)?;
    while iter.valid().map_err(from)? {
        let value = iter.current().map_err(from)?;
        let key = iter.key().map_err(from)?;
        pairs.push((key, value));
        iter.next().map_err(from)?;
    }
    Ok(pairs)
}

/// A PHP array key from an iterator key.
pub fn array_key(key: &Value) -> Key {
    match key {
        Value::Int(i) => Key::from(*i),
        Value::String(s) => Key::from(s.clone()),
        Value::Bool(b) => Key::from(*b),
        #[expect(
            clippy::cast_possible_truncation,
            reason = "PHP truncates a float array key"
        )]
        Value::Float(f) => Key::from(*f as i64),
        _ => Key::from(PhpString::from("")),
    }
}

/// `Utils::inspectAll($promises)`.
pub fn inspect_all(promises: &Value) -> Throws<PhpArray> {
    let mut results = PhpArray::new();
    for (key, promise) in pairs(promises)? {
        let promise = create::promise_for(promise);
        results.insert(array_key(&key), Value::Array(inspect(&promise)));
    }
    Ok(results)
}

/// `Utils::unwrap($promises)`: waits on every promise and gives their
/// values; the first rejection throws.
pub fn unwrap(promises: &Value) -> Throws<PhpArray> {
    let mut results = PhpArray::new();
    for (key, promise) in pairs(promises)? {
        let value = match as_promise(&promise) {
            Some(promise) => promise.wait(true)?,
            None => {
                return Err(Exception::new(
                    "Error",
                    format!(
                        "Call to a member function wait() on {}",
                        type_name(&promise)
                    ),
                )
                .into_value());
            }
        };
        results.insert(array_key(&key), value);
    }
    Ok(results)
}

const fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
        Value::Resource(_) => "resource",
    }
}

type Results = Arc<Mutex<PhpArray>>;

fn results() -> Results {
    Arc::new(Mutex::new(PhpArray::new()))
}

fn take_sorted(results: &Results) -> PhpArray {
    let mut array = results
        .lock()
        .map_or_else(|_| PhpArray::new(), |r| r.clone());
    array.ksort();
    array
}

/// `Utils::all($promises, $recursive, $config)`: a promise fulfilled with
/// the values of all the promises (keys kept, sorted), rejected by the
/// first rejection.
pub fn all(
    promises: &Value,
    recursive: bool,
    concurrency: Option<Concurrency>,
) -> Throws<PromiseRef> {
    let results = results();
    let promise = {
        let fulfilled = Arc::clone(&results);
        let sorted = Arc::clone(&results);
        each_promise::of(
            promises,
            Some(each_fn(move |value, idx, _| {
                if let Ok(mut r) = fulfilled.lock() {
                    r.insert(array_key(&idx), value);
                }
                Ok(())
            })),
            Some(each_fn(|reason, _idx, aggregate| {
                if aggregate.get_state() == State::Pending {
                    aggregate.reject(reason)?;
                }
                Ok(())
            })),
            concurrency.clone(),
        )?
        .then(
            Some(callback(move |_| Ok(Value::Array(take_sorted(&sorted))))),
            None,
        )
    };
    if !recursive {
        return Ok(promise);
    }
    let promises = promises.clone();
    Ok(promise.then(
        Some(callback(move |results| {
            if should_recurse(&promises, &results)? {
                return Ok(all(&promises, true, concurrency.clone())?.to_value());
            }
            Ok(results)
        })),
        None,
    ))
}

/// `keyByPosition($promises)`: the items under their positions, so that
/// neither unsorted nor repeated keys change the order or the number of
/// the winners.
struct ByPosition {
    inner: Iter,
    position: i64,
}

impl PhpIterator for ByPosition {
    fn current(&mut self) -> Result<Value, Thrown> {
        self.inner.current()
    }

    fn key(&mut self) -> Result<Value, Thrown> {
        Ok(Value::Int(self.position))
    }

    fn next(&mut self) -> Result<(), Thrown> {
        self.position += 1;
        self.inner.next()
    }

    fn rewind(&mut self) -> Result<(), Thrown> {
        self.inner.rewind()
    }

    fn valid(&mut self) -> Result<bool, Thrown> {
        self.inner.valid()
    }
}

/// `Utils::some($count, $promises)`: a promise fulfilled with the first
/// `count` values (in the order of the input), rejected with an
/// `AggregateException` when too few fulfill.
pub fn some(count: usize, promises: &Value) -> Throws<PromiseRef> {
    let promises: Iter = match count {
        0 => create::iter_for(&Value::Array(PhpArray::new()))?,
        1 => create::iter_for(promises)?,
        _ => Box::new(ByPosition {
            inner: create::iter_for(promises)?,
            position: 0,
        }),
    };
    let results = results();
    let rejections: Results = Arc::new(Mutex::new(PhpArray::new()));
    let fulfilled = Arc::clone(&results);
    let rejected = Arc::clone(&rejections);
    let config = Config {
        concurrency: None,
        fulfilled: Some(each_fn(move |value, idx, p| {
            if p.get_state() != State::Pending {
                return Ok(());
            }
            let len = {
                let Ok(mut r) = fulfilled.lock() else {
                    return Ok(());
                };
                r.insert(array_key(&idx), value);
                r.len()
            };
            if len >= count {
                p.resolve(Value::Null)?;
            }
            Ok(())
        })),
        rejected: Some(each_fn(move |reason, _, _| {
            if let Ok(mut r) = rejected.lock() {
                let _ = r.push(reason);
            }
            Ok(())
        })),
    };
    let promise = EachPromise::with_key_first(promises, config).promise();
    Ok(promise.then(
        Some(callback(move |_| {
            let sorted = take_sorted(&results);
            if sorted.len() != count {
                let reasons = rejections
                    .lock()
                    .map_or_else(|_| PhpArray::new(), |r| r.clone());
                return Err(
                    Exception::aggregate("Not enough promises to fulfill count", reasons)
                        .into_value(),
                );
            }
            Ok(Value::Array(PhpArray::list(sorted.values().cloned())))
        })),
        None,
    ))
}

/// `Utils::any($promises)`: the first value to fulfill.
pub fn any(promises: &Value) -> Throws<PromiseRef> {
    Ok(some(1, promises)?.then(
        Some(callback(|values| match values {
            Value::Array(values) => Ok(values.values().next().cloned().unwrap_or_default()),
            other => Ok(other),
        })),
        None,
    ))
}

/// `Utils::settle($promises, $recursive, $config)`: a promise fulfilled
/// with the inspection of every promise once all are settled.
pub fn settle(
    promises: &Value,
    recursive: bool,
    concurrency: Option<Concurrency>,
) -> Throws<PromiseRef> {
    let results = results();
    let fulfilled = Arc::clone(&results);
    let rejected = Arc::clone(&results);
    let sorted = Arc::clone(&results);
    let promise = each_promise::of(
        promises,
        Some(each_fn(move |value, idx, _| {
            if let Ok(mut r) = fulfilled.lock() {
                r.insert(
                    array_key(&idx),
                    Value::Array(result_array(State::Fulfilled, "value", value)),
                );
            }
            Ok(())
        })),
        Some(each_fn(move |reason, idx, _| {
            if let Ok(mut r) = rejected.lock() {
                r.insert(
                    array_key(&idx),
                    Value::Array(result_array(State::Rejected, "reason", reason)),
                );
            }
            Ok(())
        })),
        concurrency.clone(),
    )?
    .then(
        Some(callback(move |_| Ok(Value::Array(take_sorted(&sorted))))),
        None,
    );
    if !recursive {
        return Ok(promise);
    }
    let promises = promises.clone();
    Ok(promise.then(
        Some(callback(move |results| {
            if should_recurse(&promises, &results)? {
                return Ok(settle(&promises, true, concurrency.clone())?.to_value());
            }
            Ok(results)
        })),
        None,
    ))
}

/// `shouldRecurse($promises, $results)`.
fn should_recurse(promises: &Value, results: &Value) -> Throws<bool> {
    // A consumed generator cannot be traversed again, so a recursive pass
    // has nothing further to observe.
    if let Value::Object(o) = promises
        && o.instance_of("Generator")
    {
        return Ok(false);
    }
    let Value::Array(results) = results else {
        return Ok(false);
    };
    for (key, promise) in pairs(promises)? {
        if !results.contains_key(&array_key(&key)) {
            return Ok(true);
        }
        if let Some(promise) = as_promise(&promise)
            && promise.get_state() == State::Pending
        {
            return Ok(true);
        }
    }
    Ok(false)
}
