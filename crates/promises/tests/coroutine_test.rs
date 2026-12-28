//! Port of tests/CoroutineTest.php.
//!
//! Upstream: guzzlehttp/promises tests/CoroutineTest.php

use std::fmt;
use std::sync::{Arc, Weak};

use php2rs_compatibility_tools::value::{PhpArray, PhpObject, Value};
use php2rs_guzzle_promises::{
    Callback, Coroutine, FulfilledPromise, Promise, PromiseInterface, PromiseRef, RejectedPromise,
    State, Throws, callback, register_promise_type, utils,
};

use crate::support::{
    Shared, ToValueRef, assert_same, assert_throws, cancelling, exc, int, s, waiting,
};

/// `$this->createMock(PromiseInterface::class)`: records each call as
/// the method name and its arguments.
struct MockPromise {
    calls: Shared<Vec<(String, Vec<Value>)>>,
}

impl fmt::Debug for MockPromise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MockPromise")
    }
}

impl MockPromise {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            calls: Shared::default(),
        })
    }

    fn record(&self, method: &str, args: Vec<Value>) {
        self.calls.update(|c| c.push((method.to_owned(), args)));
    }

    /// `expects($this->once())->method($method)->with(...$args)`.
    #[track_caller]
    fn assert_called_once_with(&self, method: &str, args: &[Value]) {
        let calls = self.calls.get();
        assert_eq!(1, calls.len(), "calls: {calls:?}");
        assert_eq!(method, calls[0].0);
        assert_eq!(args.len(), calls[0].1.len());
        for (expected, actual) in args.iter().zip(&calls[0].1) {
            assert_same(expected, actual);
        }
    }
}

impl PromiseInterface for MockPromise {
    fn then(&self, on_fulfilled: Option<Callback>, on_rejected: Option<Callback>) -> PromiseRef {
        let arg = |c: &Option<Callback>| {
            if c.is_some() {
                s("callable")
            } else {
                Value::Null
            }
        };
        self.record("then", vec![arg(&on_fulfilled), arg(&on_rejected)]);
        Promise::pending()
    }

    fn otherwise(&self, _on_rejected: Callback) -> PromiseRef {
        self.record("otherwise", vec![s("callable")]);
        Promise::pending()
    }

    fn get_state(&self) -> State {
        self.record("getState", vec![]);
        State::Pending
    }

    fn resolve(&self, value: Value) -> Throws<()> {
        self.record("resolve", vec![value]);
        Ok(())
    }

    fn reject(&self, reason: Value) -> Throws<()> {
        self.record("reject", vec![reason]);
        Ok(())
    }

    fn cancel(&self) -> Throws<()> {
        self.record("cancel", vec![]);
        Ok(())
    }

    fn wait(&self, unwrap: bool) -> Throws<Value> {
        self.record("wait", vec![Value::Bool(unwrap)]);
        Ok(Value::Null)
    }

    fn to_value(&self) -> Value {
        Value::Null
    }
}

impl PhpObject for MockPromise {
    fn class(&self) -> &'static str {
        "Mock_PromiseInterface"
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn instance_of(&self, class: &str) -> bool {
        class.trim_start_matches('\\') == "GuzzleHttp\\Promise\\PromiseInterface"
    }
}

/// `new Coroutine(function () { yield 0; })`.
fn yields_zero() -> Arc<Coroutine> {
    Coroutine::of(|co| async move {
        co.yield_(int(0)).await?;
        Ok(())
    })
}

#[test]
fn testReturnsCoroutine() {
    let coroutine = Coroutine::of(|co| async move {
        co.yield_(s("foo")).await?;
        Ok(())
    });
    assert!(coroutine.instance_of(Coroutine::CLASS));
}

