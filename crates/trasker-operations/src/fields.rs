//! Reads the values of a request, before any step needs the store.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::RangeInclusive,
};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use trasker_domain::{
    ColorError, Edit, TextError,
    access::FormatError,
    events::{ContentHash, EventNumber},
    flow::LaneKeyError,
    work::{MetadataKeyError, MetadataValueError, TaskKeyError},
};
use trasker_protocol::{Call, Choice, Operation, TimeError};
use uuid::Uuid;

/// The maximum number of values in one list. The conditions of a filter are one
/// expression in `SQLite`, which refuses one that is too deep.
const MAX_LIST_VALUES: usize = 200;

/// The field with the identifier of an upload.
pub(crate) const UPLOAD: &str = "upload";

/// The field with the artifacts of a new object.
pub(crate) const ARTIFACTS: &str = "artifacts";

/// Builds the checked form of a request.
pub trait FromFields: Sized {
    /// The request that a client sends. It gives the operation and the reply, so
    /// no other code names the operation of these steps.
    type Call: Call;

    /// Takes each value from the request. `None` says that `fields` recorded a
    /// mistake. Read all values before the first `?`, so that the caller gets
    /// all mistakes together.
    fn from_fields(fields: &mut Fields) -> Option<Self>;
}

/// The reply to a checked request.
pub type ResponseTo<Q> = <<Q as FromFields>::Call as Call>::Response;

/// The values of a request that no one checked yet, and the mistakes in them.
#[derive(Debug, Default)]
pub struct Fields {
    values: Map<String, Value>,
    /// The values come from the query of a path, which contains only texts.
    are_texts: bool,
    mistakes: Vec<Mistake>,
}

/// A field with a wrong format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mistake {
    field: String,
    problem: Problem,
}

/// What is wrong with a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    message: String,
    /// The limit and the actual size, if the value is above its limit.
    size: Option<(usize, usize)>,
}

impl Fields {
    /// Starts to read a request.
    #[must_use]
    pub fn new(values: Map<String, Value>) -> Self {
        Self {
            values,
            ..Self::default()
        }
    }

    /// Starts to read a request that is in the query of a path. Each value is a
    /// text, or a list of texts.
    #[must_use]
    pub fn from_query(values: Map<String, Value>) -> Self {
        Self {
            values,
            are_texts: true,
            ..Self::default()
        }
    }

    /// The hash of an operation and of the values that no one read yet. The
    /// order of the names in the JSON has no effect, because the map sorts them.
    ///
    /// A caller that repeats a command sends its file again, and then the
    /// identifier of the upload is different. So it is not a part of the content,
    /// also for the artifacts of a new object. The hash of the file in
    /// `content_hash` is.
    pub(crate) fn content_hash(&self, operation: Operation) -> ContentHash {
        let mut hash = Sha256::new();
        let mut values = self.values.clone();

        values.remove(UPLOAD);

        if let Some(Value::Array(artifacts)) = values.get_mut(ARTIFACTS) {
            for artifact in artifacts.iter_mut().filter_map(Value::as_object_mut) {
                artifact.remove(UPLOAD);
            }
        }

        hash.update(operation.entry().path);
        // A path cannot contain a line break, so it always ends here.
        hash.update("\n");
        hash.update(Value::Object(values).to_string());

        ContentHash::new(hash.finalize().into())
    }

    /// Reads all values of a request, and gives all its mistakes together.
    ///
    /// # Errors
    ///
    /// Fails if a value is missing or wrong, and if no one read a value.
    pub fn read<T: FromFields>(mut self) -> Result<T, Mistakes> {
        let request = T::from_fields(&mut self);

        self.refuse_unread();

        match request {
            Some(request) if self.mistakes.is_empty() => Ok(request),
            _ => Err(Mistakes(self.mistakes)),
        }
    }

    /// Refuses all values, for a request that has none.
    ///
    /// # Errors
    ///
    /// Fails if the request has a value.
    pub fn read_nothing(mut self) -> Result<(), Mistakes> {
        self.refuse_unread();

        if self.mistakes.is_empty() {
            Ok(())
        } else {
            Err(Mistakes(self.mistakes))
        }
    }

    fn refuse_unread(&mut self) {
        for (field, _) in std::mem::take(&mut self.values) {
            self.refuse(&field, Problem::new("is not known"));
        }
    }

    /// A text that the request must have.
    pub fn required<T, E: Into<Problem>>(
        &mut self,
        field: &str,
        check: impl FnOnce(String) -> Result<T, E>,
    ) -> Option<T> {
        let value = self.optional(field, check)?;

        if value.is_none() {
            self.refuse(field, Problem::new("is missing"));
        }

        value
    }

