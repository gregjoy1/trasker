//! The JSON form of metadata. The store, the events and the API share it,
//! because it is only the values of other programs, and no name of the domain.

use std::collections::BTreeMap;

use serde_json::{Map, Value};
use trasker_domain::{
    events::Replaced,
    work::{Metadata, MetadataKey, MetadataValue, MetadataValueRef},
};

use crate::fields::Problem;

pub(crate) fn value_to_json(value: &MetadataValue) -> Value {
    match value.get() {
        MetadataValueRef::Text(text) => text.into(),
        MetadataValueRef::Integer(number) => number.into(),
        MetadataValueRef::Decimal(number) => number.into(),
        MetadataValueRef::Truth(value) => value.into(),
    }
}

pub(crate) fn value_from_json(value: Value) -> Result<MetadataValue, Problem> {
    let wrong_type = || Problem::new("must be a text, a number, true or false");

    match value {
        Value::String(text) => Ok(MetadataValue::text(text)?),
        Value::Bool(value) => Ok(MetadataValue::truth(value)),
        Value::Number(number) => match number.as_i64() {
            Some(number) => Ok(MetadataValue::integer(number)),
            None => Ok(MetadataValue::decimal(
                number.as_f64().ok_or_else(wrong_type)?,
            )?),
        },
        Value::Null | Value::Array(_) | Value::Object(_) => Err(wrong_type()),
    }
}

pub(crate) fn to_json(metadata: &Metadata) -> Map<String, Value> {
    metadata
        .iter()
        .map(|(key, value)| (key.to_string(), value_to_json(value)))
        .collect()
}

/// Reads stored metadata. `None` says that no version of trasker writes it.
pub(crate) fn from_json(values: Map<String, Value>) -> Option<Metadata> {
    let values: Option<_> = values
        .into_iter()
        .map(|(key, value)| Some((MetadataKey::new(key).ok()?, value_from_json(value).ok()?)))
        .collect();

    Metadata::new(values?).ok()
}

/// The old and the new values of the keys that changed. An empty key is `null`.
pub(crate) fn changes_to_json(
    changes: &BTreeMap<MetadataKey, Replaced<Option<MetadataValue>>>,
) -> Replaced<BTreeMap<String, Value>> {
    let values = |select: fn(&Replaced<Option<MetadataValue>>) -> &Option<MetadataValue>| {
        changes
            .iter()
            .map(|(key, change)| {
                let value = select(change).as_ref().map_or(Value::Null, value_to_json);

                (key.to_string(), value)
            })
            .collect()
    };

    Replaced {
        old: values(|change| &change.old),
        new: values(|change| &change.new),
    }
}

/// Reads one stored value of a change.
#[expect(
    clippy::option_option,
    reason = "the outer `None` is a wrong value, and the inner one an empty key"
)]
pub(crate) fn optional_from_json(value: Value) -> Option<Option<MetadataValue>> {
    match value {
        Value::Null => Some(None),
        value => value_from_json(value).ok().map(Some),
    }
}
