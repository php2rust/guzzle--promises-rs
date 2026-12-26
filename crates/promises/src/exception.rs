//! Port of RejectionException.php, AggregateException.php and
//! CancellationException.php, with the PHP exception objects that promises
//! carry.
//!
//! A promise is rejected with any PHP value, and a callback "throws" by
//! returning `Err` with the thrown value. A thrown value is an exception
//! object: an [`Exception`] here, or any other [`PhpObject`] that is an
//! `instanceof \Throwable`.
//!
//! Upstream: guzzlehttp/promises src/RejectionException.php src/AggregateException.php src/CancellationException.php

use std::any::Any;
use std::fmt;

use php2rs_compatibility_tools::value::value::new_object;
use php2rs_compatibility_tools::value::{PhpArray, PhpObject, PhpString, Thrown, Value, json};

/// What a callback returns: `Ok` with its value, or `Err` with the value it
/// threw (an exception object).
pub type Throws<T> = Result<T, Value>;

/// `GuzzleHttp\Promise\RejectionException`.
pub const REJECTION_EXCEPTION: &str = "GuzzleHttp\\Promise\\RejectionException";
/// `GuzzleHttp\Promise\AggregateException`.
pub const AGGREGATE_EXCEPTION: &str = "GuzzleHttp\\Promise\\AggregateException";
/// `GuzzleHttp\Promise\CancellationException`.
pub const CANCELLATION_EXCEPTION: &str = "GuzzleHttp\\Promise\\CancellationException";

/// The parents of PHP's built-in exception classes, nearest first.
const BUILT_IN: &[(&str, &[&str])] = &[
    ("Exception", &[]),
    ("Error", &[]),
    ("ErrorException", &["Exception"]),
    ("LogicException", &["Exception"]),
    ("BadFunctionCallException", &["LogicException", "Exception"]),
    (
        "BadMethodCallException",
        &["BadFunctionCallException", "LogicException", "Exception"],
    ),
    ("DomainException", &["LogicException", "Exception"]),
    ("InvalidArgumentException", &["LogicException", "Exception"]),
    ("LengthException", &["LogicException", "Exception"]),
    ("OutOfRangeException", &["LogicException", "Exception"]),
    ("RuntimeException", &["Exception"]),
    ("OutOfBoundsException", &["RuntimeException", "Exception"]),
    ("OverflowException", &["RuntimeException", "Exception"]),
    ("RangeException", &["RuntimeException", "Exception"]),
    ("UnderflowException", &["RuntimeException", "Exception"]),
    (
        "UnexpectedValueException",
        &["RuntimeException", "Exception"],
    ),
    ("TypeError", &["Error"]),
    ("ArgumentCountError", &["TypeError", "Error"]),
    ("ValueError", &["Error"]),
    ("ArithmeticError", &["Error"]),
    ("DivisionByZeroError", &["ArithmeticError", "Error"]),
    (REJECTION_EXCEPTION, &["RuntimeException", "Exception"]),
    (
        AGGREGATE_EXCEPTION,
        &[REJECTION_EXCEPTION, "RuntimeException", "Exception"],
    ),
    (
        CANCELLATION_EXCEPTION,
        &[REJECTION_EXCEPTION, "RuntimeException", "Exception"],
    ),
];

fn normalize(class: &str) -> &str {
    class.trim_start_matches('\\')
}

/// A PHP exception object: its class, the classes and interfaces it is an
/// instance of, its message, code and previous exception, and the reason
/// of a `RejectionException`.
pub struct Exception {
    class: String,
    parents: Vec<String>,
    message: PhpString,
    code: i64,
    previous: Option<Value>,
    reason: Option<Value>,
}

impl fmt::Debug for Exception {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Exception")
            .field("class", &self.class)
            .field("message", &self.message)
            .finish_non_exhaustive()
    }
}

impl Exception {
    /// `new $class($message)`. The parents of PHP's built-in exception
    /// classes and of this package's are known; any other class is a
    /// direct `\Exception` subclass unless [`Self::with_parents`] says
    /// otherwise.
    pub fn new(class: &str, message: impl Into<PhpString>) -> Self {
        let class = normalize(class).to_owned();
        let parents = BUILT_IN
            .iter()
            .find(|(name, _)| *name == class)
            .map_or_else(
                || vec!["Exception".to_owned()],
                |(_, parents)| parents.iter().map(|p| (*p).to_owned()).collect(),
            );
        Self {
            class,
            parents,
            message: message.into(),
            code: 0,
            previous: None,
            reason: None,
        }
    }

    /// The classes and interfaces this one extends or implements, nearest
    /// first (their own parents are not added).
    #[must_use]
    pub fn with_parents(mut self, parents: &[&str]) -> Self {
        self.parents = parents.iter().map(|p| normalize(p).to_owned()).collect();
        self
    }

    /// The exception's code.
    #[must_use]
    pub const fn with_code(mut self, code: i64) -> Self {
        self.code = code;
        self
    }

    /// The previous exception (`$previous`).
    #[must_use]
    pub fn with_previous(mut self, previous: Value) -> Self {
        self.previous = Some(previous);
        self
    }

