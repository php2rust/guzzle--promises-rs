//! Port of tests/UtilsTest.php.
//!
//! Upstream: guzzlehttp/promises tests/UtilsTest.php

use std::iter;
use std::sync::Arc;

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::iteration::Generator;
use php2rs_compatibility_tools::value::object::ArrayIterator;
use php2rs_compatibility_tools::value::{PhpArray, PhpObject, Value};
use php2rs_guzzle_promises::exception::{
    AGGREGATE_EXCEPTION, CANCELLATION_EXCEPTION, REJECTION_EXCEPTION,
};
use php2rs_guzzle_promises::{
    Concurrency, Coroutine, Exception, FulfilledPromise, Promise, PromiseInterface, PromiseRef,
    RejectedPromise, State, Throws, callback, exception, state, utils,
};

use crate::support::{
    Shared, ToValueRef, assert_same, assert_throws, assoc, concat, exc, field, int, invoke, list,
    message, r, reason, s, store, thenable, waiting,
};

/// `['state' => $state, $key => $value]`.
fn ins(state: &str, key: &str, value: Value) -> Value {
    assoc(&[("state", s(state)), (key, value)])
}

fn fulfilled(value: Value) -> Value {
    FulfilledPromise::new(value).unwrap().to_value()
}

fn rejected(reason: Value) -> Value {
    RejectedPromise::new(reason).unwrap().to_value()
}

/// `new \ArrayIterator()`.
fn array_iterator() -> Arc<ArrayIterator> {
    Arc::new(ArrayIterator::new(PhpArray::new()))
}

/// `$promises[$key] = $value`.
fn set(promises: &ArrayIterator, key: &str, value: Value) {
    promises.offset_set(Some(&s(key)), value).unwrap().unwrap();
}

fn object(promises: &Arc<ArrayIterator>) -> Value {
    Value::Object(Arc::clone(promises) as Arc<dyn PhpObject>)
}

/// A generator that makes a pending promise for each key when it reaches
/// it, counting them in `created` and keeping them in `promises`.
fn lazy_promises(
    keys: &'static [&'static str],
    created: &Shared<i64>,
    promises: &Shared<Vec<Arc<Promise>>>,
) -> Value {
    let (created, promises) = (created.clone(), promises.clone());
    Generator::object(keys.iter().map(move |key| {
        created.update(|n| *n += 1);
        let promise = Promise::pending();
        promises.update(|p| p.push(Arc::clone(&promise)));
        Ok((s(key), promise.to_value_ref()))
    }))
}

fn co(coroutine: Arc<Coroutine>) -> PromiseRef {
    coroutine
}

/// `$value instanceof $class`.
fn instance_of(value: &Value, class: &str) -> bool {
    exception::instance_of(value, class)
}

/// `assertContains($needle, $array)`.
fn contains(array: &Value, needle: &Value) -> bool {
    match array {
        Value::Array(a) => a.values().any(|v| v.identical(needle)),
        _ => false,
    }
}

/// `$e->getPrevious()`.
fn previous(value: &Value) -> Value {
    exception::as_exception(value)
        .and_then(Exception::get_previous)
        .cloned()
        .unwrap_or_default()
}

#[test]
fn testWaitsOnAllPromisesIntoArray() {
    let e = exc("Exception", "");
    let a = waiting(|a| a.resolve(s("a")));
    let b = waiting(|b| b.reject(s("b")));
    let inner = e.clone();
    let c = waiting(move |c| c.reject(inner.clone()));
    let results = utils::inspect_all(&list([
        a.to_value_ref(),
        b.to_value_ref(),
        c.to_value_ref(),
    ]))
    .unwrap();
    assert_same(
        &list([
            ins("fulfilled", "value", s("a")),
            ins("rejected", "reason", s("b")),
            ins("rejected", "reason", e),
        ]),
        &Value::Array(results),
    );
}

#[test]
fn testUnwrapsPromisesWithNoDefaultAndFailure() {
    let promises = list([fulfilled(s("a")), Promise::pending().to_value_ref()]);
    assert_throws(utils::unwrap(&promises), REJECTION_EXCEPTION, "");
}

#[test]
fn testUnwrapsPromisesWithNoDefault() {
    let promises = list([fulfilled(s("a"))]);
    assert_same(
        &list([s("a")]),
        &Value::Array(utils::unwrap(&promises).unwrap()),
    );
}

#[test]
fn testUnwrapsPromisesWithKeys() {
    let promises = assoc(&[("foo", fulfilled(s("a"))), ("bar", fulfilled(s("b")))]);
    assert_same(
        &assoc(&[("foo", s("a")), ("bar", s("b"))]),
        &Value::Array(utils::unwrap(&promises).unwrap()),
    );
}

#[test]
fn testAllAggregatesSortedArray() {
    let a = Promise::pending();
    let b = Promise::pending();
    let c = Promise::pending();
    let d = utils::all(
        &list([a.to_value_ref(), b.to_value_ref(), c.to_value_ref()]),
        false,
        None,
    )
    .unwrap();
    b.resolve(s("b")).unwrap();
    a.resolve(s("a")).unwrap();
    c.resolve(s("c")).unwrap();
    let result = Shared::new(Value::Null);
    d.then(Some(store(&result)), Some(store(&result)));
    utils::queue().run().unwrap();
    assert_same(&list([s("a"), s("b"), s("c")]), &result.get());
}

/// `$promises['b']`: a promise whose wait function resolves it with 'b'
/// and adds `$promises['c']`, counting its calls.
fn adds_c(promises: &Arc<ArrayIterator>, counter: &Shared<i64>) -> Value {
    let (promises, counter) = (Arc::clone(promises), counter.clone());
    waiting(move |promise| {
        counter.update(|n| *n += 1); // Make sure the wait function is called only once
        promise.resolve(s("b"))?;
        set(
            &promises,
            "c",
            waiting(|sub_promise| sub_promise.resolve(s("c"))).to_value_ref(),
        );
        Ok(())
    })
    .to_value_ref()
}