/// One data set of `promiseInterfaceMethodProvider`: `$method` called
/// with `$args`, and the arguments the mock should get.
fn should_proxy_promise_methods_to_result_promise(
    method: &str,
    args: &[Value],
    call: impl FnOnce(&Coroutine),
) {
    let coroutine = yields_zero();
    let mock_promise = MockPromise::new();
    coroutine.replace_result(Arc::clone(&mock_promise) as PromiseRef);

    call(&coroutine);

    mock_promise.assert_called_once_with(method, args);
}

#[test]
fn testShouldProxyPromiseMethodsToResultPromise() {
    should_proxy_promise_methods_to_result_promise("then", &[Value::Null, Value::Null], |c| {
        c.then(None, None);
    });
    should_proxy_promise_methods_to_result_promise("otherwise", &[s("callable")], |c| {
        c.otherwise(callback(|_| Ok(Value::Null)));
    });
    should_proxy_promise_methods_to_result_promise("wait", &[Value::Bool(true)], |c| {
        c.wait(true).unwrap();
    });
    should_proxy_promise_methods_to_result_promise("getState", &[], |c| {
        c.get_state();
    });
    should_proxy_promise_methods_to_result_promise("resolve", &[Value::Null], |c| {
        c.resolve(Value::Null).unwrap();
    });
    should_proxy_promise_methods_to_result_promise("reject", &[Value::Null], |c| {
        c.reject(Value::Null).unwrap();
    });
}

#[test]
fn testShouldProxyResolveWithoutValueToResultPromiseAsNull() {
    let coroutine = yields_zero();
    let mock_promise = MockPromise::new();
    coroutine.replace_result(Arc::clone(&mock_promise) as PromiseRef);

    coroutine.resolve(Value::Null).unwrap();

    mock_promise.assert_called_once_with("resolve", &[Value::Null]);
}

#[test]
fn testShouldCancelResultPromiseAndOutsideCurrentPromise() {
    let coroutine = yields_zero();

    let result = MockPromise::new();
    let current_promise = MockPromise::new();
    coroutine.replace_result(Arc::clone(&result) as PromiseRef);
    coroutine.replace_current_promise(Some(Arc::clone(&current_promise) as PromiseRef));

    coroutine.cancel().unwrap();

    result.assert_called_once_with("cancel", &[]);
    current_promise.assert_called_once_with("cancel", &[]);
}

#[test]
fn testCancelsCurrentPromiseWhenChainedPromiseIsCancelled() {
    let called = Shared::new(false);
    let c = called.clone();
    let promise = cancelling(move |_| {
        c.set(true);
        Ok(())
    });
    let promise_value = promise.to_value_ref();
    let coroutine = Coroutine::of(move |co| async move {
        co.yield_(promise_value).await?;
        Ok(())
    });

    coroutine
        .then(Some(callback(|_| Ok(Value::Null))), None)
        .cancel()
        .unwrap();

    assert!(called.get());
    assert_eq!(State::Rejected, promise.get_state());
}

#[test]
fn testCurrentPromiseIsResetToNullAfterFulfilledCoroutine() {
    let coroutine = Coroutine::of(|co| async move {
        co.yield_(FulfilledPromise::new(s("ok"))?.to_value())
            .await?;
        Ok(())
    });

    utils::queue().run().unwrap();

    assert!(coroutine.current_promise().is_none());

    coroutine.cancel().unwrap();

    assert_eq!(State::Fulfilled, coroutine.get_state());
}

#[test]
fn testCurrentPromiseIsResetToNullAfterRejectedCoroutine() {
    let coroutine = Coroutine::of(|co| async move {
        co.yield_(RejectedPromise::new(s("no"))?.to_value()).await?;
        Ok(())
    });

    utils::queue().run().unwrap();

    assert!(coroutine.current_promise().is_none());

    coroutine.cancel().unwrap();

    assert_eq!(State::Rejected, coroutine.get_state());
}

/// `Coroutine::of(function () { yield $promise = new Promise(...); })`
/// whose promise settles itself with `settle` when waited on.
fn yields_waitable(
    settle: impl Fn(&Promise) -> Throws<()> + Send + Sync + 'static,
) -> Arc<Coroutine> {
    let promise = waiting(settle).to_value_ref();
    Coroutine::of(move |co| async move {
        co.yield_(promise).await?;
        Ok(())
    })
}

