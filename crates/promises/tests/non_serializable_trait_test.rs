//! Port of tests/NonSerializableTraitTest.php.
//!
//! Upstream: guzzlehttp/promises tests/NonSerializableTraitTest.php

use php2rs_compatibility_tools::value::constants::Registry;
use php2rs_compatibility_tools::value::serialize::{Classes, Unserializer, try_serialize};
use php2rs_compatibility_tools::value::{PhpArray, Thrown, Value};
use php2rs_guzzle_promises::non_serializable_trait::allow_classes;
use php2rs_guzzle_promises::{
    Config, Coroutine, EachPromise, Promise, PromiseInterface, TaskQueue,
};

fn assert_logic_exception(thrown: &Thrown, message: &str) {
    assert_eq!(
        ("LogicException", message.as_bytes()),
        (thrown.class.as_str(), thrown.message.as_bytes())
    );
}

#[test]
fn testRuntimeObjectsCannotBeSerialized() {
    let coroutine = Coroutine::of(|co| async move {
        co.yield_(Promise::new(None, None).to_value()).await?;
        Ok(())
    });
    let each = EachPromise::new(&Value::Array(PhpArray::new()), Config::default()).unwrap();
    let objects = [
        (Promise::new(None, None).to_value(), Promise::CLASS),
        (Value::new_object(TaskQueue::new(false)), TaskQueue::CLASS),
        (coroutine.to_value(), Coroutine::CLASS),
        (Value::new_object(each), EachPromise::CLASS),
    ];
    for (object, class) in objects {
        let thrown = try_serialize(&object).unwrap_err();
        assert_logic_exception(&thrown, &format!("{class} should never be serialized"));
    }
}

#[test]
fn testRuntimeObjectsCannotBeUnserialized() {
    let mut classes = Classes::new();
    allow_classes(&mut classes);
    let constants = Registry::default();
    let of_provider = [
        Promise::CLASS,
        TaskQueue::CLASS,
        Coroutine::CLASS,
        EachPromise::CLASS,
    ];
    for class in of_provider {
        let data = format!("O:{}:\"{class}\":0:{{}}", class.len());
        let thrown = Unserializer::new(&classes, &constants)
            .unserialize(data.as_bytes())
            .unwrap_err();
        assert_logic_exception(&thrown, &format!("{class} should never be unserialized"));
    }
}