#[test]
fn testPromisesDynamicallyAddedToStack() {
    let promises = array_iterator();
    let counter = Shared::new(0);
    set(&promises, "a", fulfilled(s("a")));
    set(&promises, "b", adds_c(&promises, &counter));
    let result = utils::all(&object(&promises), true, None)
        .unwrap()
        .wait(true)
        .unwrap();
    let Value::Array(result) = result else {
        panic!("not an array");
    };
    assert_eq!(3, promises.storage().len());
    assert_eq!(3, result.len());
    assert_same(&field(&result, "c"), &s("c"));
    assert_eq!(1, counter.get());
}

#[test]
fn testAllRecursivelyHandlesRawValues() {
    let promises = Arc::new(ArrayIterator::new(match assoc(&[("a", int(1))]) {
        Value::Array(a) => a,
        _ => unreachable!(),
    }));
    let result = utils::all(&object(&promises), true, None)
        .unwrap()
        .wait(true)
        .unwrap();
    assert_same(&assoc(&[("a", int(1))]), &result);
}

#[test]
fn testAllRecursivelyHandlesGeneratorInput() {
    let generator = Generator::object(
        [("a", fulfilled(int(1))), ("b", int(2))]
            .into_iter()
            .map(|(k, v)| Ok((s(k), v))),
    );
    let result = utils::all(&generator, true, None)
        .unwrap()
        .wait(true)
        .unwrap();
    assert_same(&assoc(&[("a", int(1)), ("b", int(2))]), &result);
}

/// `$promises['a']`: a promise whose wait function resolves it with 'a'
/// and sets `$promises['b']` to `b()`.
fn adds_b(promises: &Arc<ArrayIterator>, b: impl Fn() -> Value + Send + Sync + 'static) -> Value {
    let promises = Arc::clone(promises);
    waiting(move |promise| {
        promise.resolve(s("a"))?;
        set(&promises, "b", b());
        Ok(())
    })
    .to_value_ref()
}

#[test]
fn testAllRecursivelyIncludesDynamicallyAddedFulfilledPromise() {
    let promises = array_iterator();
    set(&promises, "a", adds_b(&promises, || fulfilled(s("b"))));
    let result = utils::all(&object(&promises), true, None)
        .unwrap()
        .wait(true)
        .unwrap();
    assert_same(&assoc(&[("a", s("a")), ("b", s("b"))]), &result);
}

#[test]
fn testAllRecursivelyIncludesDynamicallyAddedRawValue() {
    let promises = array_iterator();
    set(&promises, "a", adds_b(&promises, || s("b")));
    let result = utils::all(&object(&promises), true, None)
        .unwrap()
        .wait(true)
        .unwrap();
    assert_same(&assoc(&[("a", s("a")), ("b", s("b"))]), &result);
}

#[test]
fn testAllRecursivelyRejectsDynamicallyAddedRejectedPromise() {
    let promises = array_iterator();
    set(&promises, "a", adds_b(&promises, || rejected(s("bad"))));
    assert_throws(
        utils::all(&object(&promises), true, None)
            .unwrap()
            .wait(true),
        REJECTION_EXCEPTION,
        "bad",
    );
}

#[test]
fn testAllLimitsConcurrencyForLazyIterable() {
    let created = Shared::new(0);
    let promises = Shared::default();
    let iterable = lazy_promises(&["a", "b", "c", "d"], &created, &promises);

    let aggregate = utils::all(&iterable, false, Some(Concurrency::Limit(2))).unwrap();

    assert_eq!(2, created.get());

    promises.get()[0].resolve(s("A")).unwrap();
    utils::queue().run().unwrap();

    assert_eq!(3, created.get());

    promises.get()[1].resolve(s("B")).unwrap();
    utils::queue().run().unwrap();

    assert_eq!(4, created.get());

    promises.get()[2].resolve(s("C")).unwrap();
    promises.get()[3].resolve(s("D")).unwrap();

    assert_same(
        &assoc(&[("a", s("A")), ("b", s("B")), ("c", s("C")), ("d", s("D"))]),
        &aggregate.wait(true).unwrap(),
    );
}

#[test]
fn testAllRejectsWithConcurrencyConfig() {
    let created = Shared::new(0);
    let promises = Shared::default();
    let result = Shared::new(Value::Null);
    let iterable = lazy_promises(&["a", "b"], &created, &promises);

    let aggregate = utils::all(&iterable, false, Some(Concurrency::Limit(1))).unwrap();

    assert_eq!(1, created.get());

    promises.get()[0].reject(s("fail")).unwrap();
    utils::queue().run().unwrap();

    aggregate.then(None, Some(store(&result)));
    utils::queue().run().unwrap();

    assert_same(&s("fail"), &result.get());
    assert_eq!(1, created.get());
}

#[test]
fn testAllAcceptsCallableConcurrencyConfig() {
    let pending_counts = Shared::default();
    let promises = [Promise::pending(), Promise::pending()];

    let counts = pending_counts.clone();
    let aggregate = utils::all(
        &list([promises[0].to_value_ref(), promises[1].to_value_ref()]),
        false,
        Some(Concurrency::dynamic(move |pending_count| {
            counts.push(int(i64::try_from(pending_count).unwrap()));
            Ok(1)
        })),
    )
    .unwrap();

    promises[0].resolve(s("a")).unwrap();
    utils::queue().run().unwrap();

    promises[1].resolve(s("b")).unwrap();

    assert_same(&list([s("a"), s("b")]), &aggregate.wait(true).unwrap());
    assert_same(&list([int(0), int(0)]), &list(pending_counts.get()));
}

#[test]
fn testAllIgnoresCallbackConfigKeys() {
    // `Utils::all()` takes no `fulfilled` or `rejected` option here: the
    // config holds only the concurrency, so there is nothing to ignore.
    let result = utils::all(&list([fulfilled(s("a"))]), false, None)
        .unwrap()
        .wait(true)
        .unwrap();
    assert_same(&list([s("a")]), &result);
}

