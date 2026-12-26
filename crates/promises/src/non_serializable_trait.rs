//! Port of NonSerializableTrait.php: promises, queues and coroutines refuse
//! to be serialized or unserialized.
//!
//! PHP's `serialize()` calls `__serialize()`: here an object of these
//! classes answers with [`serialize_exception`]
//! (`PhpObject::serialize_exception()`). PHP's `unserialize()` finds every
//! declared class; php-value's knows only the classes of its table, to
//! which [`allow_classes`] adds these.
//!
//! Upstream: guzzlehttp/promises src/NonSerializableTrait.php

use std::sync::Arc;

use php2rs_compatibility_tools::value::Thrown;
use php2rs_compatibility_tools::value::serialize::Classes;

use crate::{Coroutine, EachPromise, Promise, TaskQueue};

/// What `__serialize()` throws in an object of `class`.
#[must_use]
pub fn serialize_exception(class: &str) -> Thrown {
    let message = format!("{class} should never be serialized");
    Thrown::new("LogicException", message, 0)
}

/// What `__unserialize()` throws in an object of `class`.
#[must_use]
pub fn unserialize_exception(class: &str) -> Thrown {
    let message = format!("{class} should never be unserialized");
    Thrown::new("LogicException", message, 0)
}

/// Adds the classes that use the trait to the table of `unserialize()`:
/// their `__unserialize()` throws.
pub fn allow_classes(classes: &mut Classes) {
    let of_package = [
        Promise::CLASS,
        TaskQueue::CLASS,
        Coroutine::CLASS,
        EachPromise::CLASS,
    ];
    for class in of_package {
        let constructor = Arc::new(move |_| Err(unserialize_exception(class)));
        classes.allow_with_try(class, constructor);
    }
}
