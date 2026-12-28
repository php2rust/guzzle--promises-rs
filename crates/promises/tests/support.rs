//! Shared test helpers, and ports of the fixture classes Thennable.php,
//! NotPromiseInstance.php, Thing1.php and Thing2.php.
//!
//! Upstream: guzzlehttp/promises tests/Thennable.php tests/NotPromiseInstance.php tests/Thing1.php tests/Thing2.php tests/PropertyHelper.php

#![allow(dead_code, reason = "each test module uses a part of the helpers")]

use std::sync::{Arc, Mutex, Weak};
use std::{fmt, ptr};

use php2rs_compatibility_tools::value as php_value;
use php2rs_compatibility_tools::value::object::Closure;
use php2rs_compatibility_tools::value::{PhpArray, PhpObject, PhpString, Thrown, Value};
use php2rs_guzzle_promises::exception::{self, Exception};
use php2rs_guzzle_promises::{
    Callback, Promise, PromiseInterface, PromiseRef, State, Throws, callback, register_promise_type,
};

/// A PHP string value.
pub fn s(text: &str) -> Value {
    Value::from(text)
}

/// A PHP int value.
pub const fn int(i: i64) -> Value {
    Value::Int(i)
}

/// `new $class($message)` as a value.
pub fn exc(class: &str, message: &str) -> Value {
    Exception::new(class, message).into_value()
}

/// The class of an exception value.
pub fn class_of(value: &Value) -> String {
    match value {
        Value::Object(o) => o.class().to_owned(),
        _ => panic!("not an object: {value:?}"),
    }
}

/// `$e->getMessage()`.
pub fn message(value: &Value) -> String {
    match value {
        Value::Object(o) => match o.call_method("getMessage", &[]) {
            Some(Ok(Value::String(m))) => String::from_utf8_lossy(m.as_bytes()).into_owned(),
            other => panic!("no message: {other:?}"),
        },
        _ => panic!("not an object: {value:?}"),
    }
}

/// `$e->getReason()` of a `RejectionException`.
pub fn reason(value: &Value) -> Value {
    exception::as_exception(value).map_or_else(
        || panic!("not a rejection: {value:?}"),
        Exception::get_reason,
    )
}

/// `expectException($class)` + `expectExceptionMessage($message)`: the
/// result threw an instance of `class` whose message contains `message`.
#[track_caller]
pub fn assert_throws<T: fmt::Debug>(result: Throws<T>, class: &str, message_part: &str) -> Value {
    let error = result.expect_err("expected an exception");
    assert!(
        exception::instance_of(&error, class),
        "expected {class}, got {}",
        class_of(&error)
    );
    let m = message(&error);
    assert!(
        m.contains(message_part),
        "message {m:?} lacks {message_part:?}"
    );
    error
}

/// `assertSame($a, $b)` on PHP values.
#[track_caller]
pub fn assert_same(expected: &Value, actual: &Value) {
    assert!(
        expected.identical(actual),
        "expected {expected:?}, got {actual:?}"
    );
}

/// A variable that closures share by reference (`use (&$x)`).
#[derive(Clone, Default)]
pub struct Shared<T>(Arc<Mutex<T>>);

impl<T: Clone> Shared<T> {
    pub fn new(value: T) -> Self {
        Self(Arc::new(Mutex::new(value)))
    }

    pub fn get(&self) -> T {
        self.0.lock().unwrap().clone()
    }

    pub fn set(&self, value: T) {
        *self.0.lock().unwrap() = value;
    }

    pub fn update(&self, f: impl FnOnce(&mut T)) {
        f(&mut self.0.lock().unwrap());
    }
}

impl Shared<Vec<Value>> {
    pub fn push(&self, value: Value) {
        self.0.lock().unwrap().push(value);
    }
}

/// A callback that records its argument in `into` and returns null.
pub fn record(into: &Shared<Vec<Value>>) -> Callback {
    let into = into.clone();
    callback(move |v| {
        into.push(v);
        Ok(Value::Null)
    })
}

/// A callback that records its argument in `into` (as `$x = $v`).
pub fn store(into: &Shared<Value>) -> Callback {
    let into = into.clone();
    callback(move |v| {
        into.set(v);
        Ok(Value::Null)
    })
}

/// A callback returning `value`.
pub fn returns(value: Value) -> Callback {
    callback(move |_| Ok(value.clone()))
}

/// A callback that throws `error`.
pub fn throws(error: Value) -> Callback {
    callback(move |_| Err(error.clone()))
}

/// `new Promise(function () use (&$p) { ... })`: a promise whose wait
/// function gets the promise.
pub fn waiting(f: impl Fn(&Promise) -> Throws<()> + Send + Sync + 'static) -> Arc<Promise> {
    Promise::with_self(Some(f), None::<fn(&Promise) -> Throws<()>>)
}

/// `new Promise(null, function () use (&$p) { ... })`.
pub fn cancelling(f: impl Fn(&Promise) -> Throws<()> + Send + Sync + 'static) -> Arc<Promise> {
    Promise::with_self(None::<fn(&Promise) -> Throws<()>>, Some(f))
}

