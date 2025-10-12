//! Runtime state of dialogue args, shared between Rust and the Boa context.
//!
//! Values live in [`Data`] (as `serde_json::Value`) rather than inside JS closures, so the
//! host can read them and detect changes made by `mut` args' setters.
//!
//! Change detection is pull-based: JS only runs synchronously inside `Runner` calls, so the
//! setter just records the change, and the host collects it afterwards with
//! [`ArgsState::take_changes`] (exposed as `Runner::take_arg_changes`).

use super::data::Data;
use dialogue::ArgType;

use boa_engine::property::PropertyDescriptor;
use boa_engine::{Context, JsNativeError, JsResult, JsValue, NativeFunction, js_string};
use indexmap::IndexMap;

use std::sync::{Arc, Mutex};

/// A change of a single `mut` arg, coalesced since the last [`ArgsState::take_changes`].
#[derive(Debug, Clone, PartialEq)]
pub struct ArgChange {
    pub key: String,
    /// The value at the previous `take_changes` (or at load time).
    pub old: serde_json::Value,
    /// The current value.
    pub new: serde_json::Value,
}

#[derive(Debug, Clone)]
struct ArgSlot {
    r#type: ArgType,
    mutable: bool,
    value: serde_json::Value,
}

#[derive(Debug, Default)]
pub struct ArgsState {
    slots: IndexMap<String, ArgSlot>,
    /// Keys changed since the last `take_changes`, with their value before the first change.
    /// Insertion order is the order in which keys were first changed.
    pending: IndexMap<String, serde_json::Value>,
}

impl ArgsState {
    pub(crate) fn insert(
        &mut self,
        key: String,
        r#type: ArgType,
        mutable: bool,
        value: serde_json::Value,
    ) {
        let value = normalize(&r#type, value);
        self.slots.insert(
            key,
            ArgSlot {
                r#type,
                mutable,
                value,
            },
        );
    }

    /// Current value of an arg.
    pub fn get(&self, key: &str) -> Option<&serde_json::Value> {
        self.slots.get(key).map(|slot| &slot.value)
    }

    /// All args and their current values.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &serde_json::Value)> {
        self.slots.iter().map(|(k, slot)| (k.as_str(), &slot.value))
    }