    /// The exception as a PHP value.
    pub fn into_value(self) -> Value {
        Value::Object(new_object(self))
    }

    /// `new RejectionException($reason, $description)`.
    pub fn rejection(reason: Value, description: Option<&[u8]>) -> Self {
        Self::rejection_of(REJECTION_EXCEPTION, reason, description)
    }

    /// `new CancellationException($reason)`.
    pub fn cancellation(reason: Value) -> Self {
        Self::rejection_of(CANCELLATION_EXCEPTION, reason, None)
    }

    /// `new AggregateException($msg, $reasons)`.
    pub fn aggregate(msg: &str, reasons: PhpArray) -> Self {
        let description = format!("{msg}; {} rejected promises", reasons.len());
        Self::rejection_of(
            AGGREGATE_EXCEPTION,
            Value::Array(reasons),
            Some(description.as_bytes()),
        )
    }

    fn rejection_of(class: &str, reason: Value, description: Option<&[u8]>) -> Self {
        let mut message = b"The promise was rejected".to_vec();
        if let Some(description) = description.filter(|d| !d.is_empty() && *d != b"0") {
            message.extend_from_slice(b" with reason: ");
            message.extend_from_slice(description);
        } else if let Some(text) = reason_string(&reason) {
            message.extend_from_slice(b" with reason: ");
            message.extend_from_slice(text.as_bytes());
        } else if let Some(json) = reason_json(&reason) {
            message.extend_from_slice(b" with reason: ");
            message.extend_from_slice(json.as_bytes());
        }
        let mut exception = Self::new(class, message);
        exception.reason = Some(reason);
        exception
    }

    /// `getMessage()`.
    pub const fn get_message(&self) -> &PhpString {
        &self.message
    }

    /// `getCode()`.
    pub const fn get_code(&self) -> i64 {
        self.code
    }

    /// `getPrevious()`.
    pub const fn get_previous(&self) -> Option<&Value> {
        self.previous.as_ref()
    }

    /// `getReason()` of a `RejectionException`.
    pub fn get_reason(&self) -> Value {
        self.reason.clone().unwrap_or_default()
    }
}

/// `$reason` as a string, for a string or a `\Stringable` object.
fn reason_string(reason: &Value) -> Option<PhpString> {
    match reason {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => o.to_php_string(),
        _ => None,
    }
}

/// `json_encode($reason, JSON_PRETTY_PRINT)` for a `\JsonSerializable`.
fn reason_json(reason: &Value) -> Option<PhpString> {
    let Value::Object(o) = reason else {
        return None;
    };
    if !o.instance_of("JsonSerializable") {
        return None;
    }
    let encoded = json::encode(reason, json::JSON_PRETTY_PRINT, 512).ok()?;
    encoded.json.map(PhpString::from)
}

impl PhpObject for Exception {
    fn class(&self) -> &str {
        &self.class
    }

    fn properties(&self) -> PhpArray {
        PhpArray::new()
    }

    fn instance_of(&self, class: &str) -> bool {
        let class = normalize(class);
        class == self.class || class == "Throwable" || self.parents.iter().any(|p| p == class)
    }

    fn methods(&self) -> Vec<String> {
        let mut methods = vec![
            "getMessage".to_owned(),
            "getCode".to_owned(),
            "getPrevious".to_owned(),
        ];
        if self.reason.is_some() {
            methods.push("getReason".to_owned());
        }
        methods
    }

    fn call_method(&self, name: &str, _arguments: &[Value]) -> Option<Result<Value, Thrown>> {
        match name.to_ascii_lowercase().as_str() {
            "getmessage" => Some(Ok(Value::String(self.message.clone()))),
            "getcode" => Some(Ok(Value::Int(self.code))),
            "getprevious" => Some(Ok(self.previous.clone().unwrap_or_default())),
            "getreason" if self.reason.is_some() => Some(Ok(self.get_reason())),
            _ => None,
        }
    }
}

/// `$value instanceof \Throwable`.
pub fn is_throwable(value: &Value) -> bool {
    matches!(value, Value::Object(o) if o.instance_of("Throwable"))
}

/// `$value instanceof $class`.
pub fn instance_of(value: &Value, class: &str) -> bool {
    matches!(value, Value::Object(o) if o.instance_of(class))
}

/// The [`Exception`] a value holds, if it is one.
pub fn as_exception(value: &Value) -> Option<&Exception> {
    match value {
        Value::Object(o) => (o.as_ref() as &dyn Any).downcast_ref(),
        _ => None,
    }
}

/// An exception that a PHP method or closure threw ([`Thrown`]) as an
/// exception object: the thrown one, or an [`Exception`] with its class,
/// message, code and previous exceptions when it was thrown without.
pub fn from_thrown(thrown: Thrown) -> Value {
    if let Some(object) = thrown.object {
        return Value::Object(object);
    }
    let mut exception = Exception::new(&thrown.class, thrown.message).with_code(thrown.code);
    if let Some(previous) = thrown.previous {
        exception = exception.with_previous(from_thrown(*previous));
    }
    exception.into_value()
}

/// `new \LogicException($message)` as a value.
pub fn logic_exception(message: impl Into<PhpString>) -> Value {
    Exception::new("LogicException", message).into_value()
}
