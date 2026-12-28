//! Port of tests/PromiseTest.php.
//!
//! Upstream: guzzlehttp/promises tests/PromiseTest.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::{Thrown, Value};
use php2rs_guzzle_promises::exception::{self, CANCELLATION_EXCEPTION, REJECTION_EXCEPTION};
use php2rs_guzzle_promises::task_queue::task;
use php2rs_guzzle_promises::{
    Callback, FulfilledPromise, Promise, PromiseInterface, PromiseRef, RejectedPromise, callback,
    state, utils,
};

use crate::support::{
    NotPromiseInstance, Shared, Thennable, ToValueRef, assert_same, assert_strings, assert_throws,
    cancelling, class_of, concat, exc, int, invoke, is_a, list, log, message, prefixed, r, reason,
    record, returns, s, same, store, thenable, waiting,
};

/// A callback that pushes `$name` to `res` and returns `value`.
fn mark(res: &Shared<Vec<Value>>, name: &str, value: Value) -> Callback {
    let res = res.clone();
    let name = s(name);
    callback(move |_| {
        res.push(name.clone());
        Ok(value.clone())
    })
}

/// `function (string $v) { return $v.$suffix; }`.
fn append(suffix: &'static str) -> Callback {
    callback(move |v| Ok(concat(&v, suffix)))
}

/// A cancel function that sets `called`.
fn cancel_flag(called: &Shared<bool>) -> Arc<Promise> {
    let called = called.clone();
    cancelling(move |_| {
        called.set(true);
        Ok(())
    })
}

/// A thenable whose `then()` throws `RuntimeException('foo')`.
fn throwing_thenable() -> Value {
    thenable(|_, _| Err(Thrown::new("RuntimeException", "foo", 0)))
}

#[test]
fn testCannotResolveNonPendingPromise() {
    let p = Promise::pending();
    p.resolve(s("foo")).unwrap();
    assert_throws(
        p.resolve(s("bar")),
        "LogicException",
        "The promise is already fulfilled",
    );
}

#[test]
fn testCanResolveWithSameValue() {
    let p = Promise::pending();
    p.resolve(s("foo")).unwrap();
    p.resolve(s("foo")).unwrap();
    assert_same(&s("foo"), &p.wait(true).unwrap());
}

#[test]
fn testCanResolveWithoutValue() {
    let p = Promise::pending();
    p.resolve(Value::Null).unwrap();
    assert!(state::is_fulfilled(&*p));
    assert_same(&Value::Null, &p.wait(true).unwrap());
}

#[test]
fn testCanResolveWithoutValueRepeatedly() {
    let p = Promise::pending();
    p.resolve(Value::Null).unwrap();
    p.resolve(Value::Null).unwrap();
    assert_same(&Value::Null, &p.wait(true).unwrap());
}

#[test]
fn testCannotRejectNonPendingPromise() {
    let p = Promise::pending();
    p.resolve(s("foo")).unwrap();
    assert_throws(
        p.reject(s("bar")),
        "LogicException",
        "Cannot change a fulfilled promise to rejected",
    );
}

#[test]
fn testCanRejectWithSameValue() {
    let p = Promise::pending();
    p.reject(s("foo")).unwrap();
    p.reject(s("foo")).unwrap();
    assert!(state::is_rejected(&*p));
}

#[test]
fn testCannotRejectResolveWithSameValue() {
    let p = Promise::pending();
    p.resolve(s("foo")).unwrap();
    assert_throws(
        p.reject(s("foo")),
        "LogicException",
        "Cannot change a fulfilled promise to rejected",
    );
}

#[test]
fn testInvokesWaitFunction() {
    let p = waiting(|p| p.resolve(s("10")));
    assert_same(&s("10"), &p.wait(true).unwrap());
}

#[test]
fn testRejectsAndThrowsWhenWaitFailsToResolve() {
    let p = waiting(|_| Ok(()));
    assert_throws(
        p.wait(true),
        REJECTION_EXCEPTION,
        "The promise was rejected with reason: Invoking the wait callback did not resolve the promise",
    );
}

#[test]
fn testThrowsWhenUnwrapIsRejectedWithNonException() {
    let p = waiting(|p| p.reject(s("foo")));
    assert_throws(
        p.wait(true),
        REJECTION_EXCEPTION,
        "The promise was rejected with reason: foo",
    );
}