#[test]
fn testPromisesDynamicallyAddedToStackWithConcurrencyConfig() {
    let promises = array_iterator();
    let counter = Shared::new(0);
    set(&promises, "a", fulfilled(s("a")));
    set(&promises, "b", adds_c(&promises, &counter));

    let result = utils::all(&object(&promises), true, Some(Concurrency::Limit(1)))
        .unwrap()
        .wait(true)
        .unwrap();
    let Value::Array(result) = result else {
        panic!("not an array");
    };

    assert_eq!(3, promises.storage().len());
    assert_eq!(3, result.len());
    assert_same(&field(&result, "c"), &s("c"));
    assert_eq!(1, counter.get());
}

#[test]
fn testAllThrowsWhenAnyRejected() {
    let a = Promise::pending();
    let b = Promise::pending();
    let c = Promise::pending();
    let d = utils::all(
        &list([a.to_value_ref(), b.to_value_ref(), c.to_value_ref()]),
        false,
        None,
    )
    .unwrap();
    b.resolve(s("b")).unwrap();
    a.reject(s("fail")).unwrap();
    c.resolve(s("c")).unwrap();
    let result = Shared::new(Value::Null);
    d.then(Some(store(&result)), Some(store(&result)));
    utils::queue().run().unwrap();
    assert_same(&s("fail"), &result.get());
}

#[test]
fn testSomeAggregatesSortedArrayWithMax() {
    let a = Promise::pending();
    let b = Promise::pending();
    let c = Promise::pending();
    let d = utils::some(
        2,
        &list([a.to_value_ref(), b.to_value_ref(), c.to_value_ref()]),
    )
    .unwrap();
    b.resolve(s("b")).unwrap();
    c.resolve(s("c")).unwrap();
    a.resolve(s("a")).unwrap();
    let result = Shared::new(Value::Null);
    d.then(Some(store(&result)), None);
    utils::queue().run().unwrap();
    assert_same(&list([s("b"), s("c")]), &result.get());
}

#[test]
fn testSomeRejectsWhenTooManyRejections() {
    let a = Promise::pending();
    let b = Promise::pending();
    let d = utils::some(2, &list([a.to_value_ref(), b.to_value_ref()])).unwrap();
    a.reject(s("bad")).unwrap();
    b.resolve(s("good")).unwrap();
    utils::queue().run().unwrap();
    assert!(state::is_rejected(&*d));
    let called = Shared::new(Value::Null);
    d.then(None, Some(store(&called)));
    utils::queue().run().unwrap();
    let called = called.get();
    assert!(instance_of(&called, AGGREGATE_EXCEPTION));
    assert!(contains(&reason(&called), &s("bad")));
}

#[test]
fn testInspectPreservesAggregateExceptionFromSome() {
    let a = waiting(|a| a.reject(s("bad")));
    let b = waiting(|b| b.resolve(s("good")));

    let result =
        utils::inspect(&utils::some(2, &list([a.to_value_ref(), b.to_value_ref()])).unwrap());

    assert_same(&s(State::Rejected.as_str()), &field(&result, "state"));
    assert!(instance_of(&field(&result, "reason"), AGGREGATE_EXCEPTION));
    assert!(contains(&reason(&field(&result, "reason")), &s("bad")));
}

#[test]
fn testCanWaitUntilSomeCountIsSatisfied() {
    let a = waiting(|a| a.resolve(s("a")));
    let b = waiting(|b| b.resolve(s("b")));
    let c = waiting(|c| c.resolve(s("c")));
    let d = utils::some(
        2,
        &list([a.to_value_ref(), b.to_value_ref(), c.to_value_ref()]),
    )
    .unwrap();
    assert_same(&list([s("a"), s("b")]), &d.wait(true).unwrap());
}

#[test]
fn testThrowsIfImpossibleToWaitForSomeCount() {
    let a = waiting(|a| a.resolve(s("a")));
    let d = utils::some(2, &list([a.to_value_ref()])).unwrap();
    assert_throws(
        d.wait(true),
        AGGREGATE_EXCEPTION,
        "Not enough promises to fulfill count",
    );
}

#[test]
fn testThrowsIfResolvedWithoutCountTotalResults() {
    let a = Promise::pending();
    let b = Promise::pending();
    let d = utils::some(3, &list([a.to_value_ref(), b.to_value_ref()])).unwrap();
    a.resolve(s("a")).unwrap();
    b.resolve(s("b")).unwrap();
    assert_throws(
        d.wait(true),
        AGGREGATE_EXCEPTION,
        "Not enough promises to fulfill count",
    );
}

#[test]
fn testAnyReturnsFirstMatch() {
    let a = Promise::pending();
    let b = Promise::pending();
    let c = utils::any(&list([a.to_value_ref(), b.to_value_ref()])).unwrap();
    b.resolve(s("b")).unwrap();
    a.resolve(s("a")).unwrap();
    let result = Shared::new(Value::Null);
    c.then(Some(store(&result)), None);
    utils::queue().run().unwrap();
    assert_same(&s("b"), &result.get());
}

#[test]
fn testSettleFulfillsWithFulfilledAndRejected() {
    let a = Promise::pending();
    let b = Promise::pending();
    let c = Promise::pending();
    let d = utils::settle(
        &list([a.to_value_ref(), b.to_value_ref(), c.to_value_ref()]),
        false,
        None,
    )
    .unwrap();
    b.resolve(s("b")).unwrap();
    c.resolve(s("c")).unwrap();
    a.reject(s("a")).unwrap();
    utils::queue().run().unwrap();
    assert!(state::is_fulfilled(&*d));
    let result = Shared::new(Value::Null);
    d.then(Some(store(&result)), None);
    utils::queue().run().unwrap();
    assert_same(
        &list([
            ins("rejected", "reason", s("a")),
            ins("fulfilled", "value", s("b")),
            ins("fulfilled", "value", s("c")),
        ]),
        &result.get(),
    );
}

