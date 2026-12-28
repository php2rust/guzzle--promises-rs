//! Port of tests/EachPromiseTest.php.
//!
//! Upstream: guzzlehttp/promises tests/EachPromiseTest.php

use std::iter;
use std::sync::Arc;

use php2rs_compatibility_tools::value::iteration::Generator;
use php2rs_compatibility_tools::value::object::ArrayIterator;
use php2rs_compatibility_tools::value::{PhpArray, PhpObject, Thrown, Value};
use php2rs_guzzle_promises::{
    Concurrency, Config, EachFn, EachPromise, FulfilledPromise, Promise, PromiseInterface,
    PromiseRef, PromisorInterface, RejectedPromise, Throws, callback, each_fn, exception, state,
    utils,
};

use crate::support::{
    Shared, ToValueRef, assert_same, assert_throws, exc, int, invoke, list, message, s, same,
    store, thenable, waiting,
};

/// `createSelfResolvingPromise($value)`.
fn create_self_resolving_promise(value: Value) -> Arc<Promise> {
    waiting(move |p| p.resolve(value.clone()))
}

/// `function ($value) use (&$called) { $called[] = $value; }`.
fn push_each(called: &Shared<Vec<Value>>) -> EachFn {
    let called = called.clone();
    each_fn(move |value, _, _| {
        called.push(value);
        Ok(())
    })
}

/// `++$count` as an `EachPromise` callback.
fn count_each(count: &Shared<i64>) -> EachFn {
    let count = count.clone();
    each_fn(move |_, _, _| {
        count.update(|n| *n += 1);
        Ok(())
    })
}

fn config(
    concurrency: Option<Concurrency>,
    fulfilled: Option<EachFn>,
    rejected: Option<EachFn>,
) -> Config {
    Config {
        concurrency,
        fulfilled,
        rejected,
    }
}

fn each(iterable: &Value, config: Config) -> EachPromise {
    EachPromise::new(iterable, config).unwrap()
}

fn values(promises: &[Arc<Promise>]) -> Value {
    list(promises.iter().map(ToValueRef::to_value_ref))
}

/// A generator whose body runs `step` for each item: `step(n)` gives the
/// n-th yield (key and value), or `None` at the end of the body.
fn generator(
    mut step: impl FnMut(usize) -> Option<Result<(Value, Value), Thrown>> + Send + 'static,
) -> Value {
    let mut n = 0;
    Generator::object(iter::from_fn(move || {
        let item = step(n);
        n += 1;
        item
    }))
}

/// `yield $value` with the generator's own key.
fn auto(n: usize, value: Value) -> (Value, Value) {
    (int(i64::try_from(n).unwrap()), value)
}

fn range(from: i64, to: i64) -> Value {
    if from <= to {
        list((from..=to).map(int))
    } else {
        list((to..=from).rev().map(int))
    }
}

#[test]
fn testReturnsSameInstance() {
    let each = each(&list([]), config(Some(Concurrency::Limit(100)), None, None));
    assert!(same(&each.promise(), &each.promise()));
}

#[test]
fn testResolvesInCaseOfAnEmptyList() {
    let promises = list([]);
    let each = each(&promises, Config::default());
    let p = each.promise();
    assert_same(&Value::Null, &p.wait(true).unwrap());
    assert!(state::is_fulfilled(&*p));
}

#[test]
fn testResolvesInCaseOfAnEmptyListAndInvokesFulfilled() {
    let promises = list([]);
    let each = each(&promises, Config::default());
    let p = each.promise();
    let on_fulfilled_called = Shared::new(false);
    let on_rejected_called = Shared::new(false);
    let (f, r) = (on_fulfilled_called.clone(), on_rejected_called.clone());
    p.then(
        Some(callback(move |_| {
            f.set(true);
            Ok(Value::Null)
        })),
        Some(callback(move |_| {
            r.set(true);
            Ok(Value::Null)
        })),
    );
    assert_same(&Value::Null, &p.wait(true).unwrap());
    assert!(state::is_fulfilled(&*p));
    assert!(on_fulfilled_called.get());
    assert!(!on_rejected_called.get());
}