#[test]
fn testThrowsWhenUnwrapIsRejectedWithException() {
    let e = exc("UnexpectedValueException", "foo");
    let p = waiting(move |p| p.reject(e.clone()));
    assert_throws(p.wait(true), "UnexpectedValueException", "foo");
}

#[test]
fn testThrowsWhenUnwrapIsRejectedWithError() {
    let error = exc("Error", "foo");
    let inner = error.clone();
    let p = waiting(move |p| p.reject(inner.clone()));
    let e = assert_throws(p.wait(true), "Error", "");
    assert_same(&error, &e);
}

#[test]
fn testDoesNotUnwrapExceptionsWhenDisabled() {
    let p = waiting(|p| p.reject(s("foo")));
    assert!(state::is_pending(&*p));
    p.wait(false).unwrap();
    assert!(state::is_rejected(&*p));
}

#[test]
fn testRejectsSelfWhenWaitThrows() {
    let e = exc("UnexpectedValueException", "foo");
    let p = waiting(move |_| Err(e.clone()));
    assert_throws(p.wait(true), "UnexpectedValueException", "");
    assert!(state::is_rejected(&*p));
}

#[test]
fn testRejectsSelfWhenWaitThrowsError() {
    let error = exc("Error", "foo");
    let inner = error.clone();
    let p = waiting(move |_| Err(inner.clone()));
    let e = assert_throws(p.wait(true), "Error", "");
    assert_same(&error, &e);
    assert!(state::is_rejected(&*p));
}

#[test]
fn testWaitsOnNestedPromises() {
    let p = waiting(|p| p.resolve(s("_")));
    let p2 = waiting(|p2| p2.resolve(s("foo")));
    let p3 = p.then(Some(returns(p2.to_value_ref())), None);
    assert_same(&s("foo"), &p3.wait(true).unwrap());
}

#[test]
fn testThrowsWhenWaitingOnPromiseWithNoWaitFunction() {
    let p = Promise::pending();
    assert_throws(p.wait(true), REJECTION_EXCEPTION, "");
}

#[test]
fn testThrowsWaitExceptionAfterPromiseIsResolved() {
    let p = waiting(|p| {
        p.reject(s("Foo!"))?;
        Err(exc("Exception", "Bar?"))
    });
    let e = assert_throws(p.wait(true), "Exception", "");
    assert_eq!("Bar?", message(&e));
}

#[test]
fn testGetsActualWaitValueFromThen() {
    let p = waiting(|p| p.reject(s("Foo!")));
    let p2 = p.then(
        None,
        Some(callback(|reason| {
            Ok(RejectedPromise::new(list([reason]))?.to_value())
        })),
    );
    let e = assert_throws(p2.wait(true), REJECTION_EXCEPTION, "");
    assert_same(&list([s("Foo!")]), &reason(&e));
}

#[test]
fn testWaitBehaviorIsBasedOnLastPromiseInChain() {
    let p3 = waiting(|p3| p3.resolve(s("Whoop")));
    let p3v = p3.to_value_ref();
    let p2 = waiting(move |p2| p2.reject(p3v.clone()));
    let p2v = p2.to_value_ref();
    let p = waiting(move |p| p.reject(p2v.clone()));
    assert_same(&s("Whoop"), &p.wait(true).unwrap());
}

#[test]
fn testWaitsOnAPromiseChainEvenWhenNotUnwrapped() {
    let p2 = waiting(|p2| p2.reject(s("Fail")));
    let p2v = p2.to_value_ref();
    let p = waiting(move |p| p.resolve(p2v.clone()));
    p.wait(false).unwrap();
    assert!(state::is_rejected(&*p2));
}

#[test]
fn testCannotCancelNonPending() {
    let p = Promise::pending();
    p.resolve(s("foo")).unwrap();
    p.cancel().unwrap();
    assert!(state::is_fulfilled(&*p));
}

#[test]
fn testCancelsPromiseWhenNoCancelFunction() {
    let p = Promise::pending();
    p.cancel().unwrap();
    assert!(state::is_rejected(&*p));
    assert_throws(p.wait(true), CANCELLATION_EXCEPTION, "");
}

#[test]
fn testCancelsPromiseWithCancelFunction() {
    let called = Shared::new(false);
    let p = cancel_flag(&called);
    p.cancel().unwrap();
    assert!(state::is_rejected(&*p));
    assert!(called.get());
}