#[test]
fn testSettleRecursivelyWaitsOnDynamicallyAddedPendingPromise() {
    let promises = array_iterator();
    let waited = Shared::new(false);
    let (inner, w) = (Arc::clone(&promises), waited.clone());
    set(
        &promises,
        "a",
        waiting(move |promise| {
            promise.resolve(s("a"))?;
            let w = w.clone();
            set(
                &inner,
                "b",
                waiting(move |next| {
                    w.set(true);
                    next.resolve(s("b"))
                })
                .to_value_ref(),
            );
            Ok(())
        })
        .to_value_ref(),
    );

    let result = utils::settle(&object(&promises), true, None)
        .unwrap()
        .wait(true)
        .unwrap();

    assert!(waited.get());
    assert_same(
        &assoc(&[
            ("a", ins("fulfilled", "value", s("a"))),
            ("b", ins("fulfilled", "value", s("b"))),
        ]),
        &result,
    );
}

#[test]
fn testSettleRecursivelyIncludesDynamicallyAddedFulfilledPromise() {
    let promises = array_iterator();
    set(&promises, "a", adds_b(&promises, || fulfilled(s("b"))));
    let result = utils::settle(&object(&promises), true, None)
        .unwrap()
        .wait(true)
        .unwrap();
    assert_same(
        &assoc(&[
            ("a", ins("fulfilled", "value", s("a"))),
            ("b", ins("fulfilled", "value", s("b"))),
        ]),
        &result,
    );
}

#[test]
fn testSettleRecursivelyIncludesDynamicallyAddedRejectedPromise() {
    let promises = array_iterator();
    set(&promises, "a", adds_b(&promises, || rejected(s("bad"))));
    let result = utils::settle(&object(&promises), true, None)
        .unwrap()
        .wait(true)
        .unwrap();
    assert_same(
        &assoc(&[
            ("a", ins("fulfilled", "value", s("a"))),
            ("b", ins("rejected", "reason", s("bad"))),
        ]),
        &result,
    );
}

#[test]
fn testSettleRecursivelyHandlesRawValues() {
    let promises = array_iterator();
    set(&promises, "a", int(1));
    let result = utils::settle(&object(&promises), true, None)
        .unwrap()
        .wait(true)
        .unwrap();
    assert_same(&assoc(&[("a", ins("fulfilled", "value", int(1)))]), &result);
}

#[test]
fn testSettleRecursivelyHandlesGeneratorInput() {
    let generator = Generator::object(
        [("a", fulfilled(int(1))), ("b", rejected(s("bad")))]
            .into_iter()
            .map(|(k, v)| Ok((s(k), v))),
    );
    let result = utils::settle(&generator, true, None)
        .unwrap()
        .wait(true)
        .unwrap();
    assert_same(
        &assoc(&[
            ("a", ins("fulfilled", "value", int(1))),
            ("b", ins("rejected", "reason", s("bad"))),
        ]),
        &result,
    );
}

#[test]
fn testSettleDoesNotRecurseByDefault() {
    let promises = array_iterator();
    set(&promises, "a", adds_b(&promises, || fulfilled(s("b"))));
    let result = utils::settle(&object(&promises), false, None)
        .unwrap()
        .wait(true)
        .unwrap();
    assert_same(&assoc(&[("a", ins("fulfilled", "value", s("a")))]), &result);
}

#[test]
fn testSettleRecursivelyHandlesRepeatedDynamicAdditions() {
    let promises = array_iterator();
    let inner = Arc::clone(&promises);
    set(
        &promises,
        "a",
        waiting(move |first| {
            first.resolve(s("a"))?;
            let inner2 = Arc::clone(&inner);
            set(
                &inner,
                "b",
                waiting(move |second| {
                    second.resolve(s("b"))?;
                    set(&inner2, "c", fulfilled(s("c")));
                    Ok(())
                })
                .to_value_ref(),
            );
            Ok(())
        })
        .to_value_ref(),
    );

    let result = utils::settle(&object(&promises), true, None)
        .unwrap()
        .wait(true)
        .unwrap();

    assert_same(
        &assoc(&[
            ("a", ins("fulfilled", "value", s("a"))),
            ("b", ins("fulfilled", "value", s("b"))),
            ("c", ins("fulfilled", "value", s("c"))),
        ]),
        &result,
    );
}

#[test]
fn testSettleLimitsConcurrencyForLazyIterable() {
    let created = Shared::new(0);
    let promises = Shared::default();
    let iterable = lazy_promises(&["a", "b", "c"], &created, &promises);

    let aggregate = utils::settle(&iterable, false, Some(Concurrency::Limit(1))).unwrap();

    assert_eq!(1, created.get());

    promises.get()[0].resolve(s("A")).unwrap();
    utils::queue().run().unwrap();

    assert_eq!(2, created.get());

    promises.get()[1].reject(s("B")).unwrap();
    utils::queue().run().unwrap();

    assert_eq!(3, created.get());

    promises.get()[2].resolve(s("C")).unwrap();

    assert_same(
        &assoc(&[
            ("a", ins("fulfilled", "value", s("A"))),
            ("b", ins("rejected", "reason", s("B"))),
            ("c", ins("fulfilled", "value", s("C"))),
        ]),
        &aggregate.wait(true).unwrap(),
    );
}

#[test]
fn testSettleIgnoresCallbackConfigKeys() {
    // `Utils::settle()` takes no `fulfilled` or `rejected` option here:
    // the config holds only the concurrency, so there is nothing to ignore.
    let result = utils::settle(&list([fulfilled(s("a"))]), false, None)
        .unwrap()
        .wait(true)
        .unwrap();
    assert_same(&list([ins("fulfilled", "value", s("a"))]), &result);
}