    /// The identifier of an object, in the field with the name of its type.
    pub fn identifier<T>(&mut self, object: &str, new: impl FnOnce(Uuid) -> T) -> Option<T> {
        self.required(object, |text| {
            identifier_of(&format!("a {object}"), &text, new)
        })
    }

    /// An identifier that the request can have. `object` is for the message, such
    /// as `an artifact`.
    pub fn optional_identifier<T>(
        &mut self,
        field: &str,
        object: &str,
        new: impl FnOnce(Uuid) -> T,
    ) -> Option<Option<T>> {
        self.optional(field, |text| identifier_of(object, &text, new))
    }

    /// A text that the request can have. The outer `None` says that it is
    /// wrong, and the inner one that it is absent.
    pub fn optional<T, E: Into<Problem>>(
        &mut self,
        field: &str,
        check: impl FnOnce(String) -> Result<T, E>,
    ) -> Option<Option<T>> {
        let checked = match self.values.remove(field) {
            None | Some(Value::Null) => return Some(None),
            Some(Value::String(text)) => check(text).map_err(Into::into),
            Some(_) => Err(Problem::new("must be one text")),
        };

        match checked {
            Ok(value) => Some(Some(value)),
            Err(problem) => {
                self.refuse(field, problem);
                None
            }
        }
    }

    /// What a change does with a text that the object does not need. `null`
    /// removes it, and an absent field changes nothing.
    pub fn edit<T, E: Into<Problem>>(
        &mut self,
        field: &str,
        check: impl FnOnce(String) -> Result<T, E>,
    ) -> Option<Edit<T>> {
        let is_present = self.has(field);

        Some(match self.optional(field, check)? {
            Some(value) => Edit::Set(value),
            None if is_present => Edit::Clear,
            None => Edit::Keep,
        })
    }

    /// Refuses `null` in a change, for a value that the object always needs.
    /// Without this, a caller could think that the value is gone.
    pub fn refuse_removal(&mut self, field: &str) {
        if self.values.get(field).is_some_and(Value::is_null) {
            self.refuse(field, Problem::new("cannot be removed"));
        }
    }

    /// The version of a task that the caller read. A change must have it.
    pub fn version(&mut self) -> Option<EventNumber> {
        let version = self.optional_version()?;

        if version.is_none() {
            self.refuse("version", Problem::new("is missing"));
        }

        version
    }

    /// The same for a change that does not need the version. The outer `None`
    /// says that it is wrong, and the inner one that it is absent.
    pub fn optional_version(&mut self) -> Option<Option<EventNumber>> {
        const FIELD: &str = "version";

        let number = match self.values.remove(FIELD) {
            None | Some(Value::Null) => return Some(None),
            Some(value) => value.as_i64().filter(|number| *number > 0),
        };

        if number.is_none() {
            self.refuse(
                FIELD,
                Problem::new("must be a number above 0, copied from the task"),
            );
        }

        number.map(EventNumber::new).map(Some)
    }

    /// One of the values of a fixed list. The mistake names all of them.
    pub fn one_of<T: Choice>(&mut self, field: &str) -> Option<Option<T>> {
        self.optional(field, |text| choice_from(&text))
    }

    /// The same for a value that the request must have.
    pub fn required_one_of<T: Choice>(&mut self, field: &str) -> Option<T> {
        self.required(field, |text| choice_from(&text))
    }

    /// The same for a field that can repeat.
    pub fn some_of<T: Choice>(&mut self, field: &str) -> Option<Vec<T>> {
        self.list(field, |text| choice_from(&text))
    }

    /// Adds a value that the path of the request contains.
    pub fn add_from_path(&mut self, field: &str, value: String) {
        let replaced = self.values.insert(field.to_owned(), value.into());

        if replaced.is_some() {
            self.refuse(field, Problem::new("is a part of the path, so remove it"));
        }
    }

    /// A choice that is off if the request does not have it.
    pub fn choice(&mut self, field: &str) -> Option<bool> {
        self.optional_choice(field).map(Option::unwrap_or_default)
    }

    /// The same if an absent choice is different from `false`. The outer `None`
    /// says that it is wrong, and the inner one that it is absent.
    pub fn optional_choice(&mut self, field: &str) -> Option<Option<bool>> {
        let choice = match self.values.remove(field) {
            None | Some(Value::Null) => return Some(None),
            Some(Value::Bool(choice)) => Some(choice),
            Some(Value::String(text)) if self.are_texts => text.parse().ok(),
            Some(_) => None,
        };

        if choice.is_none() {
            self.refuse(field, Problem::new("must be true or false"));
        }

        choice.map(Some)
    }

