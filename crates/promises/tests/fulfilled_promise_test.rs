//! Port of tests/FulfilledPromiseTest.php.
//!
//! Upstream: guzzlehttp/promises tests/FulfilledPromiseTest.php

use php2rs_compatibility_tools::value::Value;
use php2rs_guzzle_promises::{FulfilledPromise, Promise, PromiseRef, callback, state, utils};

use crate::support::{
    Shared, ToValueRef, assert_same, assert_throws, concat, exc, message, s, same, store, throws,
};

fn fulfilled(value: Value) -> PromiseRef {
    FulfilledPromise::new(value).unwrap()
}

#[test]
fn testReturnsValueWhenWaitedUpon() {
    let p = fulfilled(s("foo"));
    assert!(state::is_fulfilled(&*p));
    assert_same(&s("foo"), &p.wait(true).unwrap());
}

#[test]
fn testCannotCancel() {
    let p = fulfilled(s("foo"));
    assert!(state::is_fulfilled(&*p));
    p.cancel().unwrap();
    assert_same(&s("foo"), &p.wait(true).unwrap());
}

#[test]
fn testCannotResolve() {
    let p = fulfilled(s("foo"));
    assert_throws(p.resolve(s("bar")), "LogicException", "");
}

#[test]
fn testCannotReject() {
    let p = fulfilled(s("foo"));
    assert_throws(p.reject(s("bar")), "LogicException", "");
}

#[test]
fn testCanResolveWithSameValue() {
    let p = fulfilled(s("foo"));
    p.resolve(s("foo")).unwrap();
    assert_same(&s("foo"), &p.wait(true).unwrap());
}

#[test]
fn testCanResolveNullFulfilledPromiseWithoutValue() {
    let p = fulfilled(Value::Null);
    p.resolve(Value::Null).unwrap();
    assert_same(&Value::Null, &p.wait(true).unwrap());
}

#[test]
fn testCannotResolveNonNullFulfilledPromiseWithoutValue() {
    let p = fulfilled(s("foo"));
    assert_throws(
        p.resolve(Value::Null),
        "LogicException",
        "Cannot resolve a fulfilled promise",
    );
}

#[test]
fn testCannotResolveWithPromise() {
    assert_throws(
        FulfilledPromise::new(Promise::pending().to_value_ref()),
        "InvalidArgumentException",
        "",
    );
}

#[test]
fn testReturnsSelfWhenNoOnFulfilled() {
    let p = fulfilled(s("a"));
    assert!(same(&p, &p.then(None, None)));
}

#[test]
fn testAsynchronouslyInvokesOnFulfilled() {
    let p = fulfilled(s("a"));
    let r = Shared::new(Value::Null);
    let p2 = p.then(Some(store(&r)), None);
    assert!(!same(&p, &p2));
    assert_same(&Value::Null, &r.get());
    utils::queue().run().unwrap();
    assert_same(&s("a"), &r.get());
}

#[test]
fn testReturnsNewRejectedWhenOnFulfilledFails() {
    let p = fulfilled(s("a"));
    let p2 = p.then(Some(throws(exc("Exception", "b"))), None);
    assert!(!same(&p, &p2));
    let e = assert_throws(p2.wait(true), "Exception", "");
    assert_eq!("b", message(&e));
}

#[test]
fn testReturnsNewRejectedWhenOnFulfilledThrowsError() {
    let p = fulfilled(s("a"));
    let error = exc("Error", "b");
    let p2 = p.then(Some(throws(error.clone())), None);
    assert!(!same(&p, &p2));
    let e = assert_throws(p2.wait(true), "Error", "");
    assert_same(&error, &e);
}

#[test]
fn testIgnoresResultOfOnFulfilledThatCancelsItsPromise() {
    let p = fulfilled(s("a"));
    let p2_ref: Shared<Option<PromiseRef>> = Shared::default();
    let inner = p2_ref.clone();
    let p2 = p.then(
        Some(callback(move |_| {
            if let Some(p2) = inner.get() {
                p2.cancel().unwrap();
            }
            Ok(s("b"))
        })),
        None,
    );
    p2_ref.set(Some(p2.clone()));
    utils::queue().run().unwrap();
    assert!(state::is_rejected(&*p2));
}

#[test]
fn testOtherwiseIsSugarForRejections() {
    let c = Shared::new(Value::Null);
    let p = fulfilled(s("foo"));
    p.otherwise(store(&c));
    assert_same(&Value::Null, &c.get());
}

#[test]
fn testDoesNotTryToFulfillTwiceDuringTrampoline() {
    let fp = fulfilled(s("a"));
    let t1 = fp.then(Some(callback(|v| Ok(concat(&v, " b")))), None);
    t1.resolve(s("why!")).unwrap();
    assert_same(&s("why!"), &t1.wait(true).unwrap());
}