#[test]
fn testSettleRecursivelyHandlesConcurrencyConfig() {
    let promises = array_iterator();
    let counter = Shared::new(0);
    set(&promises, "a", fulfilled(s("a")));
    set(&promises, "b", adds_c(&promises, &counter));

    let result = utils::settle(&object(&promises), true, Some(Concurrency::Limit(1)))
        .unwrap()
        .wait(true)
        .unwrap();

    assert_eq!(1, counter.get());
    assert_same(
        &assoc(&[
            ("a", ins("fulfilled", "value", s("a"))),
            ("b", ins("fulfilled", "value", s("b"))),
            ("c", ins("fulfilled", "value", s("c"))),
        ]),
        &result,
    );
}

#[test]
fn testCanInspectFulfilledPromise() {
    let p: PromiseRef = FulfilledPromise::new(s("foo")).unwrap();
    assert_same(
        &ins("fulfilled", "value", s("foo")),
        &Value::Array(utils::inspect(&p)),
    );
}

#[test]
fn testCanInspectRejectedPromise() {
    let p: PromiseRef = RejectedPromise::new(s("foo")).unwrap();
    assert_same(
        &ins("rejected", "reason", s("foo")),
        &Value::Array(utils::inspect(&p)),
    );
}

#[test]
fn testCanInspectRejectedPromiseWithNormalException() {
    let e = exc("Exception", "foo");
    let p: PromiseRef = RejectedPromise::new(e.clone()).unwrap();
    assert_same(
        &ins("rejected", "reason", e),
        &Value::Array(utils::inspect(&p)),
    );
}

#[test]
fn testInspectPreservesRejectionExceptionAsReason() {
    let reason = Exception::rejection(s("inner"), None).into_value();
    let p: PromiseRef = RejectedPromise::new(reason.clone()).unwrap();
    let result = utils::inspect(&p);

    assert_same(&s(State::Rejected.as_str()), &field(&result, "state"));
    assert_same(&reason, &field(&result, "reason"));
}

#[test]
fn testInspectPreservesCancellationExceptionAsReason() {
    let promise = Promise::pending();
    promise.cancel().unwrap();

    let result = utils::inspect(&r(&promise));

    assert_same(&s(State::Rejected.as_str()), &field(&result, "state"));
    assert!(instance_of(
        &field(&result, "reason"),
        CANCELLATION_EXCEPTION
    ));
    assert_same(
        &s("Promise has been cancelled"),
        &reason(&field(&result, "reason")),
    );
}

#[test]
fn testInspectHandlesPromiseResolvedWithRejectedPromise() {
    let promise = Promise::pending();
    promise.resolve(rejected(s("inner"))).unwrap();

    let result = utils::inspect(&r(&promise));

    assert_same(&s(State::Rejected.as_str()), &field(&result, "state"));
    assert_same(&s("inner"), &field(&result, "reason"));
}

#[test]
fn testInspectReturnsOutcomeOfChainedPromiseWhoseWaitFunctionThrowsAfterSettling() {
    let p = waiting(|p| {
        p.resolve(s("foo"))?;
        Err(exc("RuntimeException", "bar"))
    });

    assert_same(
        &ins("fulfilled", "value", s("foo")),
        &Value::Array(utils::inspect(&p.then(None, None))),
    );
}

#[test]
fn testReturnsTrampoline() {
    // `Utils::queue()` is a `TaskQueueInterface` by type; the default one
    // is a `TaskQueue`.
    assert!(Arc::ptr_eq(&utils::queue(), &utils::queue()));
}

#[test]
fn testCanScheduleThunk() {
    let tramp = utils::queue();
    let promise = utils::task(|| Ok(s("Hi!")));
    let c = Shared::new(Value::Null);
    promise.then(Some(store(&c)), None);
    assert_same(&Value::Null, &c.get());
    tramp.run().unwrap();
    assert_same(&s("Hi!"), &c.get());
}

#[test]
fn testCanScheduleThunkWithRejection() {
    let tramp = utils::queue();
    let promise = utils::task(|| Err(exc("Exception", "Hi!")));
    let c = Shared::new(Value::Null);
    promise.otherwise(store(&c));
    assert_same(&Value::Null, &c.get());
    tramp.run().unwrap();
    assert_eq!("Hi!", message(&c.get()));
}

#[test]
fn testCanScheduleThunkWithWait() {
    let tramp = utils::queue();
    let promise = utils::task(|| Ok(s("a")));
    assert_same(&s("a"), &promise.wait(true).unwrap());
    tramp.run().unwrap();
}

#[test]
fn testYieldsFromCoroutine() {
    let promise = Coroutine::of(|co| async move {
        let value = co.yield_(fulfilled(s("a"))).await?;
        co.yield_(concat(&value, "b")).await?;
        Ok(())
    });
    let result = Shared::new(Value::Null);
    promise.then(Some(store(&result)), None);
    utils::queue().run().unwrap();
    assert_same(&s("ab"), &result.get());
}

#[test]
fn testCanCatchExceptionsInCoroutine() {
    let promise = Coroutine::of(|co| async move {
        match co.yield_(rejected(s("a"))).await {
            Ok(_) => panic!("Should have thrown into the coroutine!"),
            Err(e) if instance_of(&e, REJECTION_EXCEPTION) => {
                let value = co.yield_(fulfilled(reason(&e))).await?;
                co.yield_(concat(&value, "b")).await?;
                Ok(())
            }
            Err(e) => Err(e),
        }
    });
    let result = Shared::new(Value::Null);
    promise.then(Some(store(&result)), None);
    utils::queue().run().unwrap();
    assert!(state::is_fulfilled(&*promise));
    assert_same(&s("ab"), &result.get());
}

fn rejects_parent_exception_when_exception(promise: &PromiseRef) {
    let result = Shared::new(Value::Null);
    promise.then(Some(callback(|_| panic!("fail"))), Some(store(&result)));
    utils::queue().run().unwrap();
    let result = result.get();
    assert!(instance_of(&result, "Exception"));
    assert_eq!("a", message(&result));
}