#[test]
fn testResolvesEmptyGeneratorWhenQueueRuns() {
    let iter = generator(|_| None);
    let each = each(&iter, Config::default());
    let p = each.promise();
    let called = Shared::new(false);
    let value = Shared::new(s("not called"));
    let (c, v) = (called.clone(), value.clone());
    p.then(
        Some(callback(move |result| {
            c.set(true);
            v.set(result);
            Ok(Value::Null)
        })),
        None,
    );

    assert!(state::is_pending(&*p));
    assert!(!called.get());

    utils::queue().run().unwrap();

    assert!(state::is_fulfilled(&*p));
    assert!(called.get());
    assert_same(&Value::Null, &value.get());
}

#[test]
fn testDoesNotResolveNonEmptyListWithNoDynamicConcurrencyWhenQueueRuns() {
    let each = each(
        &list([FulfilledPromise::new(s("a")).unwrap().to_value()]),
        config(Some(Concurrency::dynamic(|_count| Ok(0))), None, None),
    );
    let p = each.promise();

    utils::queue().run().unwrap();

    assert!(state::is_pending(&*p));
}

#[test]
fn testInvokesAllPromises() {
    let promises = [Promise::pending(), Promise::pending(), Promise::pending()];
    let called = Shared::default();
    let each = each(
        &values(&promises),
        config(None, Some(push_each(&called)), None),
    );
    let p = each.promise();
    promises[0].resolve(s("a")).unwrap();
    promises[1].resolve(s("c")).unwrap();
    promises[2].resolve(s("b")).unwrap();
    utils::queue().run().unwrap();
    assert_same(&list([s("a"), s("c"), s("b")]), &list(called.get()));
    assert!(state::is_fulfilled(&*p));
}

#[test]
fn testIsWaitable() {
    let a = create_self_resolving_promise(s("a"));
    let b = create_self_resolving_promise(s("b"));
    let called = Shared::default();
    let each = each(
        &values(&[a, b]),
        config(None, Some(push_each(&called)), None),
    );
    let p = each.promise();
    assert_same(&Value::Null, &p.wait(true).unwrap());
    assert!(state::is_fulfilled(&*p));
    assert_same(&list([s("a"), s("b")]), &list(called.get()));
}

#[test]
fn testCanResolveBeforeConsumingAll() {
    let called = Shared::new(0);
    let a = create_self_resolving_promise(s("a"));
    let b = waiting(|_| panic!("fail"));
    let c = called.clone();
    let each = each(
        &values(&[Arc::clone(&a), Arc::clone(&b)]),
        config(
            None,
            Some(each_fn(move |value, idx, aggregate| {
                assert_same(&idx, &int(0));
                assert_same(&s("a"), &value);
                aggregate.resolve(Value::Null)?;
                c.update(|n| *n += 1);
                Ok(())
            })),
            Some(each_fn(|reason, _, _| panic!("{}", message(&reason)))),
        ),
    );
    let p = each.promise();
    p.wait(true).unwrap();
    assert_same(&Value::Null, &p.wait(true).unwrap());
    assert_eq!(1, called.get());
    assert!(state::is_fulfilled(&*a));
    assert!(state::is_pending(&*b));
    // Resolving $b has no effect on the aggregate promise.
    b.resolve(s("foo")).unwrap();
    assert_eq!(1, called.get());
}

/// `new \ArrayIterator($pending)`.
fn array_iterator(pending: &[Arc<Promise>]) -> Value {
    Value::Object(Arc::new(ArrayIterator::new(PhpArray::list(
        pending.iter().map(ToValueRef::to_value_ref),
    ))) as Arc<dyn PhpObject>)
}

#[test]
fn testLimitsPendingPromises() {
    let pending = [
        Promise::pending(),
        Promise::pending(),
        Promise::pending(),
        Promise::pending(),
    ];
    let promises = array_iterator(&pending);
    let each = each(&promises, config(Some(Concurrency::Limit(2)), None, None));
    let p = each.promise();
    assert_eq!(Some(2), each.pending_count());
    pending[0].resolve(s("a")).unwrap();
    assert_eq!(Some(2), each.pending_count());
    assert!(each.iterator_valid());
    pending[1].resolve(s("b")).unwrap();
    utils::queue().run().unwrap();
    assert_eq!(Some(2), each.pending_count());
    assert!(each.iterator_valid());
    pending[2].resolve(s("c")).unwrap();
    utils::queue().run().unwrap();
    assert_eq!(Some(1), each.pending_count());
    assert!(state::is_pending(&*p));
    pending[3].resolve(s("d")).unwrap();
    utils::queue().run().unwrap();
    assert_eq!(None, each.pending_count());
    assert!(state::is_fulfilled(&*p));
    assert!(!each.iterator_valid());
}