    /// Current values as a JSON object.
    pub fn to_json(&self) -> serde_json::Value {
        self.iter()
            .map(|(k, v)| (k.to_owned(), v.clone()))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    /// Whether there are changes not yet taken.
    pub fn has_changes(&self) -> bool {
        self.pending
            .iter()
            .any(|(key, old)| self.get(key).is_some_and(|new| new != old))
    }

    /// Returns the changes since the last call and clears them.
    ///
    /// Several assignments to the same key are coalesced into one change, and a key that was
    /// set back to its previous value is not reported.
    pub fn take_changes(&mut self) -> Vec<ArgChange> {
        std::mem::take(&mut self.pending)
            .into_iter()
            .filter_map(|(key, old)| {
                let new = self.get(&key)?.clone();
                (new != old).then_some(ArgChange { key, old, new })
            })
            .collect()
    }

    /// Sets args to values given by the host (a JSON object of some of the args).
    ///
    /// Any arg can be set, `mut` or not: `mut` only says whether the dialogue may change it.
    /// The values are type-checked like assignments from JS, and either all of them or none
    /// is set. They are not reported by [`ArgsState::take_changes`], since the host made them.
    pub(crate) fn set_from_host(&mut self, values: &serde_json::Value) -> Result<(), String> {
        let map = values.as_object().ok_or("args must be a JSON object")?;

        let mut validated = Vec::with_capacity(map.len());
        for (key, value) in map {
            let slot = self
                .slots
                .get(key)
                .ok_or_else(|| format!("arg '{key}' is not defined"))?;
            let value = json_to_arg(&slot.r#type, value)
                .map_err(|expected| format!("arg '{key}' expects {expected}, got {value}"))?;
            validated.push((key, value));
        }

        for (key, value) in validated {
            // The host's value overrides any change the dialogue has not reported yet.
            self.pending.shift_remove(key);
            self.slots.get_mut(key).expect("checked above").value = value;
        }
        Ok(())
    }

    /// Assigns a value from JS, type-checking it against the arg's declared type.
    fn set_from_js(&mut self, key: &str, value: &JsValue) -> JsResult<()> {
        let slot = self.slots.get_mut(key).ok_or_else(|| {
            JsNativeError::reference().with_message(format!("arg '{key}' is not defined"))
        })?;

        if !slot.mutable {
            return Err(JsNativeError::typ()
                .with_message(format!("arg '{key}' is not mutable"))
                .into());
        }

        let new = js_to_json(&slot.r#type, value).map_err(|expected| {
            JsNativeError::typ().with_message(format!(
                "arg '{key}' expects {expected}, got {}",
                value.type_of()
            ))
        })?;

        if new != slot.value {
            let old = std::mem::replace(&mut slot.value, new);
            self.pending.entry(key.to_owned()).or_insert(old);
        }
        Ok(())
    }

    /// Defines every arg as a global accessor property of `context` whose getter reads the
    /// value from `data`, so values set by the host are seen by JS. Mutable args also get a
    /// setter going through `data`; assigning to an immutable arg is ignored (or throws in
    /// strict mode), as for a read-only property.
    ///
    /// The accessors lock `data`, so JS must never be evaluated while `data` is locked (the
    /// `lines`/`self`/`prev`/`next` getters rely on the same rule).
    pub(crate) fn register_in_boa_context(
        &self,
        context: &mut Context,
        data: &Arc<Mutex<Data>>,
    ) -> JsResult<()> {
        for (key, slot) in &self.slots {
            Self::register_accessor(context, data.clone(), key, slot.mutable)?;
        }
        Ok(())
    }

    fn register_accessor(
        context: &mut Context,
        data: Arc<Mutex<Data>>,
        key: &str,
        mutable: bool,
    ) -> JsResult<()> {
        let data_for_getter = data.clone();
        let key_for_getter = key.to_owned();
        // SAFETY: the closure captures only `Arc<Mutex<Data>>` and `String`. Arg values are
        // stored as `serde_json::Value`, so no GC-managed value is captured.
        let getter = unsafe {
            NativeFunction::from_closure(move |_this, _args, _context| {
                let data = data_for_getter.lock().unwrap();
                Ok(data
                    .args
                    .get(&key_for_getter)
                    .map(json_to_js)
                    .unwrap_or_default())
            })
        };

        let mut descriptor = PropertyDescriptor::builder()
            .get(getter.to_js_function(context.realm()))
            .enumerable(true)
            .configurable(false);

        // Without a setter, an assignment is ignored in sloppy mode and throws in strict mode.
        if mutable {
            let key_for_setter = key.to_owned();
            // SAFETY: same as the getter.
            let setter = unsafe {
                NativeFunction::from_closure(move |_this, args, _context| {
                    let value = args.first().cloned().unwrap_or_default();
                    let mut data = data.lock().unwrap();
                    data.args.set_from_js(&key_for_setter, &value)?;
                    tracing::debug!("Arg '{key_for_setter}' set to {value:?}");
                    Ok(JsValue::undefined())
                })
            };
            descriptor = descriptor.set(setter.to_js_function(context.realm()));
        }
        let descriptor = descriptor.build();

        context
            .global_object()
            .define_property_or_throw(js_string!(key), descriptor, context)?;
        Ok(())
    }
}

/// Largest integer that a JS number represents exactly (`Number.MAX_SAFE_INTEGER`).
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

fn is_safe_integer(n: f64) -> bool {
    n.fract() == 0.0 && n.abs() <= MAX_SAFE_INTEGER
}

/// Canonical JSON form of a number, so that equal numbers compare equal regardless of how
/// they were written (`1`, `1.0`, a JS integer or a JS float): safe integers are stored as
/// integers, everything else as floats. Returns `None` for NaN and infinities.
fn number_from_f64(n: f64) -> Option<serde_json::Value> {
    if is_safe_integer(n) {
        Some(serde_json::Value::from(n as i64))
    } else {
        serde_json::Number::from_f64(n).map(serde_json::Value::Number)
    }
}

/// Normalizes a value given by the host (already validated by the JSON schema).
fn normalize(ty: &ArgType, value: serde_json::Value) -> serde_json::Value {
    match (ty, &value) {
        (ArgType::Number | ArgType::Integer, serde_json::Value::Number(n)) => n
            .as_i64()
            .map(serde_json::Value::from)
            .or_else(|| n.as_f64().and_then(number_from_f64))
            .unwrap_or(value),
        _ => value,
    }
}

/// Checks a JSON value from the host against `ty` and normalizes it. On mismatch, returns
/// the expected type name, as [`js_to_json`] does.
fn json_to_arg(ty: &ArgType, value: &serde_json::Value) -> Result<serde_json::Value, &'static str> {
    match ty {
        ArgType::Number => value
            .as_f64()
            .and_then(number_from_f64)
            .ok_or("a finite number"),
        ArgType::Integer => value
            .as_f64()
            .filter(|n| is_safe_integer(*n))
            .and_then(number_from_f64)
            .ok_or("a safe integer"),
        ArgType::Bool => value
            .as_bool()
            .map(serde_json::Value::Bool)
            .ok_or("a boolean"),
        ArgType::String => value
            .as_str()
            .map(|s| serde_json::Value::String(s.to_owned()))
            .ok_or("a string"),
    }
}

/// Converts a JS value to JSON according to `ty`. On mismatch, returns the expected type name.
fn js_to_json(ty: &ArgType, value: &JsValue) -> Result<serde_json::Value, &'static str> {
    match ty {
        ArgType::Number => value
            .as_number()
            .and_then(number_from_f64)
            .ok_or("a finite number"),
        ArgType::Integer => value
            .as_number()
            .filter(|n| is_safe_integer(*n))
            .and_then(number_from_f64)
            .ok_or("a safe integer"),
        ArgType::Bool => value
            .as_boolean()
            .map(serde_json::Value::Bool)
            .ok_or("a boolean"),
        ArgType::String => value
            .as_string()
            .map(|s| serde_json::Value::String(s.to_std_string_escaped()))
            .ok_or("a string"),
    }
}