#[test]
fn testRejectsParentExceptionWhenException() {
    // rejectsParentExceptionProvider, data set #0.
    rejects_parent_exception_when_exception(&co(Coroutine::of(|co| async move {
        co.yield_(fulfilled(int(0))).await?;
        Err(exc("Exception", "a"))
    })));
    // Data set #1.
    rejects_parent_exception_when_exception(&co(Coroutine::of(|co| async move {
        let fail: Throws<()> = Err(exc("Exception", "a"));
        fail?;
        co.yield_(fulfilled(int(0))).await?;
        Ok(())
    })));
}

#[test]
fn testCanRejectFromRejectionCallback() {
    let promise = Coroutine::of(|co| async move {
        co.yield_(fulfilled(int(0))).await?;
        co.yield_(rejected(s("no!"))).await?;
        Ok(())
    });
    let result = Shared::new(Value::Null);
    promise.then(Some(callback(|_| panic!("fail"))), Some(store(&result)));
    utils::queue().run().unwrap();
    let result = result.get();
    assert!(instance_of(&result, REJECTION_EXCEPTION));
    assert_same(&s("no!"), &reason(&result));
}

#[test]
fn testCanAsyncReject() {
    let rej = Promise::pending();
    let rej_value = rej.to_value_ref();
    let promise = Coroutine::of(move |co| async move {
        co.yield_(fulfilled(int(0))).await?;
        co.yield_(rej_value).await?;
        Ok(())
    });
    let result = Shared::new(Value::Null);
    promise.then(Some(callback(|_| panic!("fail"))), Some(store(&result)));
    rej.reject(s("no!")).unwrap();
    utils::queue().run().unwrap();
    let result = result.get();
    assert!(instance_of(&result, REJECTION_EXCEPTION));
    assert_same(&s("no!"), &reason(&result));
}

#[test]
fn testCanCatchAndThrowOtherException() {
    let promise = Coroutine::of(|co| async move {
        match co.yield_(rejected(s("a"))).await {
            Ok(_) => panic!("Should have thrown into the coroutine!"),
            Err(e) if instance_of(&e, REJECTION_EXCEPTION) => Err(exc("Exception", "foo")),
            Err(e) => Err(e),
        }
    });
    let result = Shared::new(Value::Null);
    promise.otherwise(store(&result));
    utils::queue().run().unwrap();
    assert!(state::is_rejected(&*promise));
    assert!(message(&result.get()).contains("foo"));
}

#[test]
fn testCanCatchAndYieldOtherException() {
    let promise = Coroutine::of(|co| async move {
        match co.yield_(rejected(s("a"))).await {
            Ok(_) => panic!("Should have thrown into the coroutine!"),
            Err(e) if instance_of(&e, REJECTION_EXCEPTION) => {
                co.yield_(rejected(s("foo"))).await?;
                Ok(())
            }
            Err(e) => Err(e),
        }
    });
    let result = Shared::new(Value::Null);
    promise.otherwise(store(&result));
    utils::queue().run().unwrap();
    assert!(state::is_rejected(&*promise));
    assert!(message(&result.get()).contains("foo"));
}

/// `createLotsOfSynchronousPromise()`.
fn create_lots_of_synchronous_promise() -> PromiseRef {
    Coroutine::of(|co| async move {
        let mut value = int(0);
        for i in 0..1000 {
            value = co.yield_(fulfilled(int(i))).await?;
        }
        co.yield_(value).await?;
        Ok(())
    })
}

#[test]
fn testLotsOfSynchronousDoesNotBlowStack() {
    let promise = create_lots_of_synchronous_promise();
    let r = Shared::new(Value::Null);
    promise.then(Some(store(&r)), None);
    utils::queue().run().unwrap();
    assert_same(&int(999), &r.get());
}

#[test]
fn testLotsOfSynchronousWaitDoesNotBlowStack() {
    let promise = create_lots_of_synchronous_promise();
    let r = Shared::new(Value::Null);
    promise.then(Some(store(&r)), None);
    assert_same(&int(999), &promise.wait(true).unwrap());
    assert_same(&int(999), &r.get());
}

/// `createLotsOfFlappingPromise()`.
fn create_lots_of_flapping_promise() -> PromiseRef {
    Coroutine::of(|co| async move {
        let mut value = int(0);
        for i in 0..1000 {
            let attempt = if i % 2 == 1 {
                co.yield_(fulfilled(int(i))).await
            } else {
                co.yield_(rejected(int(i))).await
            };
            value = match attempt {
                Ok(v) => v,
                Err(e) if instance_of(&e, "Exception") => co.yield_(fulfilled(int(i))).await?,
                Err(e) => return Err(e),
            };
        }
        co.yield_(value).await?;
        Ok(())
    })
}

#[test]
fn testLotsOfTryCatchingDoesNotBlowStack() {
    let promise = create_lots_of_flapping_promise();
    let r = Shared::new(Value::Null);
    promise.then(Some(store(&r)), None);
    utils::queue().run().unwrap();
    assert_same(&int(999), &r.get());
}

#[test]
fn testLotsOfTryCatchingWaitingDoesNotBlowStack() {
    let promise = create_lots_of_flapping_promise();
    let r = Shared::new(Value::Null);
    promise.then(Some(store(&r)), None);
    assert_same(&int(999), &promise.wait(true).unwrap());
    assert_same(&int(999), &r.get());
}

