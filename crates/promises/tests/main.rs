//! The ported upstream tests (tests/*Test.php), built as one binary: one
//! module per test class.
//!
//! Upstream: none

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    non_snake_case,
    reason = "test code: PHPUnit's test names, and a panic is a test failure"
)]
#![expect(
    clippy::disallowed_types,
    reason = "PHP objects are handles: the tests share promises and variables through Arc, as PHP code shares them"
)]

mod aggregate_exception_test;
mod coroutine_test;
mod create_test;
mod each_promise_test;
mod each_test;
mod fulfilled_promise_test;
mod non_serializable_trait_test;
mod promise_test;
mod rejected_promise_test;
mod rejection_exception_test;
mod state_test;
mod support;
mod task_queue_test;
mod utils_test;