#[test]
fn testCancelsUppermostPendingPromise() {
    let called = Shared::new(false);
    let p1 = cancel_flag(&called);
    let p2 = p1.then(Some(returns(Value::Null)), None);
    let p3 = p2.then(Some(returns(Value::Null)), None);
    let p4 = p3.then(Some(returns(Value::Null)), None);
    p3.cancel().unwrap();
    assert!(state::is_rejected(&*p1));
    assert!(state::is_rejected(&*p2));
    assert!(state::is_rejected(&*p3));
    assert!(state::is_pending(&*p4));
    assert!(called.get());

    assert_throws(p3.wait(true), CANCELLATION_EXCEPTION, "cancelled");
    assert_throws(p4.wait(true), CANCELLATION_EXCEPTION, "cancelled");

    assert!(state::is_rejected(&*p4));
}

#[test]
fn testCancelsChildPromises() {
    let called1 = Shared::new(false);
    let called2 = Shared::new(false);
    let called3 = Shared::new(false);
    let p1 = cancel_flag(&called1);
    let p2 = cancel_flag(&called2);
    let p3 = cancel_flag(&called3);
    let p4 = p2.then(Some(returns(p3.to_value_ref())), None);
    let p5 = p4.then(Some(callback(|_| panic!("fail"))), None);
    p4.cancel().unwrap();
    assert!(state::is_pending(&*p1));
    assert!(state::is_rejected(&*p2));
    assert!(state::is_pending(&*p3));
    assert!(state::is_rejected(&*p4));
    assert!(state::is_pending(&*p5));
    assert!(!called1.get());
    assert!(called2.get());
    assert!(!called3.get());
}

#[test]
fn testIgnoresResultOfHandlerThatCancelsItsPromise() {
    let p1 = Promise::pending();
    let p2_ref: Shared<Option<PromiseRef>> = Shared::default();
    let inner = p2_ref.clone();
    let p2 = p1.then(
        Some(callback(move |_| {
            if let Some(p2) = inner.get() {
                p2.cancel().unwrap();
            }
            Ok(s("foo"))
        })),
        None,
    );
    p2_ref.set(Some(p2.clone()));
    p1.resolve(s("bar")).unwrap();
    utils::queue().run().unwrap();
    assert_throws(p2.wait(true), CANCELLATION_EXCEPTION, "");
}

#[test]
fn testIgnoresExceptionOfHandlerThatFulfillsItsPromise() {
    let p1 = Promise::pending();
    let p2_ref: Shared<Option<PromiseRef>> = Shared::default();
    let inner = p2_ref.clone();
    let p2 = p1.then(
        Some(callback(move |_| {
            if let Some(p2) = inner.get() {
                p2.resolve(s("foo"))?;
            }
            Err(exc("Exception", "bar"))
        })),
        None,
    );
    p2_ref.set(Some(p2.clone()));
    p1.resolve(s("baz")).unwrap();
    utils::queue().run().unwrap();
    assert_same(&s("foo"), &p2.wait(true).unwrap());
}

#[test]
fn testRejectsPromiseWhenCancelFails() {
    let called = Shared::new(false);
    let inner = called.clone();
    let p = cancelling(move |_| {
        inner.set(true);
        Err(exc("Exception", "e"))
    });
    p.cancel().unwrap();
    assert!(state::is_rejected(&*p));
    assert!(called.get());
    let e = assert_throws(p.wait(true), "Exception", "");
    assert_eq!("e", message(&e));
}

#[test]
fn testCreatesPromiseWhenFulfilledAfterThen() {
    let p = Promise::pending();
    let carry = Shared::new(Value::Null);
    let p2 = p.then(Some(store(&carry)), None);
    assert!(!same(&r(&p), &p2));
    p.resolve(s("foo")).unwrap();
    utils::queue().run().unwrap();
    assert_same(&s("foo"), &carry.get());
}

#[test]
fn testResolveWithoutValueNotifiesCallbacksWithNull() {
    let p = Promise::pending();
    let called = Shared::new(false);
    let received = Shared::new(s("not called"));
    let (c, rcv) = (called.clone(), received.clone());
    p.then(
        Some(callback(move |value| {
            c.set(true);
            rcv.set(value);
            Ok(Value::Null)
        })),
        None,
    );
    p.resolve(Value::Null).unwrap();
    utils::queue().run().unwrap();
    assert!(called.get());
    assert_same(&Value::Null, &received.get());
}