/// `$promise` as a `PromiseRef`.
pub fn r(promise: &Arc<Promise>) -> PromiseRef {
    Arc::clone(promise) as PromiseRef
}

/// Whether two promises are the same instance.
pub fn same(a: &PromiseRef, b: &PromiseRef) -> bool {
    ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b))
}

/// `$value instanceof $class` for a promise.
pub fn is_a(promise: &PromiseRef, class: &str) -> bool {
    promise.instance_of(class)
}

/// The methods a PHP class declares.
fn methods(names: &[&str]) -> Vec<String> {
    names.iter().map(|m| (*m).to_owned()).collect()
}

/// Calls a PHP callable argument (`$res($value)`).
pub fn invoke(callable: &Value, value: Value) {
    if let Value::Object(o) = callable
        && let Some(closure) = o.downcast_ref::<Closure>()
    {
        closure.call(&[value]).unwrap();
    }
}

/// A PHP callable argument as a [`Callback`]: `null` stays `None`.
pub fn as_callback(callable: &Value) -> Option<Callback> {
    if matches!(callable, Value::Null) {
        return None;
    }
    let callable = callable.clone();
    Some(callback(move |v| {
        invoke(&callable, v);
        Ok(Value::Null)
    }))
}

/// `tests/Thennable.php`: an object with `then()` and `resolve()`, which
/// is no `PromiseInterface`.
pub struct Thennable {
    next_promise: Arc<Promise>,
}

impl fmt::Debug for Thennable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Thennable")
    }
}

impl Thennable {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            next_promise: Promise::pending(),
        })
    }

    pub fn resolve(&self, value: Value) -> Throws<()> {
        self.next_promise.resolve(value)
    }

    /// `$thennable->then($onFulfilled, $onRejected)`.
    pub fn then(
        &self,
        on_fulfilled: Option<Callback>,
        on_rejected: Option<Callback>,
    ) -> PromiseRef {
        self.next_promise.then(on_fulfilled, on_rejected)
    }

    pub fn value(this: &Arc<Self>) -> Value {
        Value::Object(Arc::clone(this) as Arc<dyn PhpObject>)
    }
}

impl PhpObject for Thennable {
    fn class(&self) -> &'static str {
        "GuzzleHttp\\Promise\\Tests\\Thennable"
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn methods(&self) -> Vec<String> {
        methods(&["then", "resolve"])
    }

    fn call_method(&self, name: &str, arguments: &[Value]) -> Option<Result<Value, Thrown>> {
        match name {
            "then" => {
                let res = arguments.first().and_then(as_callback);
                let rej = arguments.get(1).and_then(as_callback);
                Some(Ok(self.next_promise.then(res, rej).to_value()))
            }
            "resolve" => {
                let _ = self.resolve(arguments.first().cloned().unwrap_or_default());
                Some(Ok(Value::Null))
            }
            _ => None,
        }
    }
}

/// `tests/NotPromiseInstance.php`: a `PromiseInterface` of another class.
pub struct NotPromiseInstance {
    this: Weak<Self>,
    next_promise: Arc<Promise>,
}

impl fmt::Debug for NotPromiseInstance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NotPromiseInstance")
    }
}

impl NotPromiseInstance {
    pub fn new() -> Arc<Self> {
        register_promise_type::<Self>();
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            next_promise: Promise::pending(),
        })
    }
}

impl PromiseInterface for NotPromiseInstance {
    fn then(&self, on_fulfilled: Option<Callback>, on_rejected: Option<Callback>) -> PromiseRef {
        self.next_promise.then(on_fulfilled, on_rejected)
    }

    fn otherwise(&self, on_rejected: Callback) -> PromiseRef {
        self.then(Some(on_rejected), None)
    }

    fn get_state(&self) -> State {
        self.next_promise.get_state()
    }

    fn resolve(&self, value: Value) -> Throws<()> {
        self.next_promise.resolve(value)
    }

    fn reject(&self, reason: Value) -> Throws<()> {
        self.next_promise.reject(reason)
    }

    fn cancel(&self) -> Throws<()> {
        Ok(())
    }

    fn wait(&self, _unwrap: bool) -> Throws<Value> {
        Ok(Value::Null)
    }

    fn to_value(&self) -> Value {
        self.this
            .upgrade()
            .map_or(Value::Null, |p| Value::Object(p))
    }
}

impl PhpObject for NotPromiseInstance {
    fn class(&self) -> &'static str {
        "GuzzleHttp\\Promise\\Tests\\NotPromiseInstance"
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn instance_of(&self, class: &str) -> bool {
        matches!(
            class.trim_start_matches('\\'),
            "GuzzleHttp\\Promise\\Tests\\NotPromiseInstance"
                | "GuzzleHttp\\Promise\\Tests\\Thennable"
                | "GuzzleHttp\\Promise\\PromiseInterface"
        )
    }

