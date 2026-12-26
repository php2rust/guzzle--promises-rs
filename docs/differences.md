# Differences from PHP

This is the list of the known differences between `php2rs-guzzle-promises` and `guzzlehttp/promises` 3.2.0.
Each one has its reason, and the test that fixes the behaviour of the port.
"Types" in the last column means that the compiler enforces it.

Review: the list was made from the source, the notes and the tests of the port on
2026-12-26. It waits for the approval of the owner.

| No. | In PHP | In this port | Reason | Test |
|---|---|---|---|---|
| 1 | A coroutine is a generator that uses `yield`. | It is an `async` block that uses `co.yield_(promise).await`. `Err` is the exception that PHP throws into the generator. | Rust has no stable generators. | `coroutine_test.rs` |
| 2 | There is one task queue for the process, and PHP runs it at the end of the script. | Each thread has its own queue. Nothing runs it at the end: call `wait()` or run the queue. | Rust has no shutdown functions. A PHP request also has its own queue. | `task_queue_test.rs` |
| 3 | `Create::iterFor()` returns the iterator object that it gets, and reads each iterator one element at a time. | It returns a Rust iterator. It reads a generator one element at a time, but another iterator object completely, at the start. | Only a generator can move to another thread with its promise. | `create_test.rs::an_iterator_object_is_read_at_once` |
| 4 | A callback throws an exception. | It returns `Err` with the exception object. | Rust has no exceptions. | `promise_test.rs` |
| 5 | `unserialize()` finds the class of a promise, and the class throws a `LogicException`. | `unserialize()` knows only the classes in its table. `non_serializable_trait::allow_classes()` adds the classes of this package, which then throw the same exception. | The port of `unserialize()` never makes an object of a class that the caller did not allow. | `non_serializable_trait_test.rs` |
| 6 | `instanceof PromiseInterface` works for each class. | `as_promise()` does this. Another crate registers its promise type with `register_promise_type()`. | Rust has no `instanceof` for traits. | `utils_test.rs` |