#[test]
fn testDynamicallyLimitsPendingPromises() {
    let calls = Shared::default();
    let c = calls.clone();
    let pending_fn = Concurrency::dynamic(move |count| {
        c.push(int(i64::try_from(count).unwrap()));
        Ok(2)
    });
    let pending = [
        Promise::pending(),
        Promise::pending(),
        Promise::pending(),
        Promise::pending(),
    ];
    let promises = array_iterator(&pending);
    let each = each(&promises, config(Some(pending_fn), None, None));
    let p = each.promise();
    assert_eq!(Some(2), each.pending_count());
    pending[0].resolve(s("a")).unwrap();
    assert_eq!(Some(2), each.pending_count());
    assert!(each.iterator_valid());
    pending[1].resolve(s("b")).unwrap();
    assert_eq!(Some(2), each.pending_count());
    utils::queue().run().unwrap();
    assert!(each.iterator_valid());
    pending[2].resolve(s("c")).unwrap();
    utils::queue().run().unwrap();
    assert_eq!(Some(1), each.pending_count());
    assert!(state::is_pending(&*p));
    pending[3].resolve(s("d")).unwrap();
    utils::queue().run().unwrap();
    assert_eq!(None, each.pending_count());
    assert!(state::is_fulfilled(&*p));
    assert_same(&list([int(0), int(1), int(1), int(1)]), &list(calls.get()));
    assert!(!each.iterator_valid());
}

/// `PropertyHelper::get($each, ...)` is null for every reference.
#[track_caller]
fn assert_references_cleared(each: &EachPromise) {
    for name in [
        "onFulfilled",
        "onRejected",
        "iterable",
        "pending",
        "concurrency",
    ] {
        assert!(!each.property_is_set(name), "{name} is set");
    }
}

#[test]
fn testClearsReferencesWhenResolved() {
    let called = Shared::new(false);
    let c = called.clone();
    let a = waiting(move |a| {
        a.resolve(s("a"))?;
        c.set(true);
        Ok(())
    });
    let each = each(
        &values(&[a]),
        config(
            Some(Concurrency::dynamic(|_count| Ok(1))),
            Some(each_fn(|_, _, _| Ok(()))),
            Some(each_fn(|_, _, _| Ok(()))),
        ),
    );
    each.promise().wait(true).unwrap();
    assert_references_cleared(&each);
    assert!(called.get());
}

#[test]
fn testClearsReferencesWhenEmptyListResolvedByQueue() {
    let each = each(&list([]), Config::default());
    let p = each.promise();

    utils::queue().run().unwrap();

    assert!(state::is_fulfilled(&*p));
    assert_references_cleared(&each);
}

#[test]
fn testCanBeCancelled() {
    let called = Shared::new(false);
    let a = FulfilledPromise::new(s("a")).unwrap();
    let c = called.clone();
    let b = waiting(move |_| {
        c.set(true);
        Ok(())
    });
    let c = called.clone();
    let each = each(
        &list([a.to_value_ref(), b.to_value_ref()]),
        config(
            None,
            Some(each_fn(|_, _, aggregate| {
                aggregate.cancel().unwrap();
                Ok(())
            })),
            Some(each_fn(move |_, _, _| {
                c.set(true);
                Ok(())
            })),
        ),
    );
    let p = each.promise();
    p.wait(false).unwrap();
    assert!(state::is_fulfilled(&*a));
    assert!(state::is_pending(&*b));
    assert!(state::is_rejected(&*p));
    assert!(!called.get());
}

#[test]
fn testDoesNotBlowStackWithFulfilledPromises() {
    let pending = list((0..100).map(|i| FulfilledPromise::new(int(i)).unwrap().to_value()));
    let values = Shared::default();
    let each = each(&pending, config(None, Some(push_each(&values)), None));
    let called = Shared::new(false);
    let c = called.clone();
    each.promise().then(
        Some(callback(move |_| {
            c.set(true);
            Ok(Value::Null)
        })),
        None,
    );
    assert!(!called.get());
    utils::queue().run().unwrap();
    assert!(called.get());
    assert_same(&range(0, 99), &list(values.get()));
}

