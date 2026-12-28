//! Port of tests/RejectedPromiseTest.php.
//!
//! Upstream: guzzlehttp/promises tests/RejectedPromiseTest.php

use php2rs_compatibility_tools::value::Value;
use php2rs_guzzle_promises::{Promise, PromiseRef, RejectedPromise, callback, state, utils};

use crate::support::{
    Shared, ToValueRef, assert_same, assert_throws, concat, exc, message, s, same, store, throws,
};

fn rejected(reason: Value) -> PromiseRef {
    RejectedPromise::new(reason).unwrap()
}

#[test]
fn testThrowsReasonWhenWaitedUpon() {
    let p = rejected(s("foo"));
    assert!(state::is_rejected(&*p));
    let e = assert_throws(p.wait(true), "Exception", "foo");
    assert!(state::is_rejected(&*p));
    assert!(message(&e).contains("foo"));
}

#[test]
fn testCannotCancel() {
    let p = rejected(s("foo"));
    p.cancel().unwrap();
    assert!(state::is_rejected(&*p));
}

#[test]
fn testCannotResolve() {
    let p = rejected(s("foo"));
    assert_throws(p.resolve(s("bar")), "LogicException", "");
}

#[test]
fn testCannotResolveWithoutValue() {
    let p = rejected(s("foo"));
    assert_throws(
        p.resolve(Value::Null),
        "LogicException",
        "Cannot resolve a rejected promise",
    );
}

#[test]
fn testCannotReject() {
    let p = rejected(s("foo"));
    assert_throws(p.reject(s("bar")), "LogicException", "");
}

#[test]
fn testCanRejectWithSameValue() {
    let p = rejected(s("foo"));
    p.reject(s("foo")).unwrap();
    assert!(state::is_rejected(&*p));
}

#[test]
fn testThrowsSpecificException() {
    let e = exc("Exception", "");
    let p = rejected(e.clone());
    let e2 = assert_throws(p.wait(true), "Exception", "");
    assert_same(&e, &e2);
}

#[test]
fn testCannotResolveWithPromise() {
    assert_throws(
        RejectedPromise::new(Promise::pending().to_value_ref()),
        "InvalidArgumentException",
        "",
    );
}

#[test]
fn testReturnsSelfWhenNoOnReject() {
    let p = rejected(s("a"));
    assert!(same(&p, &p.then(None, None)));
}

#[test]
fn testInvokesOnRejectedAsynchronously() {
    let p = rejected(s("a"));
    let r = Shared::new(Value::Null);
    p.then(None, Some(store(&r)));
    assert_same(&Value::Null, &r.get());
    utils::queue().run().unwrap();
    assert_same(&s("a"), &r.get());
}

#[test]
fn testReturnsNewRejectedWhenOnRejectedFails() {
    let p = rejected(s("a"));
    let p2 = p.then(None, Some(throws(exc("Exception", "b"))));
    assert!(!same(&p, &p2));
    let e = assert_throws(p2.wait(true), "Exception", "");
    assert_eq!("b", message(&e));
}

#[test]
fn testReturnsNewRejectedWhenOnRejectedThrowsError() {
    let p = rejected(s("a"));
    let error = exc("Error", "b");
    let p2 = p.then(None, Some(throws(error.clone())));
    assert!(!same(&p, &p2));
    let e = assert_throws(p2.wait(true), "Error", "");
    assert_same(&error, &e);
}

#[test]
fn testIgnoresResultOfOnRejectedThatCancelsItsPromise() {
    let p = rejected(s("a"));
    let p2_ref: Shared<Option<PromiseRef>> = Shared::default();
    let inner = p2_ref.clone();
    let p2 = p.then(
        None,
        Some(callback(move |_| {
            if let Some(p2) = inner.get() {
                p2.cancel().unwrap();
            }
            Ok(s("b"))
        })),
    );
    p2_ref.set(Some(p2.clone()));
    utils::queue().run().unwrap();
    assert!(state::is_rejected(&*p2));
}

#[test]
fn testWaitingIsNoOp() {
    let p = rejected(s("a"));
    p.wait(false).unwrap();
    assert!(state::is_rejected(&*p));
}

#[test]
fn testOtherwiseIsSugarForRejections() {
    let c = Shared::new(Value::Null);
    let p = rejected(s("foo"));
    p.otherwise(store(&c));
    utils::queue().run().unwrap();
    assert_same(&s("foo"), &c.get());
}

#[test]
fn testCanResolveThenWithSuccess() {
    let actual = Shared::new(Value::Null);
    let p = rejected(s("foo"));
    p.otherwise(callback(|v| Ok(concat(&v, " bar"))))
        .then(Some(store(&actual)), None);
    utils::queue().run().unwrap();
    assert_same(&s("foo bar"), &actual.get());
}

#[test]
fn testDoesNotTryToRejectTwiceDuringTrampoline() {
    let fp = rejected(s("a"));
    let t1 = fp.then(None, Some(callback(|v| Ok(concat(&v, " b")))));
    t1.resolve(s("why!")).unwrap();
    assert_same(&s("why!"), &t1.wait(true).unwrap());
}
