//! Port of tests/AggregateExceptionTest.php.
//!
//! Upstream: guzzlehttp/promises tests/AggregateExceptionTest.php

use php2rs_compatibility_tools::value::{PhpArray, Value};
use php2rs_guzzle_promises::Exception;

use crate::support::{assert_same, s};

#[test]
fn testHasReason() {
    let reasons = PhpArray::list([s("baz"), s("bar")]);
    let e = Exception::aggregate("foo", reasons.clone());
    let message = String::from_utf8_lossy(e.get_message().as_bytes()).into_owned();
    assert!(message.contains("foo"), "{message}");
    assert_same(&Value::Array(reasons), &e.get_reason());
}