#[test]
fn testDoesNotBlowStackWithRejectedPromises() {
    let pending = list((0..100).map(|i| RejectedPromise::new(int(i)).unwrap().to_value()));
    let values = Shared::default();
    let each = each(&pending, config(None, None, Some(push_each(&values))));
    let called = Shared::new(false);
    let c = called.clone();
    each.promise().then(
        Some(callback(move |_| {
            c.set(true);
            Ok(Value::Null)
        })),
        Some(callback(|_| panic!("Should not have rejected."))),
    );
    assert!(!called.get());
    utils::queue().run().unwrap();
    assert!(called.get());
    assert_same(&range(0, 99), &list(values.get()));
}

#[test]
fn testReturnsPromiseForWhatever() {
    let called = Shared::default();
    let arr = list([s("a"), s("b")]);
    let each = each(&arr, config(None, Some(push_each(&called)), None));
    let p = each.promise();
    assert_same(&Value::Null, &p.wait(true).unwrap());
    assert_same(&list([s("a"), s("b")]), &list(called.get()));
}

#[test]
fn testRejectsAggregateWhenNextThrows() {
    let iter = generator(|n| match n {
        0 => Some(Ok(auto(n, s("a")))),
        1 => Some(Err(Thrown::new("Exception", "Failure", 0))),
        _ => None,
    });
    let each = each(&iter, Config::default());
    let p = each.promise();
    let e = Shared::new(Value::Null);
    p.then(None, Some(store(&e)));
    utils::queue().run().unwrap();
    let e = e.get();
    assert!(exception::instance_of(&e, "Exception"));
    assert_eq!("Failure", message(&e));
}

/// `while ($value = array_pop($values)) { yield $value; }`.
fn pop_while_truthy(values: &Shared<Vec<Value>>) -> Value {
    let values = values.clone();
    let mut yielded = 0;
    generator(move |_| {
        let mut popped = None;
        values.update(|v| popped = v.pop());
        let value = popped.filter(Value::is_truthy)?;
        let item = Some(Ok(auto(yielded, value)));
        yielded += 1;
        item
    })
}

#[test]
fn testDoesNotCallNextOnIteratorUntilNeededWhenWaiting() {
    let results = Shared::default();
    let values = Shared::new(vec![int(10)]);
    let remaining = Shared::new(9_i64);
    let iter = pop_while_truthy(&values);
    let (res, vals) = (results.clone(), values);
    let each = each(
        &iter,
        config(
            Some(Concurrency::Limit(1)),
            Some(each_fn(move |r, _, _| {
                res.push(r);
                let left = remaining.get();
                if left > 0 {
                    vals.push(int(left));
                    remaining.set(left - 1);
                }
                Ok(())
            })),
            None,
        ),
    );
    each.promise().wait(true).unwrap();
    assert_same(&range(10, 1), &list(results.get()));
}

#[test]
fn testDoesNotCallNextOnIteratorUntilNeededWhenAsync() {
    let first_promise = Promise::pending();
    let pending: Shared<Vec<Arc<Promise>>> = Shared::new(vec![Arc::clone(&first_promise)]);
    let values = Shared::new(vec![first_promise.to_value_ref()]);
    let results = Shared::default();
    let remaining = Shared::new(9_i64);
    let iter = pop_while_truthy(&values);
    let (res, vals, pend) = (results.clone(), values, pending.clone());
    let each = each(
        &iter,
        config(
            Some(Concurrency::Limit(1)),
            Some(each_fn(move |r, _, _| {
                res.push(r);
                let left = remaining.get();
                remaining.set(left - 1);
                if left > 0 {
                    let p = Promise::pending();
                    vals.push(p.to_value_ref());
                    pend.update(|v| v.push(p));
                }
                Ok(())
            })),
            None,
        ),
    );
    let mut i = 0;
    each.promise();
    loop {
        let mut promise = None;
        pending.update(|v| promise = v.pop());
        let Some(promise) = promise else { break };
        promise.resolve(int(i)).unwrap();
        i += 1;
        utils::queue().run().unwrap();
    }
    assert_same(&range(0, 9), &list(results.get()));
}