    fn methods(&self) -> Vec<String> {
        methods(&[
            "then",
            "otherwise",
            "resolve",
            "reject",
            "wait",
            "cancel",
            "getState",
        ])
    }
}

/// `tests/Thing1.php`: a `\Stringable` object.
#[derive(Debug)]
pub struct Thing1(pub String);

impl PhpObject for Thing1 {
    fn class(&self) -> &'static str {
        "GuzzleHttp\\Promise\\Tests\\Thing1"
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn to_php_string(&self) -> Option<PhpString> {
        Some(PhpString::from(self.0.as_str()))
    }

    fn is_stringable(&self) -> bool {
        true
    }

    fn methods(&self) -> Vec<String> {
        methods(&["__toString"])
    }
}

/// `tests/Thing2.php`: a `\JsonSerializable` object.
#[derive(Debug)]
pub struct Thing2;

impl PhpObject for Thing2 {
    fn class(&self) -> &'static str {
        "GuzzleHttp\\Promise\\Tests\\Thing2"
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn instance_of(&self, class: &str) -> bool {
        matches!(
            class.trim_start_matches('\\'),
            "GuzzleHttp\\Promise\\Tests\\Thing2" | "JsonSerializable"
        )
    }

    fn json_serialize(&self) -> Option<Result<Value, Thrown>> {
        Some(Ok(Value::from("{}")))
    }
}

/// A thenable object of an anonymous class whose `then()` runs `f` with
/// its two callables.
pub struct AnonymousThenable<F>(pub F);

impl<F> fmt::Debug for AnonymousThenable<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("class@anonymous")
    }
}

impl<F> PhpObject for AnonymousThenable<F>
where
    F: Fn(Value, Value) -> Result<(), Thrown> + Send + Sync + 'static,
{
    fn class(&self) -> &'static str {
        "class@anonymous"
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn methods(&self) -> Vec<String> {
        methods(&["then"])
    }

    fn call_method(&self, name: &str, arguments: &[Value]) -> Option<Result<Value, Thrown>> {
        (name == "then").then(|| {
            (self.0)(
                arguments.first().cloned().unwrap_or_default(),
                arguments.get(1).cloned().unwrap_or_default(),
            )
            .map(|()| Value::Null)
        })
    }
}

/// An anonymous thenable as a value.
pub fn thenable(f: impl Fn(Value, Value) -> Result<(), Thrown> + Send + Sync + 'static) -> Value {
    Value::Object(Arc::new(AnonymousThenable(f)))
}

/// `$promise` as a PHP value, for a concrete promise.
pub trait ToValueRef {
    fn to_value_ref(&self) -> Value;
}

impl<T: PromiseInterface> ToValueRef for Arc<T> {
    fn to_value_ref(&self) -> Value {
        self.to_value()
    }
}

/// `$v.$suffix` for a string value.
pub fn concat(v: &Value, suffix: &str) -> Value {
    let mut text = match v {
        Value::String(t) => t.as_bytes().to_vec(),
        other => panic!("not a string: {other:?}"),
    };
    text.extend_from_slice(suffix.as_bytes());
    Value::from(PhpString::from(text))
}

/// A PHP list of values.
pub fn list(values: impl IntoIterator<Item = Value>) -> Value {
    let mut array = PhpArray::new();
    for value in values {
        let _ = array.push(value);
    }
    Value::from(array)
}

/// `$res` as strings, to compare with `assertSame([...], $res)`.
#[track_caller]
pub fn assert_strings(expected: &[&str], res: &Shared<Vec<Value>>) {
    let actual: Vec<String> = res
        .get()
        .iter()
        .map(|v| match v {
            Value::String(t) => String::from_utf8_lossy(t.as_bytes()).into_owned(),
            other => panic!("not a string: {other:?}"),
        })
        .collect();
    assert_eq!(expected, actual.as_slice());
}

/// A callback that pushes `$prefix.$v` to `res` and returns null.
pub fn log(res: &Shared<Vec<Value>>, prefix: &str) -> Callback {
    let res = res.clone();
    let prefix = prefix.to_owned();
    callback(move |v| {
        res.push(prefixed(&prefix, &v));
        Ok(Value::Null)
    })
}

/// `$prefix.$v` for a string value.
pub fn prefixed(prefix: &str, v: &Value) -> Value {
    match v {
        Value::String(t) => concat(&s(prefix), &String::from_utf8_lossy(t.as_bytes())),
        other => panic!("not a string: {other:?}"),
    }
}

/// A PHP array with string keys.
pub fn assoc(pairs: &[(&str, Value)]) -> Value {
    let mut array = PhpArray::new();
    for (key, value) in pairs {
        array.insert(*key, value.clone());
    }
    Value::from(array)
}

/// `$array[$key]`.
pub fn field(array: &PhpArray, key: &str) -> Value {
    array
        .get(&php_value::Key::from(PhpString::from(key)))
        .cloned()
        .unwrap_or_default()
}
