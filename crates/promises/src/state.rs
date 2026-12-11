//! Port of State.php and Is.php: tests on the state of a promise.
//!
//! Upstream: guzzlehttp/promises src/State.php src/Is.php

use symfony_deprecation_contracts::trigger_deprecation;

use crate::promise_interface::{PromiseInterface, State};

/// `State::isPending($promise)`.
pub fn is_pending(promise: &(impl PromiseInterface + ?Sized)) -> bool {
    promise.get_state() == State::Pending
}

/// `State::isSettled($promise)`.
pub fn is_settled(promise: &(impl PromiseInterface + ?Sized)) -> bool {
    promise.get_state() != State::Pending
}

/// `State::isFulfilled($promise)`.
pub fn is_fulfilled(promise: &(impl PromiseInterface + ?Sized)) -> bool {
    promise.get_state() == State::Fulfilled
}

/// `State::isRejected($promise)`.
pub fn is_rejected(promise: &(impl PromiseInterface + ?Sized)) -> bool {
    promise.get_state() == State::Rejected
}

/// The deprecated `Is` class.
pub mod is {
    use super::{PromiseInterface, trigger_deprecation};

    fn deprecated(method: &str, replacement: &str) {
        let message = format!(
            "GuzzleHttp\\Promise\\Is::{method}() is deprecated and will be removed in 4.0. Use GuzzleHttp\\Promise\\State::{replacement}() instead."
        );
        trigger_deprecation(b"guzzlehttp/promises", b"3.1", message.as_bytes());
    }

    /// `Is::pending($promise)` (deprecated since 3.1).
    pub fn pending(promise: &(impl PromiseInterface + ?Sized)) -> bool {
        deprecated("pending", "isPending");
        super::is_pending(promise)
    }

    /// `Is::settled($promise)` (deprecated since 3.1).
    pub fn settled(promise: &(impl PromiseInterface + ?Sized)) -> bool {
        deprecated("settled", "isSettled");
        super::is_settled(promise)
    }

    /// `Is::fulfilled($promise)` (deprecated since 3.1).
    pub fn fulfilled(promise: &(impl PromiseInterface + ?Sized)) -> bool {
        deprecated("fulfilled", "isFulfilled");
        super::is_fulfilled(promise)
    }

    /// `Is::rejected($promise)` (deprecated since 3.1).
    pub fn rejected(promise: &(impl PromiseInterface + ?Sized)) -> bool {
        deprecated("rejected", "isRejected");
        super::is_rejected(promise)
    }
}
