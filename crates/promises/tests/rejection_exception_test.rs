//! Port of tests/RejectionExceptionTest.php.
//!
//! Upstream: guzzlehttp/promises tests/RejectionExceptionTest.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::Value;
use php2rs_guzzle_promises::Exception;

use crate::support::{Thing1, Thing2, assert_same};

#[test]
fn testCanGetReasonFromException() {
    let thing = Value::Object(Arc::new(Thing1("foo".to_owned())));
    let e = Exception::rejection(thing.clone(), None);
    assert_same(&thing, &e.get_reason());
    assert_eq!(
        b"The promise was rejected with reason: foo",
        e.get_message().as_bytes()
    );
}

#[test]
fn testCanGetReasonMessageFromJson() {
    let reason = Value::Object(Arc::new(Thing2));
    let e = Exception::rejection(reason, None);
    let message = String::from_utf8_lossy(e.get_message().as_bytes()).into_owned();
    assert!(message.contains("{}"), "{message}");
}