#[test]
fn testMutexPreventsGeneratorRecursion() {
    let results = Shared::default();
    let promises: Vec<Arc<Promise>> = (0..20)
        .map(|i| create_self_resolving_promise(int(i)))
        .collect();
    let pending = Shared::new(promises.clone());

    let iter = generator(move |n| {
        let promise = promises.get(n)?;
        // Resolve a promises, which will trigger the then() function,
        // which would cause the EachPromise to try to add more
        // promises to the queue. Without a lock, this would trigger
        // a "Cannot resume an already running generator" fatal error.
        let mut popped = None;
        pending.update(|v| popped = v.pop());
        if let Some(p) = popped
            && let Err(e) = p.wait(true)
        {
            return Some(Err(Thrown::new("Exception", message(&e), 0)));
        }
        Some(Ok(auto(n, promise.to_value_ref())))
    });

    let each = each(
        &iter,
        config(Some(Concurrency::Limit(5)), Some(push_each(&results)), None),
    );

    each.promise().wait(true).unwrap();
    assert_eq!(20, results.get().len());
}

#[test]
fn testIteratorWithSameKey() {
    let iter = generator(|n| {
        let (key, value) = match n {
            0 => (s("foo"), 1),
            1 => (s("foo"), 2),
            2 => (int(1), 3),
            3 => (int(1), 4),
            _ => return None,
        };
        Some(Ok((
            key,
            create_self_resolving_promise(int(value)).to_value_ref(),
        )))
    });
    let called = Shared::new(0);
    let c = called.clone();
    let each = each(
        &iter,
        config(
            None,
            Some(each_fn(move |value, idx, _| {
                c.update(|n| *n += 1);
                if matches!(value, Value::Int(v) if v < 3) {
                    assert_same(&s("foo"), &idx);
                } else {
                    assert_same(&int(1), &idx);
                }
                Ok(())
            })),
            None,
        ),
    );
    each.promise().wait(true).unwrap();
    assert_eq!(4, called.get());
}

#[test]
fn testIsWaitableWhenLimited() {
    let promises = [
        create_self_resolving_promise(s("a")),
        create_self_resolving_promise(s("c")),
        create_self_resolving_promise(s("b")),
        create_self_resolving_promise(s("d")),
    ];
    let called = Shared::default();
    let each = each(
        &values(&promises),
        config(Some(Concurrency::Limit(2)), Some(push_each(&called)), None),
    );
    let p = each.promise();
    assert_same(&Value::Null, &p.wait(true).unwrap());
    assert_same(&list([s("a"), s("c"), s("b"), s("d")]), &list(called.get()));
    assert!(state::is_fulfilled(&*p));
}

/// The generator of the two "steps run while the iterator is locked"
/// tests: it yields `a`, `b` and `c`, runs the queue, yields a rejected
/// promise and runs the queue again.
fn locked_steps(a: &Arc<Promise>, b: &Arc<Promise>, c: &Arc<Promise>) -> Value {
    let (a, b, c) = (a.to_value_ref(), b.to_value_ref(), c.to_value_ref());
    generator(move |n| match n {
        0 => Some(Ok(auto(0, a.clone()))),
        1 => Some(Ok(auto(1, b.clone()))),
        2 => Some(Ok(auto(2, c.clone()))),
        3 => {
            utils::queue().run().unwrap();
            Some(Ok(auto(
                3,
                RejectedPromise::new(s("failed to sign"))
                    .unwrap()
                    .to_value(),
            )))
        }
        4 => {
            utils::queue().run().unwrap();
            None
        }
        _ => None,
    })
}