#[test]
fn testCreatesPromiseWhenFulfilledBeforeThen() {
    let p = Promise::pending();
    p.resolve(s("foo")).unwrap();
    let carry = Shared::new(Value::Null);
    let p2 = p.then(Some(store(&carry)), None);
    assert!(!same(&r(&p), &p2));
    assert_same(&Value::Null, &carry.get());
    utils::queue().run().unwrap();
    assert_same(&s("foo"), &carry.get());
}

#[test]
fn testResolveWithoutValueBeforeThenNotifiesCallbackWithNull() {
    let p = Promise::pending();
    p.resolve(Value::Null).unwrap();
    let called = Shared::new(false);
    let received = Shared::new(s("not called"));
    let (c, rcv) = (called.clone(), received.clone());
    p.then(
        Some(callback(move |value| {
            c.set(true);
            rcv.set(value);
            Ok(Value::Null)
        })),
        None,
    );
    utils::queue().run().unwrap();
    assert!(called.get());
    assert_same(&Value::Null, &received.get());
}

#[test]
fn testCreatesPromiseWhenFulfilledWithNoCallback() {
    let p = Promise::pending();
    p.resolve(s("foo")).unwrap();
    let p2 = p.then(None, None);
    assert!(!same(&r(&p), &p2));
    assert!(is_a(&p2, FulfilledPromise::CLASS));
}

#[test]
fn testCreatesPromiseWhenRejectedAfterThen() {
    let p = Promise::pending();
    let carry = Shared::new(Value::Null);
    let p2 = p.then(None, Some(store(&carry)));
    assert!(!same(&r(&p), &p2));
    p.reject(s("foo")).unwrap();
    utils::queue().run().unwrap();
    assert_same(&s("foo"), &carry.get());
}

#[test]
fn testCreatesPromiseWhenRejectedBeforeThen() {
    let p = Promise::pending();
    p.reject(s("foo")).unwrap();
    let carry = Shared::new(Value::Null);
    let p2 = p.then(None, Some(store(&carry)));
    assert!(!same(&r(&p), &p2));
    assert_same(&Value::Null, &carry.get());
    utils::queue().run().unwrap();
    assert_same(&s("foo"), &carry.get());
}

#[test]
fn testForwardsRejectedPromiseWhenResolvedBeforeThen() {
    let p = Promise::pending();
    p.resolve(RejectedPromise::new(s("inner")).unwrap().to_value())
        .unwrap();
    let result = Shared::new(Value::Null);
    p.then(None, Some(store(&result)));
    utils::queue().run().unwrap();
    assert_same(&s("inner"), &result.get());
}

#[test]
fn testCreatesPromiseWhenRejectedWithNoCallback() {
    let p = Promise::pending();
    p.reject(s("foo")).unwrap();
    let p2 = p.then(None, None);
    assert!(!same(&r(&p), &p2));
    assert!(is_a(&p2, RejectedPromise::CLASS));
}

#[test]
fn testInvokesWaitFnsForThens() {
    let p = waiting(|p| p.resolve(s("a")));
    let p2 = p
        .then(Some(append("-1-")), None)
        .then(Some(append("2")), None);
    assert_same(&s("a-1-2"), &p2.wait(true).unwrap());
}

#[test]
fn testStacksThenWaitFunctions() {
    let p1 = waiting(|p1| p1.resolve(s("a")));
    let p2 = waiting(|p2| p2.resolve(s("b")));
    let p3 = waiting(|p3| p3.resolve(s("c")));
    let p4 = p1
        .then(Some(returns(p2.to_value_ref())), None)
        .then(Some(returns(p3.to_value_ref())), None);
    assert_same(&s("c"), &p4.wait(true).unwrap());
}

#[test]
fn testForwardsFulfilledDownChainBetweenGaps() {
    let p = Promise::pending();
    let r1 = Shared::new(Value::Null);
    let r2 = Shared::new(Value::Null);
    let inner = r1.clone();
    p.then(None, None)
        .then(
            Some(callback(move |v| {
                inner.set(v.clone());
                Ok(concat(&v, "2"))
            })),
            None,
        )
        .then(Some(store(&r2)), None);
    p.resolve(s("foo")).unwrap();
    utils::queue().run().unwrap();
    assert_same(&s("foo"), &r1.get());
    assert_same(&s("foo2"), &r2.get());
}