    /// A number inside its limits. The outer `None` says that it is wrong, and
    /// the inner one that it is absent.
    pub fn number(&mut self, field: &str, permitted: RangeInclusive<u32>) -> Option<Option<u32>> {
        let number = match self.values.remove(field) {
            None | Some(Value::Null) => return Some(None),
            Some(Value::Number(number)) => number.as_u64(),
            Some(Value::String(text)) if self.are_texts => text.parse().ok(),
            Some(_) => None,
        };
        let number = number
            .and_then(|number| u32::try_from(number).ok())
            .filter(|number| permitted.contains(number));

        if number.is_none() {
            let (first, last) = permitted.into_inner();

            self.refuse(
                field,
                Problem::new(format!("must be a number from {first} to {last}")),
            );
        }

        number.map(Some)
    }

    /// The texts of a field that can repeat. One text is a list of one, because
    /// the query of a path cannot show the difference.
    pub fn list<T, E: Into<Problem>>(
        &mut self,
        field: &str,
        check: impl Fn(String) -> Result<T, E>,
    ) -> Option<Vec<T>> {
        let values = match self.values.remove(field) {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(values)) => values,
            Some(value) => vec![value],
        };

        if values.len() > MAX_LIST_VALUES {
            self.refuse(field, Problem::too_many(MAX_LIST_VALUES, values.len()));

            return None;
        }

        let checked: Result<Vec<_>, _> = values
            .into_iter()
            .map(|value| match value {
                Value::String(text) => check(text).map_err(Into::into),
                _ => Err(Problem::new("must be a list of texts")),
            })
            .collect();

        checked.map_err(|problem| self.refuse(field, problem)).ok()
    }

    /// The objects of a field that can repeat. `read` gets the values of each one.
    /// A mistake names the place of the object, such as `artifacts.0.title`.
    pub(crate) fn objects<T>(
        &mut self,
        field: &str,
        read: impl Fn(&mut Self) -> Option<T>,
    ) -> Option<Vec<T>> {
        let values = match self.values.remove(field) {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(values)) => values,
            Some(_) => {
                self.refuse(field, Problem::new("must be a list of objects"));

                return None;
            }
        };

        if values.len() > MAX_LIST_VALUES {
            self.refuse(field, Problem::too_many(MAX_LIST_VALUES, values.len()));

            return None;
        }

        let mistakes_before = self.mistakes.len();
        let mut objects = Vec::new();

        for (index, value) in values.into_iter().enumerate() {
            let place = format!("{field}.{index}");
            let Value::Object(values) = value else {
                self.refuse(&place, Problem::new("must be an object"));

                continue;
            };
            let mut fields = Self::new(values);

            objects.extend(read(&mut fields));
            fields.refuse_unread();

            for Mistake { field, problem } in fields.mistakes {
                self.refuse(&format!("{place}.{field}"), problem);
            }
        }

        (self.mistakes.len() == mistakes_before).then_some(objects)
    }

    /// Says if the request has the field, also if its value is `null`.
    pub(crate) fn has(&self, field: &str) -> bool {
        self.values.contains_key(field)
    }

    /// An object whose names the caller selects, such as metadata. A name with
    /// `null` has no value. An absent field is an empty object.
    pub fn entries<K: Ord, V, E: Into<Problem>>(
        &mut self,
        field: &str,
        check_name: impl Fn(String) -> Result<K, E>,
        check_value: impl Fn(Value) -> Result<V, Problem>,
    ) -> Option<BTreeMap<K, Option<V>>> {
        let values = match self.values.remove(field) {
            None | Some(Value::Null) => return Some(BTreeMap::new()),
            Some(Value::Object(values)) => values,
            Some(_) => {
                self.refuse(field, Problem::new("must be an object"));

                return None;
            }
        };
        let mistakes_before = self.mistakes.len();
        let mut entries = BTreeMap::new();

        for (name, value) in values {
            let place = format!("{field}.{name}");
            let value = match value {
                Value::Null => Ok(None),
                value => check_value(value).map(Some),
            };

            match (check_name(name).map_err(Into::into), value) {
                (Ok(name), Ok(value)) => {
                    entries.insert(name, value);
                }
                (name, value) => {
                    for problem in [name.err(), value.err()].into_iter().flatten() {
                        self.refuse(&place, problem);
                    }
                }
            }
        }

        (self.mistakes.len() == mistakes_before).then_some(entries)
    }

    /// Records a mistake.
    pub(crate) fn refuse(&mut self, field: &str, problem: Problem) {
        self.mistakes.push(Mistake {
            field: field.to_owned(),
            problem,
        });
    }
}