#[test]
fn testWaitSettlesAggregateWhenStepsRunWhileIteratorIsLocked() {
    // A targeted wait that settles a whole batch of transfers at once.
    let batch: Shared<Vec<Arc<Promise>>> = Shared::default();
    let settle_batch = || {
        let batch = batch.clone();
        waiting(move |_| {
            for promise in batch.get() {
                promise.resolve(s("done"))?;
            }
            utils::queue().run()
        })
    };
    let a = settle_batch();
    let b = settle_batch();
    let c = settle_batch();
    batch.set(vec![Arc::clone(&a), Arc::clone(&b), Arc::clone(&c)]);

    // The drains run inside next(), so steps run while the iterator
    // mutex is held.
    let iterator = locked_steps(&a, &b, &c);

    let fulfilled = Shared::new(0);
    let rejected = Shared::new(0);
    let each = each(
        &iterator,
        config(
            Some(Concurrency::Limit(3)),
            Some(count_each(&fulfilled)),
            Some(count_each(&rejected)),
        ),
    );

    let aggregate = each.promise();
    assert_same(&Value::Null, &aggregate.wait(true).unwrap());
    assert!(state::is_fulfilled(&*aggregate));
    assert_eq!(3, fulfilled.get());
    assert_eq!(1, rejected.get());
}

#[test]
fn testQueueRunSettlesAggregateWhenStepsRunWhileIteratorIsLocked() {
    let a = Promise::pending();
    let b = Promise::pending();
    let c = Promise::pending();

    let iterator = locked_steps(&a, &b, &c);

    let fulfilled = Shared::new(0);
    let rejected = Shared::new(0);
    let each = each(
        &iterator,
        config(
            Some(Concurrency::Limit(3)),
            Some(count_each(&fulfilled)),
            Some(count_each(&rejected)),
        ),
    );

    let aggregate = each.promise();
    a.resolve(s("a")).unwrap();
    b.resolve(s("b")).unwrap();
    c.resolve(s("c")).unwrap();
    utils::queue().run().unwrap();

    assert!(state::is_fulfilled(&*aggregate));
    assert_eq!(3, fulfilled.get());
    assert_eq!(1, rejected.get());
}

#[test]
fn testWaitRefillsAWindowReopenedByCallableConcurrency() {
    let calls = Shared::new(0);
    let fulfilled = Shared::default();
    let c = calls;
    let each = each(
        &values(&[
            create_self_resolving_promise(s("a")),
            create_self_resolving_promise(s("b")),
        ]),
        config(
            // Closed at promise() time, reopens when asked again.
            Some(Concurrency::dynamic(move |_| {
                c.update(|n| *n += 1);
                Ok(if c.get() > 1 { 2 } else { 0 })
            })),
            Some(push_each(&fulfilled)),
            None,
        ),
    );

    let aggregate = each.promise();
    assert_same(&Value::Null, &aggregate.wait(true).unwrap());
    assert!(state::is_fulfilled(&*aggregate));
    assert_same(&list([s("a"), s("b")]), &list(fulfilled.get()));
}

#[test]
fn testDoesNotWaitAChildAdmittedBeforeTheIteratorThrows() {
    let calls = Shared::new(0);
    let waited = Shared::new(false);
    let w = waited.clone();
    let child = waiting(move |_| {
        w.set(true);
        Ok(())
    });

    let child_value = child.to_value_ref();
    let iterator = generator(move |n| match n {
        0 => Some(Ok(auto(0, child_value.clone()))),
        1 => Some(Err(Thrown::new(
            "OutOfBoundsException",
            "iterator failed",
            0,
        ))),
        _ => None,
    });

    let c = calls;
    let each = each(
        &iterator,
        config(
            Some(Concurrency::dynamic(move |_| {
                c.update(|n| *n += 1);
                Ok(if c.get() > 1 { 2 } else { 0 })
            })),
            None,
            None,
        ),
    );

    let aggregate = each.promise();

    let e = assert_throws(aggregate.wait(true), "OutOfBoundsException", "");
    assert_eq!("iterator failed", message(&e));

    assert!(!waited.get());
}

#[test]
fn testAdmitsNothingAfterTheConcurrencyCallableSettlesTheAggregate() {
    let produced = Shared::new(0);
    let aggregate: Shared<Option<PromiseRef>> = Shared::default();

    let p = produced.clone();
    let iterator = generator(move |n| {
        p.update(|n| *n += 1);
        Some(Ok(auto(
            n,
            FulfilledPromise::new(s("item")).unwrap().to_value(),
        )))
    });

    let a = aggregate.clone();
    let each = each(
        &iterator,
        config(
            Some(Concurrency::dynamic(move |_| {
                if let Some(aggregate) = a.get() {
                    aggregate.resolve(s("short-circuit"))?;
                    return Ok(5);
                }
                Ok(0)
            })),
            None,
            None,
        ),
    );

    aggregate.set(Some(each.promise()));

    assert_same(
        &s("short-circuit"),
        &aggregate.get().unwrap().wait(true).unwrap(),
    );
    assert_eq!(1, produced.get());
}