/// Converts an arg value (always number/bool/string) to a JS value.
fn json_to_js(value: &serde_json::Value) -> JsValue {
    match value {
        serde_json::Value::Bool(b) => (*b).into(),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(i) => i.into(),
            None => n.as_f64().unwrap_or(f64::NAN).into(),
        },
        serde_json::Value::String(s) => js_string!(s.as_str()).into(),
        _ => JsValue::undefined(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state() -> ArgsState {
        let mut state = ArgsState::default();
        state.insert("count".into(), ArgType::Integer, true, json!(1));
        state.insert("ratio".into(), ArgType::Number, true, json!(1.0));
        state.insert("name".into(), ArgType::String, false, json!("a"));
        state
    }

    fn change(key: &str, old: serde_json::Value, new: serde_json::Value) -> ArgChange {
        ArgChange {
            key: key.into(),
            old,
            new,
        }
    }

    #[test]
    fn changes_are_coalesced_and_cleared() {
        let mut state = state();
        state.set_from_js("count", &2.into()).unwrap();
        state.set_from_js("count", &3.into()).unwrap();
        assert!(state.has_changes());
        assert_eq!(
            state.take_changes(),
            vec![change("count", json!(1), json!(3))]
        );
        assert!(!state.has_changes());
        assert!(state.take_changes().is_empty());
        assert_eq!(state.get("count"), Some(&json!(3)));
    }

    #[test]
    fn reverted_change_is_not_reported() {
        let mut state = state();
        state.set_from_js("count", &5.into()).unwrap();
        state.set_from_js("count", &1.into()).unwrap();
        assert!(!state.has_changes());
        assert!(state.take_changes().is_empty());
    }

    #[test]
    fn same_number_in_another_form_is_not_a_change() {
        let mut state = state();
        // `ratio` was given as `1.0`; JS `1` and `1.0` are the same number
        state.set_from_js("ratio", &1.into()).unwrap();
        state.set_from_js("ratio", &1.0.into()).unwrap();
        assert!(state.take_changes().is_empty());

        state.set_from_js("ratio", &0.5.into()).unwrap();
        assert_eq!(
            state.take_changes(),
            vec![change("ratio", json!(1), json!(0.5))]
        );
    }

    #[test]
    fn changes_keep_first_change_order() {
        let mut state = state();
        state.set_from_js("ratio", &2.into()).unwrap();
        state.set_from_js("count", &2.into()).unwrap();
        state.set_from_js("ratio", &3.into()).unwrap();
        let keys: Vec<_> = state.take_changes().into_iter().map(|c| c.key).collect();
        assert_eq!(keys, ["ratio", "count"]);
    }

    #[test]
    fn type_mismatch_is_rejected() {
        let mut state = state();
        assert!(state.set_from_js("count", &js_string!("x").into()).is_err());
        assert!(state.set_from_js("count", &1.5.into()).is_err());
        assert!(state.set_from_js("ratio", &f64::NAN.into()).is_err());
        assert!(state.set_from_js("ratio", &true.into()).is_err());
        assert!(state.take_changes().is_empty());
        assert_eq!(state.get("count"), Some(&json!(1)));
    }

    #[test]
    fn host_values_are_set_without_changes() {
        let mut state = state();
        // mut でない name もホストからは変更できる。整数で渡した ratio も数値として扱う
        state
            .set_from_host(&json!({"count": 5, "ratio": 2, "name": "b"}))
            .unwrap();
        assert!(!state.has_changes());
        assert!(state.take_changes().is_empty());
        assert_eq!(
            state.to_json(),
            json!({"count": 5, "ratio": 2, "name": "b"})
        );
    }

    #[test]
    fn invalid_host_values_set_nothing() {
        let mut state = state();
        for values in [
            json!({"count": 7, "name": 1}),
            json!({"count": 7, "missing": 1}),
            json!({"count": 1.5}),
            json!([1]),
        ] {
            assert!(state.set_from_host(&values).is_err(), "{values}");
        }
        assert_eq!(
            state.to_json(),
            json!({"count": 1, "ratio": 1, "name": "a"})
        );
    }

    #[test]
    fn host_value_overrides_pending_change() {
        let mut state = state();
        state.set_from_js("count", &2.into()).unwrap();
        state.set_from_host(&json!({"count": 9})).unwrap();
        // ダイアログによる未送信の変更はホストの値で上書きされ、報告されない
        assert!(state.take_changes().is_empty());
        assert_eq!(state.get("count"), Some(&json!(9)));
    }

    #[test]
    fn immutable_and_unknown_args_are_rejected() {
        let mut state = state();
        assert!(state.set_from_js("name", &js_string!("b").into()).is_err());
        assert!(state.set_from_js("missing", &1.into()).is_err());
        assert_eq!(state.get("name"), Some(&json!("a")));
    }
}