#[test]
fn testAsyncPromisesWithCorrectlyYieldedValues() {
    let promises = [Promise::pending(), Promise::pending(), Promise::pending()];
    let values: Vec<Value> = promises.iter().map(ToValueRef::to_value_ref).collect();

    let promise = Coroutine::of(move |co| async move {
        let mut value = Value::Null;
        assert_same(&s("skip"), &co.yield_(fulfilled(s("skip"))).await?);
        for (idx, p) in values.into_iter().enumerate() {
            value = co.yield_(p).await?;
            assert_same(&int(i64::try_from(idx).unwrap()), &value);
            assert_same(&s("skip"), &co.yield_(fulfilled(s("skip"))).await?);
        }
        assert_same(&s("skip"), &co.yield_(fulfilled(s("skip"))).await?);
        co.yield_(value).await?;
        Ok(())
    });

    promises[0].resolve(int(0)).unwrap();
    promises[1].resolve(int(1)).unwrap();
    promises[2].resolve(int(2)).unwrap();

    let r = Shared::new(Value::Null);
    promise.then(Some(store(&r)), None);
    utils::queue().run().unwrap();
    assert_same(&int(2), &r.get());
}

#[test]
fn testYieldFinalWaitablePromise() {
    let p1 = waiting(|p1| p1.resolve(s("skip me")));
    let p2 = waiting(|p2| p2.resolve(s("hello!")));
    let (v1, v2) = (p1.to_value_ref(), p2.to_value_ref());
    let co = Coroutine::of(move |co| async move {
        co.yield_(v1).await?;
        co.yield_(v2).await?;
        Ok(())
    });
    utils::queue().run().unwrap();
    assert_same(&s("hello!"), &co.wait(true).unwrap());
}

#[test]
fn testCanYieldFinalPendingPromise() {
    let p1 = Promise::pending();
    let p2 = Promise::pending();
    let (v1, v2) = (p1.to_value_ref(), p2.to_value_ref());
    let co = Coroutine::of(move |co| async move {
        co.yield_(v1).await?;
        co.yield_(v2).await?;
        Ok(())
    });
    p1.resolve(s("a")).unwrap();
    p2.resolve(s("b")).unwrap();
    let result = Shared::new(Value::Null);
    co.then(Some(store(&result)), None);
    utils::queue().run().unwrap();
    assert_same(&s("b"), &result.get());
}

/// `try { yield $a; } catch (\Exception $e) { yield $b; try { yield $c;
/// yield $d; } catch (\Exception $e) { yield $e1; ... } }`.
async fn nested(co: php2rs_guzzle_promises::Co, p: Vec<Value>) -> Throws<()> {
    match co.yield_(p[0].clone()).await {
        Ok(_) => Ok(()),
        Err(e) if !instance_of(&e, "Exception") => Err(e),
        Err(_) => {
            co.yield_(p[1].clone()).await?;
            let inner = async {
                co.yield_(p[2].clone()).await?;
                co.yield_(p[3].clone()).await?;
                Ok::<(), Value>(())
            }
            .await;
            match inner {
                Ok(()) => Ok(()),
                Err(e) if !instance_of(&e, "Exception") => Err(e),
                Err(_) => {
                    for rest in &p[4..] {
                        co.yield_(rest.clone()).await?;
                    }
                    Ok(())
                }
            }
        }
    }
}

#[test]
fn testCanNestYieldsAndFailures() {
    let p: Vec<Arc<Promise>> = (0..5).map(|_| Promise::pending()).collect();
    let values: Vec<Value> = p.iter().map(ToValueRef::to_value_ref).collect();
    let co = Coroutine::of(move |co| nested(co, values));
    p[0].reject(s("a")).unwrap();
    p[1].resolve(s("b")).unwrap();
    p[2].resolve(s("c")).unwrap();
    p[3].reject(s("d")).unwrap();
    p[4].resolve(s("e")).unwrap();
    let result = Shared::new(Value::Null);
    co.then(Some(store(&result)), None);
    utils::queue().run().unwrap();
    assert_same(&s("e"), &result.get());
}

#[test]
fn testCanYieldErrorsAndSuccessesWithoutRecursion() {
    let promises: Vec<Arc<Promise>> = (0..20).map(|_| Promise::pending()).collect();
    let values: Vec<Value> = promises.iter().map(ToValueRef::to_value_ref).collect();

    let co = Coroutine::of(move |co| async move {
        for i in (0..20).step_by(4) {
            let attempt = async {
                co.yield_(values[i].clone()).await?;
                co.yield_(values[i + 1].clone()).await?;
                Ok::<(), Value>(())
            }
            .await;
            match attempt {
                Ok(()) => {}
                Err(e) if !instance_of(&e, "Exception") => return Err(e),
                Err(_) => {
                    co.yield_(values[i + 2].clone()).await?;
                    co.yield_(values[i + 3].clone()).await?;
                }
            }
        }
        Ok(())
    });

    for i in (0..20).step_by(4) {
        let n = |k: usize| int(i64::try_from(k).unwrap());
        promises[i].resolve(n(i)).unwrap();
        promises[i + 1].reject(n(i + 1)).unwrap();
        promises[i + 2].resolve(n(i + 2)).unwrap();
        promises[i + 3].resolve(n(i + 3)).unwrap();
    }

    let result = Shared::new(Value::Null);
    co.then(Some(store(&result)), None);
    utils::queue().run().unwrap();
    assert_same(&int(19), &result.get());
}

#[test]
fn testCanWaitOnPromiseAfterFulfilled() {
    let counter = Shared::new(0_i64);
    let f = || {
        counter.update(|i| *i += 1);
        let i = counter.get();
        waiting(move |p| p.resolve(s(&format!("{i}-bar"))))
    };

    let promises: Vec<Value> = (0..20).map(|_| f().to_value_ref()).collect();

    let p = Coroutine::of(move |co| async move {
        co.yield_(fulfilled(s("foo!"))).await?;
        for promise in promises {
            co.yield_(promise).await?;
        }
        Ok(())
    });

    assert_same(&s("20-bar"), &p.wait(true).unwrap());
}

