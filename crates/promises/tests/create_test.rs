//! Port of tests/CreateTest.php.
//!
//! Upstream: guzzlehttp/promises tests/CreateTest.php

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use php2rs_compatibility_tools::value::iteration::{Generator, PhpIterator};
use php2rs_compatibility_tools::value::object::ArrayObject;
use php2rs_compatibility_tools::value::{PhpArray, PhpObject, Thrown, Value};
use php2rs_guzzle_promises::create::{self, Iter};
use php2rs_guzzle_promises::task_queue::task;
use php2rs_guzzle_promises::{
    FulfilledPromise, Promise, PromiseRef, RejectedPromise, state, utils,
};

use crate::support::{
    Thennable, ToValueRef, assert_same, assert_throws, invoke, is_a, r, reason, s, same, thenable,
};

/// `iterator_to_array($iterator)`.
fn iterator_to_array(mut iter: Iter) -> PhpArray {
    let mut array = PhpArray::new();
    iter.rewind().unwrap();
    while iter.valid().unwrap() {
        let value = iter.current().unwrap();
        array.insert(utils::array_key(&iter.key().unwrap()), value);
        iter.next().unwrap();
    }
    array
}

#[test]
fn testCreatesPromiseForValue() {
    let p = create::promise_for(s("foo"));
    assert!(is_a(&p, FulfilledPromise::CLASS));
}

#[test]
fn testReturnsPromiseForPromise() {
    let p = Promise::pending();
    assert!(same(&r(&p), &create::promise_for(p.to_value_ref())));
}

#[test]
fn testReturnsPromiseForThennable() {
    let p = Thennable::new();
    let wrapped = create::promise_for(Thennable::value(&p));
    assert!(!Thennable::value(&p).identical(&wrapped.to_value()));
    assert!(is_a(&wrapped, "GuzzleHttp\\Promise\\PromiseInterface"));
    p.resolve(s("foo")).unwrap();
    utils::queue().run().unwrap();
    assert_same(&s("foo"), &wrapped.wait(true).unwrap());
}

#[test]
fn testReturnsRejectedPromiseForThenableThatThrows() {
    let thenable = thenable(|_, _| Err(Thrown::new("RuntimeException", "foo", 0)));
    let p = create::promise_for(thenable);
    assert!(state::is_rejected(&*p));
    assert_throws(p.wait(true), "RuntimeException", "foo");
}

#[test]
fn testReturnsRejectedPromiseForThenableThatThrowsAfterKeepingCallback() {
    let thenable = thenable(|on_fulfilled, _| {
        utils::queue().add(task(move || {
            invoke(&on_fulfilled, s("bar"));
            Ok(())
        }));
        Err(Thrown::new("RuntimeException", "foo", 0))
    });
    let p = create::promise_for(thenable);
    utils::queue().run().unwrap();
    assert!(state::is_rejected(&*p));
    assert_throws(p.wait(true), "RuntimeException", "foo");
}

#[test]
fn testIgnoresExceptionThrownByThenableAfterItSettles() {
    let thenable = thenable(|on_fulfilled, _| {
        invoke(&on_fulfilled, s("foo"));
        Err(Thrown::new("RuntimeException", "bar", 0))
    });
    assert_same(
        &s("foo"),
        &create::promise_for(thenable).wait(true).unwrap(),
    );
}

#[test]
fn testReturnsRejection() {
    let p = create::rejection_for(s("fail"));
    assert!(is_a(&p, RejectedPromise::CLASS));
    // PropertyHelper::get($p, 'reason'): the reason the rejection throws.
    let e = p.wait(true).unwrap_err();
    assert_same(&s("fail"), &reason(&e));
}

#[test]
fn testReturnsPromisesAsIsInRejectionFor() {
    let a = Promise::pending();
    let b: PromiseRef = create::rejection_for(a.to_value_ref());
    assert!(same(&r(&a), &b));
}

#[test]
fn testIterForIteratesIteratorAggregate() {
    let mut storage = PhpArray::new();
    storage.insert("a", Value::Int(1));
    storage.insert("b", Value::Int(2));
    let result = create::iter_for(&Value::new_object(ArrayObject::new(storage.clone()))).unwrap();
    assert_eq!(storage, iterator_to_array(result));
}

/// An anonymous `\IteratorAggregate` whose `getIterator()` is a generator
/// yielding `'a' => 1`.
#[derive(Debug)]
struct GeneratorAggregate;

impl PhpObject for GeneratorAggregate {
    fn class(&self) -> &'static str {
        "IteratorAggregate@anonymous"
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn instance_of(&self, class: &str) -> bool {
        matches!(class, "IteratorAggregate" | "Traversable")
    }

    fn iterator(&self) -> Option<Result<Box<dyn PhpIterator>, Thrown>> {
        Some(Ok(Box::new(Generator::new(
            [Ok((s("a"), Value::Int(1)))].into_iter(),
        ))))
    }
}

#[test]
fn testIterForIteratesGeneratorBackedAggregate() {
    let aggregate = Value::Object(Arc::new(GeneratorAggregate));
    let mut expected = PhpArray::new();
    expected.insert("a", Value::Int(1));
    assert_eq!(
        expected,
        iterator_to_array(create::iter_for(&aggregate).unwrap())
    );
}

/// An `\Iterator` that counts how many elements were read.
#[derive(Debug)]
struct CountingIterator(Arc<AtomicUsize>);

struct Counting(i64, Arc<AtomicUsize>);

impl PhpIterator for Counting {
    fn rewind(&mut self) -> Result<(), Thrown> {
        Ok(())
    }

    fn valid(&mut self) -> Result<bool, Thrown> {
        Ok(self.0 < 3)
    }

    fn current(&mut self) -> Result<Value, Thrown> {
        self.1.fetch_add(1, Ordering::SeqCst);
        Ok(Value::Int(self.0))
    }

    fn key(&mut self) -> Result<Value, Thrown> {
        Ok(Value::Int(self.0))
    }

    fn next(&mut self) -> Result<(), Thrown> {
        self.0 += 1;
        Ok(())
    }
}

impl PhpObject for CountingIterator {
    fn class(&self) -> &'static str {
        "CountingIterator"
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn iterator(&self) -> Option<Result<Box<dyn PhpIterator>, Thrown>> {
        Some(Ok(Box::new(Counting(0, Arc::clone(&self.0)))))
    }
}

/// PHP reads one element at a time; the port does that for a generator only.
#[test]
fn an_iterator_object_is_read_at_once() {
    let read = Arc::new(AtomicUsize::new(0));
    let object = Value::new_object(CountingIterator(Arc::clone(&read)));
    let iterator = create::iter_for(&object).unwrap();
    assert_eq!(3, read.load(Ordering::SeqCst));
    assert_eq!(3, iterator_to_array(iterator).len());
}