#[test]
fn testForwardsRejectedPromisesDownChainBetweenGaps() {
    let p = Promise::pending();
    let r1 = Shared::new(Value::Null);
    let r2 = Shared::new(Value::Null);
    let inner = r1.clone();
    p.then(None, None)
        .then(
            None,
            Some(callback(move |v| {
                inner.set(v.clone());
                Ok(concat(&v, "2"))
            })),
        )
        .then(Some(store(&r2)), None);
    p.reject(s("foo")).unwrap();
    utils::queue().run().unwrap();
    assert_same(&s("foo"), &r1.get());
    assert_same(&s("foo2"), &r2.get());
}

#[test]
fn testForwardsThrownPromisesDownChainBetweenGaps() {
    let e = exc("Exception", "");
    let p = Promise::pending();
    let r1 = Shared::new(Value::Null);
    let r2 = Shared::new(Value::Null);
    let (inner, thrown) = (r1.clone(), e.clone());
    p.then(None, None)
        .then(
            None,
            Some(callback(move |v| {
                inner.set(v);
                Err(thrown.clone())
            })),
        )
        .then(None, Some(store(&r2)));
    p.reject(s("foo")).unwrap();
    utils::queue().run().unwrap();
    assert_same(&s("foo"), &r1.get());
    assert_same(&e, &r2.get());
}

#[test]
fn testForwardsReturnedRejectedPromisesDownChainBetweenGaps() {
    let p = Promise::pending();
    let rejected = RejectedPromise::new(s("bar")).unwrap();
    let r1 = Shared::new(Value::Null);
    let r2 = Shared::new(Value::Null);
    let (inner, rejected_value) = (r1.clone(), rejected.to_value());
    p.then(None, None)
        .then(
            None,
            Some(callback(move |v| {
                inner.set(v);
                Ok(rejected_value.clone())
            })),
        )
        .then(None, Some(store(&r2)));
    p.reject(s("foo")).unwrap();
    utils::queue().run().unwrap();
    assert_same(&s("foo"), &r1.get());
    assert_same(&s("bar"), &r2.get());
    if let Err(e) = p.wait(true) {
        assert_same(&s("foo"), &reason(&e));
    }
}

#[test]
fn testForwardsHandlersToNextPromise() {
    let p = Promise::pending();
    let p2 = Promise::pending();
    let resolved = Shared::new(Value::Null);
    p.then(Some(returns(p2.to_value_ref())), None)
        .then(Some(store(&resolved)), None);
    p.resolve(s("a")).unwrap();
    p2.resolve(s("b")).unwrap();
    utils::queue().run().unwrap();
    assert_same(&s("b"), &resolved.get());
}

#[test]
fn testRemovesReferenceFromChildWhenParentWaitedUpon() {
    let r1 = Shared::new(Value::Null);
    let p = waiting(|p| p.resolve(s("a")));
    let p2 = waiting(|p2| p2.resolve(s("b")));
    let (inner, p2v) = (r1.clone(), p2.to_value_ref());
    let pb = p
        .then(
            Some(callback(move |v| {
                inner.set(v);
                Ok(p2v.clone())
            })),
            None,
        )
        .then(Some(append(".")), None);
    assert_same(&s("a"), &p.wait(true).unwrap());
    assert_same(&s("b"), &p2.wait(true).unwrap());
    assert_same(&s("b."), &pb.wait(true).unwrap());
    assert_same(&s("a"), &r1.get());
}

#[test]
fn testForwardsHandlersWhenFulfilledPromiseIsReturned() {
    let res = Shared::default();
    let p = Promise::pending();
    let p2 = Promise::pending();
    p2.resolve(s("foo")).unwrap();
    p2.then(Some(log(&res, "A:")), None);
    // $res is A:foo
    p.then(Some(mark(&res, "B", p2.to_value_ref())), None)
        .then(Some(log(&res, "C:")), None);
    p.resolve(s("a")).unwrap();
    p.then(Some(log(&res, "D:")), None);
    utils::queue().run().unwrap();
    assert_strings(&["A:foo", "B", "D:a", "C:foo"], &res);
}