fn identifier_of<T>(object: &str, text: &str, new: impl FnOnce(Uuid) -> T) -> Result<T, Problem> {
    Uuid::try_parse(text)
        .map(new)
        .map_err(|_| Problem::new(format!("must be the identifier of {object}")))
}

fn choice_from<T: Choice>(text: &str) -> Result<T, Problem> {
    T::from_name(text).ok_or_else(|| {
        let names: Vec<_> = T::ALL.iter().map(|choice| choice.name()).collect();

        Problem::new(format!("must be one of these: {}", names.join(", ")))
    })
}

/// All mistakes in the format of one request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mistakes(Vec<Mistake>);

impl Mistakes {
    /// A mistake that only the facts of the store can show.
    pub(crate) fn one(field: &str, problem: Problem) -> Self {
        Self(vec![Mistake {
            field: field.to_owned(),
            problem,
        }])
    }

    /// The names of the wrong fields.
    #[must_use]
    pub fn fields(&self) -> BTreeSet<&str> {
        self.0
            .iter()
            .map(|mistake| mistake.field.as_str())
            .collect()
    }

    /// Says if each mistake is a value above its limit.
    pub(crate) fn are_all_sizes(&self) -> bool {
        self.0.iter().all(|mistake| mistake.problem.size.is_some())
    }

    pub(crate) fn details(&self) -> Value {
        self.0
            .iter()
            .map(|Mistake { field, problem }| match problem.size {
                Some((limit, actual)) => json!({
                    "field": field,
                    "problem": problem.message,
                    "limit": limit,
                    "actual": actual,
                }),
                None => json!({"field": field, "problem": problem.message}),
            })
            .collect()
    }
}

impl fmt::Display for Mistakes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, Mistake { field, problem }) in self.0.iter().enumerate() {
            if index > 0 {
                formatter.write_str("; ")?;
            }

            write!(formatter, "{field} {}", problem.message)?;
        }

        Ok(())
    }
}

impl Problem {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            size: None,
        }
    }

    fn too_many(limit: usize, actual: usize) -> Self {
        Self {
            message: format!("has {actual} values, and the maximum is {limit}"),
            size: Some((limit, actual)),
        }
    }
}

impl From<TextError> for Problem {
    fn from(error: TextError) -> Self {
        let size = match error {
            TextError::TooLong { limit, actual } | TextError::TooManyBytes { limit, actual } => {
                Some((limit, actual))
            }
            TextError::Empty
            | TextError::Nul
            | TextError::ControlCharacter
            | TextError::OuterSpace => None,
        };

        Self {
            message: error.to_string(),
            size,
        }
    }
}

impl From<ColorError> for Problem {
    fn from(error: ColorError) -> Self {
        Self::new(error.to_string())
    }
}

impl From<MetadataKeyError> for Problem {
    fn from(error: MetadataKeyError) -> Self {
        let size = match error {
            MetadataKeyError::TooLong { limit, actual } => Some((limit, actual)),
            MetadataKeyError::Empty | MetadataKeyError::WrongCharacter => None,
        };

        Self {
            message: error.to_string(),
            size,
        }
    }
}

impl From<MetadataValueError> for Problem {
    fn from(error: MetadataValueError) -> Self {
        let size = match error {
            MetadataValueError::TooManyBytes { limit, actual } => Some((limit, actual)),
            MetadataValueError::Empty | MetadataValueError::Nul | MetadataValueError::NotExact => {
                None
            }
        };

        Self {
            message: error.to_string(),
            size,
        }
    }
}

impl From<FormatError> for Problem {
    fn from(error: FormatError) -> Self {
        Self {
            message: error.to_string(),
            size: error.excess(),
        }
    }
}

impl From<LaneKeyError> for Problem {
    fn from(error: LaneKeyError) -> Self {
        Self::new(error.to_string())
    }
}

impl From<TaskKeyError> for Problem {
    fn from(error: TaskKeyError) -> Self {
        Self::new(error.to_string())
    }
}

impl From<TimeError> for Problem {
    fn from(error: TimeError) -> Self {
        Self::new(error.to_string())
    }
}
