//! Port of tests/TaskQueueTest.php.
//!
//! Upstream: guzzlehttp/promises tests/TaskQueueTest.php

use php2rs_compatibility_tools::value::Value;
use php2rs_guzzle_promises::task_queue::{Task, task};
use php2rs_guzzle_promises::{TaskQueue, TaskQueueInterface};

use crate::support::{Shared, assert_throws, exc, message, s};

fn push(called: &Shared<Vec<Value>>, letter: &'static str) -> Task {
    let called = called.clone();
    task(move || {
        called.push(s(letter));
        Ok(())
    })
}

#[test]
fn testKnowsIfEmpty() {
    let tq = TaskQueue::new(false);
    assert!(tq.is_empty());
}

#[test]
fn testKnowsIfFull() {
    let tq = TaskQueue::new(false);
    tq.add(task(|| Ok(())));
    assert!(!tq.is_empty());
}

#[test]
fn testExecutesTasksInOrder() {
    let tq = TaskQueue::new(false);
    let called = Shared::default();
    tq.add(push(&called, "a"));
    tq.add(push(&called, "b"));
    tq.add(push(&called, "c"));
    tq.run().unwrap();
    assert_eq!(vec![s("a"), s("b"), s("c")], called.get());
}

#[test]
fn testKeepsRemainingTasksWhenTaskThrows() {
    let tq = TaskQueue::new(false);
    let called = Shared::default();
    tq.add(task(|| Err(exc("RuntimeException", "foo"))));
    tq.add(push(&called, "a"));
    let e = assert_throws(tq.run(), "RuntimeException", "foo");
    assert_eq!("foo", message(&e));
    assert!(!tq.is_empty());
    tq.run().unwrap();
    assert_eq!(vec![s("a")], called.get());
}

#[test]
fn testCopiesTasksWhenCloned() {
    let tq = TaskQueue::new(false);
    let called = Shared::default();
    tq.add(push(&called, "a"));
    let clone = tq.clone();
    clone.add(push(&called, "b"));
    tq.run().unwrap();
    assert_eq!(vec![s("a")], called.get());
    clone.run().unwrap();
    assert_eq!(vec![s("a"), s("a"), s("b")], called.get());
}