#[test]
fn testForwardsHandlersWhenRejectedPromiseIsReturned() {
    let res = Shared::default();
    let p = Promise::pending();
    let p2 = Promise::pending();
    p2.reject(s("foo")).unwrap();
    p2.then(None, Some(log(&res, "A:")));
    p.then(None, Some(mark(&res, "B", p2.to_value_ref())))
        .then(None, Some(log(&res, "C:")));
    p.reject(s("a")).unwrap();
    p.then(None, Some(log(&res, "D:")));
    utils::queue().run().unwrap();
    assert_strings(&["A:foo", "B", "D:a", "C:foo"], &res);
}

#[test]
fn testDoesNotForwardRejectedPromise() {
    let res: Shared<Vec<Value>> = Shared::default();
    let p = Promise::pending();
    let p2 = Promise::pending();
    p2.cancel().unwrap();
    let inner = res.clone();
    p2.then(
        Some(callback(move |v| {
            inner.push(prefixed("B:", &v));
            Ok(v)
        })),
        None,
    );
    let (inner, p2v) = (res.clone(), p2.to_value_ref());
    p.then(
        Some(callback(move |v| {
            inner.push(prefixed("B:", &v));
            Ok(p2v.clone())
        })),
        None,
    )
    .then(Some(log(&res, "C:")), None);
    p.resolve(s("a")).unwrap();
    p.then(Some(log(&res, "D:")), None);
    utils::queue().run().unwrap();
    assert_strings(&["B:a", "D:a"], &res);
}

#[test]
fn testRecursivelyForwardsWhenOnlyThennable() {
    let res = Shared::default();
    let p = Promise::pending();
    let p2 = Thennable::new();
    p2.resolve(s("foo")).unwrap();
    p2.then(Some(log(&res, "A:")), None);
    p.then(Some(mark(&res, "B", Thennable::value(&p2))), None)
        .then(Some(log(&res, "C:")), None);
    p.resolve(s("a")).unwrap();
    p.then(Some(log(&res, "D:")), None);
    utils::queue().run().unwrap();
    assert_strings(&["A:foo", "B", "D:a", "C:foo"], &res);
}

#[test]
fn testRecursivelyForwardsWhenNotInstanceOfPromise() {
    let res = Shared::default();
    let p = Promise::pending();
    let p2 = NotPromiseInstance::new();
    p2.then(Some(log(&res, "A:")), None);
    p.then(Some(mark(&res, "B", p2.to_value())), None)
        .then(Some(log(&res, "C:")), None);
    p.resolve(s("a")).unwrap();
    p.then(Some(log(&res, "D:")), None);
    utils::queue().run().unwrap();
    assert_strings(&["B", "D:a"], &res);
    p2.resolve(s("foo")).unwrap();
    utils::queue().run().unwrap();
    assert_strings(&["B", "D:a", "A:foo", "C:foo"], &res);
}

#[test]
fn testForwardsHandlersThroughPromisesResolvedWithPromises() {
    let res = Shared::default();
    let p = Promise::pending();
    let p2 = Promise::pending();
    let p3 = Promise::pending();
    p.then(Some(log(&res, "A:")), None);
    p2.then(Some(log(&res, "B:")), None);
    p3.then(Some(log(&res, "C:")), None);
    p.resolve(p2.to_value_ref()).unwrap();
    p2.then(Some(log(&res, "D:")), None);
    p2.resolve(p3.to_value_ref()).unwrap();
    p3.then(Some(log(&res, "E:")), None);
    p3.resolve(s("foo")).unwrap();
    utils::queue().run().unwrap();
    assert_strings(&["C:foo", "B:foo", "A:foo", "D:foo", "E:foo"], &res);
}