/// A callback that throws a `RuntimeException`.
fn fail_with(error: &Value) -> EachFn {
    let error = error.clone();
    each_fn(move |_, _, _| Err(error.clone()))
}

/// The reason that `$aggregate->otherwise()` sees when the queue runs.
fn observed_reason(aggregate: &PromiseRef) -> Value {
    let observed = Shared::new(Value::Null);
    aggregate.otherwise(store(&observed));
    utils::queue().run().unwrap();
    observed.get()
}

/// What `$aggregate->wait()` throws: a `RuntimeException`'s message.
fn wait_message(each: &EachPromise) -> String {
    let e = assert_throws(each.promise().wait(true), "RuntimeException", "");
    message(&e)
}

#[test]
fn testShrinkingWindowDoesNotSkipTheNextItem() {
    let limit = Shared::new(2);
    let seen = Shared::default();
    let (current, shrink, called) = (limit.clone(), limit, seen.clone());
    let each = each(
        &list([int(1), int(2), int(3)]),
        config(
            Some(Concurrency::dynamic(move |_| Ok(current.get()))),
            Some(each_fn(move |value, _, _| {
                called.push(value);
                shrink.set(1);
                Ok(())
            })),
            None,
        ),
    );

    each.promise().wait(true).unwrap();
    assert_same(&list([int(1), int(2), int(3)]), &list(seen.get()));
}

#[test]
fn testQueuedCallbackFailureRejectsTheAggregate() {
    // callbackFailureProvider: fulfilled, rejected.
    let rejected = RejectedPromise::new(s("failed")).unwrap().to_value();
    for first in [int(1), rejected] {
        let error = exc("RuntimeException", "callback failed");
        let aggregate = each(
            &list([first]),
            config(None, Some(fail_with(&error)), Some(fail_with(&error))),
        )
        .promise();
        assert_same(&error, &observed_reason(&aggregate));
    }
}

/// `throw new \RuntimeException('failed for '.$value)`.
fn fail_for_value() -> EachFn {
    each_fn(|value, _, _| {
        let Value::String(value) = value else {
            panic!("a string value");
        };
        let text = format!("failed for {}", value.to_string_lossy());
        Err(exc("RuntimeException", &text))
    })
}

#[test]
fn testWaitThrowsTheFirstCallbackFailure() {
    // The callback for b is queued first: a only settles when waited on.
    let a = create_self_resolving_promise(s("a"));
    let each = each(
        &list([a.to_value_ref(), s("b")]),
        config(None, Some(fail_for_value()), None),
    );

    assert_eq!("failed for b", wait_message(&each));
}

#[test]
fn testWaitThrowsTheCallbackFailureWhenAThenableRunsTheQueue() {
    let thenable = thenable(|on_fulfilled, _| {
        utils::queue().run().unwrap();
        invoke(&on_fulfilled, s("b"));
        Ok(())
    });
    let calls = Shared::new(0);
    let each = each(
        &list([s("a"), thenable]),
        config(
            Some(Concurrency::dynamic(move |_| {
                calls.update(|n| *n += 1);
                Ok(if calls.get() > 1 { 2 } else { 0 })
            })),
            Some(fail_for_value()),
            None,
        ),
    );

    assert_eq!("failed for a", wait_message(&each));
}

#[test]
fn testWaitThrowsACallbackFailureThatFollowsFulfilment() {
    let each = each(
        &list([int(1)]),
        config(
            None,
            Some(each_fn(|_, _, aggregate| {
                aggregate.resolve(Value::Null)?;
                Err(exc("RuntimeException", "callback failed"))
            })),
            None,
        ),
    );

    assert_eq!("callback failed", wait_message(&each));
}

