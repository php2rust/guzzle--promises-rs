//! Port of tests/EachTest.php.
//!
//! Upstream: guzzlehttp/promises tests/EachTest.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::iteration::Generator;
use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_guzzle_promises::each_promise::{of, of_limit, of_limit_all};
use php2rs_guzzle_promises::{
    Concurrency, FulfilledPromise, Promise, PromiseInterface, RejectedPromise, each_fn, state,
    utils,
};

use crate::support::{
    Shared, ToValueRef, assert_same, assert_throws, assoc, exc, field, list, message, s,
};

#[test]
fn testCallsEachLimit() {
    let p = Promise::pending();
    let aggregate = of_limit(&list([p.to_value_ref()]), Concurrency::Limit(2), None, None).unwrap();

    p.resolve(s("a")).unwrap();
    utils::queue().run().unwrap();
    assert!(state::is_fulfilled(&*aggregate));
}

#[test]
fn testEachOfLimitsConcurrencyWithConfig() {
    let created = Shared::new(0);
    let promises: Shared<Vec<Arc<Promise>>> = Shared::default();
    let results = Shared::new(PhpArray::new());

    let (c, ps) = (created.clone(), promises.clone());
    let iterable = Generator::object(["a", "b", "c"].into_iter().map(move |key| {
        c.update(|n| *n += 1);
        let promise = Promise::pending();
        ps.update(|p| p.push(Arc::clone(&promise)));
        Ok((s(key), promise.to_value_ref()))
    }));

    let r = results.clone();
    let aggregate = of(
        &iterable,
        Some(each_fn(move |value, key, _| {
            r.update(|a| a.insert(utils::array_key(&key), value));
            Ok(())
        })),
        None,
        Some(Concurrency::Limit(1)),
    )
    .unwrap();

    assert_eq!(1, created.get());

    promises.get()[0].resolve(s("A")).unwrap();
    utils::queue().run().unwrap();

    assert_eq!(2, created.get());

    promises.get()[1].resolve(s("B")).unwrap();
    utils::queue().run().unwrap();

    assert_eq!(3, created.get());

    promises.get()[2].resolve(s("C")).unwrap();

    assert_same(&Value::Null, &aggregate.wait(true).unwrap());
    assert_same(
        &assoc(&[("a", s("A")), ("b", s("B")), ("c", s("C"))]),
        &Value::Array(results.get()),
    );
}

#[test]
fn testEachOfIgnoresCallbackConfigKeys() {
    // `Each::of()` takes the concurrency alone as its config here, so
    // there are no `fulfilled` or `rejected` keys to ignore.
    let results = Shared::default();
    let r = results.clone();
    of(
        &list([FulfilledPromise::new(s("a")).unwrap().to_value()]),
        Some(each_fn(move |value, _, _| {
            r.push(value);
            Ok(())
        })),
        None,
        None,
    )
    .unwrap()
    .wait(true)
    .unwrap();

    assert_same(&list([s("a")]), &list(results.get()));
}

#[test]
fn testEachLimitAllRejectsOnFailure() {
    let p = list([
        FulfilledPromise::new(s("a")).unwrap().to_value(),
        RejectedPromise::new(s("b")).unwrap().to_value(),
    ]);
    let aggregate = of_limit_all(&p, Concurrency::Limit(2), None).unwrap();

    utils::queue().run().unwrap();
    assert!(state::is_rejected(&*aggregate));

    let result = utils::inspect(&aggregate);
    assert_same(&s("b"), &field(&result, "reason"));
}

#[test]
fn testEachLimitAllWaitThrowsTheFirstFailure() {
    let a = Promise::pending();
    let b = Promise::pending();
    let aggregate = of_limit_all(
        &list([a.to_value_ref(), b.to_value_ref()]),
        Concurrency::Limit(2),
        None,
    )
    .unwrap();
    b.reject(exc("UnexpectedValueException", "b")).unwrap();
    a.reject(exc("RuntimeException", "a")).unwrap();

    let e = assert_throws(aggregate.wait(true), "UnexpectedValueException", "");
    assert_eq!("b", message(&e));
}