#[test]
fn testForwardsHandlersInOrderWhicheverListIsLonger() {
    let res = Shared::default();
    let add = |p: &Arc<Promise>, names: &[&str]| {
        for name in names {
            p.then(Some(mark(&res, name, Value::Null)), None);
        }
    };
    let p = Promise::pending();
    let p2 = Promise::pending();
    let p3 = Promise::pending();
    let p4 = Promise::pending();
    let p5 = Promise::pending();
    let p6 = Promise::pending();
    let p7 = Promise::pending();
    add(&p, &["A1", "A2", "A3"]);
    add(&p2, &["B1", "B2"]);
    p.resolve(p2.to_value_ref()).unwrap();
    add(&p3, &["C1", "C2", "C3", "C4", "C5", "C6"]);
    p3.resolve(p2.to_value_ref()).unwrap();
    p2.resolve(p4.to_value_ref()).unwrap();
    add(&p5, &["D1", "D2", "D3"]);
    add(&p6, &["E1", "E2"]);
    p5.resolve(p6.to_value_ref()).unwrap();
    p6.resolve(p4.to_value_ref()).unwrap();
    add(&p4, &["F1"]);
    add(&p7, &["G1"]);
    p4.resolve(p7.to_value_ref()).unwrap();
    p7.resolve(s("foo")).unwrap();
    utils::queue().run().unwrap();
    assert_strings(
        &[
            "G1", "B1", "B2", "A1", "A2", "A3", "C1", "C2", "C3", "C4", "C5", "C6", "E1", "E2",
            "D1", "D2", "D3", "F1",
        ],
        &res,
    );
}

#[test]
fn testForwardsHandlersThroughPromiseResolvedWithThennable() {
    let res = Shared::default();
    let p = Promise::pending();
    let p2 = Promise::pending();
    let p3 = Thennable::new();
    p.then(Some(log(&res, "A:")), None);
    p.then(Some(log(&res, "B:")), None);
    p2.then(Some(log(&res, "C:")), None);
    p.resolve(p2.to_value_ref()).unwrap();
    p2.resolve(Thennable::value(&p3)).unwrap();
    p3.resolve(s("foo")).unwrap();
    utils::queue().run().unwrap();
    assert_strings(&["C:foo", "A:foo", "B:foo"], &res);
}

#[test]
fn testRejectsHandlersForwardedThroughPromiseWhenThenableThrows() {
    let reason = Shared::new(Value::Null);
    let p = Promise::pending();
    let p2 = Promise::pending();
    p.then(None, Some(store(&reason)));
    p.resolve(p2.to_value_ref()).unwrap();
    p2.resolve(throwing_thenable()).unwrap();
    utils::queue().run().unwrap();
    let reason = reason.get();
    assert!(exception::instance_of(&reason, "RuntimeException"));
    assert_eq!("foo", message(&reason));
}

#[test]
fn testRejectsHandlersWhenForwardedThenableThrows() {
    let reason = Shared::new(Value::Null);
    let p = Promise::pending();
    p.then(Some(returns(throwing_thenable())), None)
        .then(None, Some(store(&reason)));
    p.resolve(s("a")).unwrap();
    utils::queue().run().unwrap();
    let reason = reason.get();
    assert!(exception::instance_of(&reason, "RuntimeException"));
    assert_eq!("foo", message(&reason));
}

#[test]
fn testRejectsHandlersWhenForwardedThenableThrowsAfterKeepingCallbacks() {
    let thenable = thenable(|on_fulfilled, on_rejected| {
        utils::queue().add(task(move || {
            invoke(&on_fulfilled, s("bar"));
            invoke(&on_rejected, s("baz"));
            Ok(())
        }));
        Err(Thrown::new("RuntimeException", "foo", 0))
    });
    let res = Shared::default();
    let p = Promise::pending();
    p.then(Some(record(&res)), Some(record(&res)));
    p.resolve(thenable).unwrap();
    assert_eq!(0, res.get().len());
    utils::queue().run().unwrap();

    let res = res.get();
    assert_eq!(1, res.len());
    assert!(
        exception::instance_of(&res[0], "RuntimeException"),
        "{}",
        class_of(&res[0])
    );
    assert_eq!("foo", message(&res[0]));
}

#[test]
fn testIgnoresExceptionThrownByForwardedThenableAfterItSettles() {
    let thenable = thenable(|on_fulfilled, _| {
        invoke(&on_fulfilled, s("foo"));
        Err(Thrown::new("RuntimeException", "bar", 0))
    });
    let value = Shared::new(Value::Null);
    let p = Promise::pending();
    p.then(Some(returns(thenable)), None)
        .then(Some(store(&value)), None);
    p.resolve(s("a")).unwrap();
    utils::queue().run().unwrap();
    assert_same(&s("foo"), &value.get());
}

