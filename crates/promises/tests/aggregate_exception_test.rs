//! Port of tests/AggregateExceptionTest.php.
//!
//! Upstream: guzzlehttp/promises tests/AggregateExceptionTest.php

use guzzle_promises::Exception;
use php_value::{PhpArray, Value};

use crate::support::{assert_same, s};

#[test]
fn testHasReason() {
    let reasons = PhpArray::list([s("baz"), s("bar")]);
    let e = Exception::aggregate("foo", reasons.clone());
    let message = String::from_utf8_lossy(e.get_message().as_bytes()).into_owned();
    assert!(message.contains("foo"), "{message}");
    assert_same(&Value::Array(reasons), &e.get_reason());
}