#[test]
fn testCanWaitOnErroredPromises() {
    let p1 = waiting(|p1| p1.reject(s("a")));
    let p2 = waiting(|p2| p2.resolve(s("b")));
    let p3 = waiting(|p3| p3.resolve(s("c")));
    let p4 = waiting(|p4| p4.reject(s("d")));
    let p5 = waiting(|p5| p5.resolve(s("e")));
    let p6 = waiting(|p6| p6.reject(s("f")));
    let values: Vec<Value> = [p1, p2, p3, p4, p5, p6]
        .iter()
        .map(ToValueRef::to_value_ref)
        .collect();

    let co = Coroutine::of(move |co| nested(co, values));

    let res = utils::inspect(&(co as PromiseRef));
    assert!(instance_of(&field(&res, "reason"), REJECTION_EXCEPTION));
    assert_same(&s("f"), &reason(&field(&res, "reason")));
}

#[test]
fn testCoroutineOtherwiseIntegrationTest() {
    let a = Promise::pending();
    let b = Promise::pending();
    let (va, vb) = (a.to_value_ref(), b.to_value_ref());
    let promise = Coroutine::of(move |co| async move {
        // Execute the pool of commands concurrently, and process errors.
        co.yield_(va).await?;
        co.yield_(vb).await?;
        Ok(())
    })
    .otherwise(callback(|e| {
        // Throw errors from the operations as a specific Multipart error.
        Err(Exception::new("OutOfBoundsException", "a")
            .with_previous(e)
            .into_value())
    }));
    a.resolve(s("a")).unwrap();
    b.reject(s("b")).unwrap();
    let reason = field(&utils::inspect(&promise), "reason");
    assert!(instance_of(&reason, "OutOfBoundsException"));
    assert!(
        instance_of(&previous(&reason), REJECTION_EXCEPTION),
        "{:?}",
        previous(&reason)
    );
}

#[test]
fn testIgnoresResultOfTaskThatCancelsItsPromise() {
    let p_ref: Shared<Option<PromiseRef>> = Shared::default();
    let inner = p_ref.clone();
    let p = utils::task(move || {
        if let Some(p) = inner.get() {
            p.cancel().unwrap();
        }
        Ok(s("a"))
    });
    p_ref.set(Some(p.clone()));
    utils::queue().run().unwrap();
    assert!(state::is_rejected(&*p));
}

#[test]
fn testCanManuallySettleTaskQueueGeneratedPromises() {
    let p1 = utils::task(|| Ok(s("a")));
    let p2 = utils::task(|| Ok(s("b")));
    let p3 = utils::task(|| Ok(s("c")));

    p1.cancel().unwrap();
    p2.resolve(s("b2")).unwrap();

    let results = utils::inspect_all(&list([p1.to_value(), p2.to_value(), p3.to_value()])).unwrap();
    let result = |i: i64| match results.get(&php_value::Key::from(i)) {
        Some(Value::Array(a)) => a.clone(),
        other => panic!("no result: {other:?}"),
    };

    assert_same(&s(State::Rejected.as_str()), &field(&result(0), "state"));
    assert!(instance_of(
        &field(&result(0), "reason"),
        CANCELLATION_EXCEPTION
    ));
    assert_same(
        &s("Promise has been cancelled"),
        &reason(&field(&result(0), "reason")),
    );
    assert_same(
        &ins("fulfilled", "value", s("b2")),
        &Value::Array(result(1)),
    );
    assert_same(&ins("fulfilled", "value", s("c")), &Value::Array(result(2)));
}

#[test]
fn testSomeAggregatesInInputOrderWithUnsortedKeys() {
    let a = Promise::pending();
    let b = Promise::pending();
    let c = Promise::pending();
    let d = utils::some(
        2,
        &assoc(&[
            ("z", a.to_value_ref()),
            ("y", b.to_value_ref()),
            ("x", c.to_value_ref()),
        ]),
    )
    .unwrap();
    c.resolve(s("c")).unwrap();
    a.resolve(s("a")).unwrap();
    b.resolve(s("b")).unwrap();
    let result = Shared::new(Value::Null);
    d.then(Some(store(&result)), None);
    utils::queue().run().unwrap();
    assert_same(&list([s("a"), s("c")]), &result.get());
}

#[test]
fn testSomeAggregatesInInputOrderWhenAThenableRunsTheQueue() {
    let b = thenable(|on_fulfilled, _| {
        utils::queue().run().unwrap();
        invoke(&on_fulfilled, s("b"));
        Ok(())
    });
    let c = Promise::pending();
    let a = RejectedPromise::new(s("a")).unwrap();
    let d = utils::some(2, &list([a.to_value(), b, c.to_value_ref()])).unwrap();
    c.resolve(s("c")).unwrap();
    assert_same(&list([s("b"), s("c")]), &d.wait(true).unwrap());
}

#[test]
fn testSomeAggregatesWinnersWithRepeatedKeys() {
    // yield from ['a', 'b']; yield from ['c', 'd'];
    let items = [(0, "a"), (1, "b"), (0, "c"), (1, "d")];
    let generator = Generator::object(
        items
            .into_iter()
            .map(|(key, value)| Ok((int(key), s(value)))),
    );
    let d = utils::some(3, &generator).unwrap();
    let result = Shared::new(Value::Null);
    d.then(Some(store(&result)), None);
    utils::queue().run().unwrap();
    assert_same(&list([s("a"), s("b"), s("c")]), &result.get());
}

// testSomeIncludesValuesAddedBeforeWaiting is not ported: an iterator
// object that is no generator is read when it is given (No. 3 of
// docs/differences.md).

#[test]
fn testSomeFulfillsWithEmptyArrayForZeroCountWithoutIterating() {
    let started = Shared::new(false);
    let body = started.clone();
    let mut items = iter::once(s("a"));
    let generator = Generator::object(iter::from_fn(move || {
        body.set(true);
        items.next().map(|item| Ok((int(0), item)))
    }));
    let d = utils::some(0, &generator).unwrap();
    let result = Shared::new(Value::Null);
    d.then(Some(store(&result)), None);
    utils::queue().run().unwrap();
    assert_same(&list([]), &result.get());
    assert!(!started.get());
}