#[test]
fn testCannotResolveWithSelf() {
    let p = Promise::pending();
    assert_throws(
        p.resolve(p.to_value_ref()),
        "LogicException",
        "Cannot fulfill or reject a promise with itself",
    );
}

#[test]
fn testCannotRejectWithSelf() {
    let p = Promise::pending();
    assert_throws(
        p.reject(p.to_value_ref()),
        "LogicException",
        "Cannot fulfill or reject a promise with itself",
    );
}

#[test]
fn testDoesNotBlowStackWhenWaitingOnNestedThens() {
    let inner = waiting(|inner| inner.resolve(int(0)));
    let mut prev = r(&inner);
    for _ in 1..100 {
        prev = prev.then(
            Some(callback(|i| match i {
                Value::Int(i) => Ok(int(i + 1)),
                other => panic!("not an int: {other:?}"),
            })),
            None,
        );
    }
    let prev = prev.to_value();
    let parent = waiting(move |parent| parent.resolve(prev.clone()));
    assert_same(&int(99), &parent.wait(true).unwrap());
}

#[test]
fn testOtherwiseIsSugarForRejections() {
    let c = Shared::new(Value::Null);
    let p = Promise::pending();
    p.reject(s("foo")).unwrap();
    p.otherwise(store(&c));
    utils::queue().run().unwrap();
    assert_same(&c.get(), &s("foo"));
}

#[test]
fn testRepeatedWaitFulfilled() {
    let promise = waiting(|promise| promise.resolve(s("foo")));
    assert_same(&s("foo"), &promise.wait(true).unwrap());
    assert_same(&s("foo"), &promise.wait(true).unwrap());
}

#[test]
fn testRepeatedWaitRejected() {
    let promise = waiting(|promise| promise.reject(exc("RuntimeException", "foo")));
    let mut exception_count = 0;
    if let Err(e) = promise.wait(true) {
        assert_eq!("foo", message(&e));
        exception_count += 1;
    }
    if let Err(e) = promise.wait(true) {
        assert_eq!("foo", message(&e));
        exception_count += 1;
    }
    assert_eq!(2, exception_count);
}

// testKeepsWaitListsShortInChainOfPromises is not ported: it reads the
// nested arrays that PHP uses. Here the promises of a chain share one list.

#[test]
fn testWaitsOnEveryPromiseInChainOfPromises() {
    let waited: Shared<Vec<Value>> = Shared::default();
    let first = Promise::pending();
    let mut p = r(&first);
    let mut chain = vec![r(&first)];
    for _ in 0..2000 {
        p = p.then(None, None);
        chain.push(p.clone());
    }
    chain.pop();
    for (i, promise) in (0..).zip(&chain) {
        let waited = waited.clone();
        let inner = waiting(move |inner| {
            waited.push(int(i));
            inner.resolve(int(i))
        });
        promise.resolve(inner.to_value_ref()).unwrap();
    }

    assert_same(&int(1999), &p.wait(true).unwrap());
    assert_same(&list((0..2000).map(int)), &list(waited.get()));
}

// testCancelsParentThatOverridesCancel is not ported: no Rust type extends
// `Promise`.

#[test]
fn testDoesNotGrowStackWhenCancellingChainOfPromises() {
    // A chain that would overflow the stack if cancel() called itself.
    let called = Shared::new(false);
    let mut p = r(&cancel_flag(&called));
    for _ in 0..100_000 {
        p = p.then(None, None);
    }
    p.cancel().unwrap();
    assert!(called.get());
    assert!(state::is_rejected(&*p));
}

/// A promise whose cancel function fulfills it, and then throws.
fn settles_and_throws() -> Arc<Promise> {
    cancelling(|p| {
        p.resolve(s("foo"))?;
        Err(exc("Exception", "e"))
    })
}

#[test]
fn testRejectsChildWhenCancelFunctionThrowsAfterSettling() {
    let p1 = settles_and_throws();
    let p2 = p1.then(None, None);
    p2.cancel().unwrap();
    assert_same(&s("foo"), &p1.wait(true).unwrap());

    assert_throws(
        p2.wait(true),
        "LogicException",
        "Cannot change a fulfilled promise to rejected",
    );
}

#[test]
fn testThrowsWhenCancelFunctionThrowsAfterSettling() {
    assert_throws(
        settles_and_throws().cancel(),
        "LogicException",
        "Cannot change a fulfilled promise to rejected",
    );
}
