//! Port of tests/StateTest.php.
//!
//! Upstream: guzzlehttp/promises tests/StateTest.php

use guzzle_promises::{FulfilledPromise, Promise, RejectedPromise, state};
use php_value::Value;

#[test]
fn testKnowsIfFulfilled() {
    let p = FulfilledPromise::new(Value::Null).unwrap();
    assert!(state::is_fulfilled(&*p));
    assert!(!state::is_rejected(&*p));
}

#[test]
fn testKnowsIfRejected() {
    let p = RejectedPromise::new(Value::Null).unwrap();
    assert!(state::is_rejected(&*p));
    assert!(!state::is_fulfilled(&*p));
}

#[test]
fn testKnowsIfSettled() {
    let p = RejectedPromise::new(Value::Null).unwrap();
    assert!(state::is_settled(&*p));
    assert!(!state::is_pending(&*p));
}

#[test]
fn testKnowsIfPending() {
    let p = Promise::pending();
    assert!(!state::is_settled(&*p));
    assert!(state::is_pending(&*p));
}