#[test]
fn testRefillFailureReachesTheAggregateWhenTheQueueRuns() {
    let error = exc("RuntimeException", "concurrency failed");
    let calls = Shared::new(0);
    let thrown = error.clone();
    let aggregate = each(
        &list([int(1), int(2)]),
        config(
            Some(Concurrency::dynamic(move |_| {
                calls.update(|n| *n += 1);
                if calls.get() == 2 {
                    return Err(thrown.clone());
                }
                Ok(1)
            })),
            None,
            None,
        ),
    )
    .promise();

    assert_same(&error, &observed_reason(&aggregate));
}

/// `new EachPromise([1], ['concurrency' => ...])` whose callable gets the
/// promise itself and the number of the call.
fn each_with_itself(
    concurrency: impl Fn(&PromiseRef, i64) -> Throws<i64> + Send + Sync + 'static,
) -> Arc<EachPromise> {
    let this: Shared<Option<Arc<EachPromise>>> = Shared::default();
    let calls = Shared::new(0);
    let inner = this.clone();
    let each = Arc::new(each(
        &list([int(1)]),
        config(
            Some(Concurrency::dynamic(move |_| {
                calls.update(|n| *n += 1);
                concurrency(&inner.get().unwrap().promise(), calls.get())
            })),
            None,
            None,
        ),
    ));
    this.set(Some(Arc::clone(&each)));
    each
}

#[test]
fn testRefillFailureAfterRejectionKeepsTheFirstReason() {
    let each = each_with_itself(|promise, _| {
        promise.reject(exc("RuntimeException", "first"))?;
        Err(exc("RuntimeException", "second"))
    });

    assert_eq!("first", wait_message(&each));
}

#[test]
fn testWaitThrowsARefillFailureThatFollowsFulfilment() {
    let each = each_with_itself(|promise, call| {
        if call == 1 {
            return Ok(0);
        }
        promise.resolve(Value::Null)?;
        Err(exc("RuntimeException", "concurrency failed"))
    });

    assert_eq!("concurrency failed", wait_message(&each));
}

#[test]
fn testIteratorFailureAfterEarlySettlementKeepsTheResult() {
    let iterator = generator(|n| match n {
        0 => Some(Ok(auto(0, int(1)))),
        1 => {
            utils::queue().run().unwrap();
            Some(Err(Thrown::new("RuntimeException", "late failure", 0)))
        }
        _ => None,
    });

    let each = each(
        &iterator,
        config(
            None,
            Some(each_fn(|_, _, aggregate| aggregate.resolve(s("done")))),
            None,
        ),
    );

    assert_same(&s("done"), &each.promise().wait(true).unwrap());
}

#[test]
fn testKeepsTheResultWhenSettledWhileTheIteratorAdvances() {
    let in_flight = Promise::pending();
    let iterator = generator(move |n| match n {
        0 => Some(Ok(auto(
            0,
            FulfilledPromise::new(s("a")).unwrap().to_value(),
        ))),
        1 => Some(Ok(auto(1, in_flight.to_value_ref()))),
        2 => {
            in_flight.resolve(s("b")).unwrap();
            utils::queue().run().unwrap();
            Some(Ok(auto(2, s("c"))))
        }
        _ => None,
    });

    let each = each(
        &iterator,
        config(
            Some(Concurrency::Limit(2)),
            Some(each_fn(|value, _, aggregate| {
                if value.identical(&s("b")) {
                    aggregate.resolve(s("done"))?;
                }
                Ok(())
            })),
            None,
        ),
    );

    assert_same(&s("done"), &each.promise().wait(true).unwrap());
}

#[test]
fn testAdmitsNothingAfterTheAggregateSettlesWhileTheIteratorAdvances() {
    let produced = Shared::default();
    let pending = Promise::pending();

    let yielded = produced.clone();
    let iterator = generator(move |n| {
        if n > 0 {
            utils::queue().run().unwrap();
        }
        let value = s(["a", "b", "c", "d"].get(n)?);
        yielded.push(value.clone());
        Some(Ok(auto(n, value)))
    });

    let result = pending.to_value_ref();
    let each = each(
        &iterator,
        config(
            None,
            Some(each_fn(move |_, _, aggregate| {
                aggregate.resolve(result.clone())
            })),
            None,
        ),
    );

    let aggregate = each.promise();
    pending.resolve(s("done")).unwrap();

    assert_same(&s("done"), &aggregate.wait(true).unwrap());
    assert_same(&list([s("a"), s("b")]), &list(produced.get()));
}