#[test]
fn testWaitShouldResolveChainedCoroutines() {
    let promisor = || yields_waitable(|promise| promise.resolve(int(1)));
    let promisor_callback = || callback(move |_| Ok(promisor().to_value()));

    let promise = promisor()
        .then(Some(promisor_callback()), None)
        .then(Some(promisor_callback()), None);

    assert_same(&int(1), &promise.wait(true).unwrap());
}

#[test]
fn testWaitShouldHandleIntermediateErrors() {
    let promise = yields_waitable(|promise| promise.resolve(int(1)))
        .then(
            Some(callback(|_| {
                Ok(yields_waitable(|promise| promise.reject(exc("Exception", ""))).to_value())
            })),
            None,
        )
        .otherwise(callback(|error| {
            assert!(!matches!(error, Value::Null), "Error did not propagate.");
            Ok(int(3))
        }));

    assert_same(&int(3), &promise.wait(true).unwrap());
}

/// A promise whose `then()` gives itself, and that counts its
/// cancellations.
struct SelfPromise {
    this: Weak<Self>,
    cancelled: Shared<i64>,
}

impl fmt::Debug for SelfPromise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SelfPromise")
    }
}

impl PromiseInterface for SelfPromise {
    fn then(&self, _on_fulfilled: Option<Callback>, _on_rejected: Option<Callback>) -> PromiseRef {
        self.this.upgrade().unwrap()
    }

    fn otherwise(&self, _on_rejected: Callback) -> PromiseRef {
        self.then(None, None)
    }

    fn get_state(&self) -> State {
        State::Pending
    }

    fn resolve(&self, _value: Value) -> Throws<()> {
        Ok(())
    }

    fn reject(&self, _reason: Value) -> Throws<()> {
        Ok(())
    }

    fn cancel(&self) -> Throws<()> {
        self.cancelled.update(|n| *n += 1);
        Ok(())
    }

    fn wait(&self, _unwrap: bool) -> Throws<Value> {
        Ok(Value::Null)
    }

    fn to_value(&self) -> Value {
        Value::Object(self.this.upgrade().unwrap())
    }
}

impl PhpObject for SelfPromise {
    fn class(&self) -> &'static str {
        "Mock_PromiseInterface"
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn instance_of(&self, class: &str) -> bool {
        class.trim_start_matches('\\') == "GuzzleHttp\\Promise\\PromiseInterface"
    }
}

#[test]
fn testCancelsCurrentPromiseOnce() {
    register_promise_type::<SelfPromise>();
    let cancelled = Shared::new(0);
    let promise = Arc::new_cyclic(|this| SelfPromise {
        this: this.clone(),
        cancelled: cancelled.clone(),
    });
    let value = promise.to_value();
    let coroutine = Coroutine::of(move |co| async move {
        co.yield_(value).await?;
        Ok(())
    });

    coroutine.cancel().unwrap();

    assert_eq!(State::Rejected, coroutine.get_state());
    assert_eq!(1, cancelled.get());
    assert_throws(
        coroutine.wait(true),
        "GuzzleHttp\\Promise\\CancellationException",
        "",
    );
}

#[test]
fn testCancelsPromiseYieldedDuringCancellation() {
    let promise = cancelling(|p| {
        p.reject(s("cancelled"))?;
        utils::queue().run()
    });
    let next = Promise::pending();
    let (first, second) = (promise.to_value_ref(), next.to_value_ref());
    let coroutine = Coroutine::of(move |co| async move {
        if co.yield_(first).await.is_err() {
            co.yield_(second).await?;
        }
        Ok(())
    });

    coroutine.cancel().unwrap();

    assert_eq!(State::Rejected, next.get_state());
    assert_eq!(State::Rejected, coroutine.get_state());
}
