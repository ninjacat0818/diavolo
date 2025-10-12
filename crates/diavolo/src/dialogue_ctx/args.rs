use crate::args_state::ArgsState;

use std::ops::Deref;

/// Raw args given by the host, not yet validated against the dialogue's `args` schema.
#[derive(Debug)]
pub struct Args(serde_json::Value);

impl Deref for Args {
    type Target = serde_json::Value;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Args {
    pub fn new(args: serde_json::Value) -> Self {
        Self(args)
    }

    /// Validates the args against the dialogue's declaration and builds the runtime state.
    pub fn try_to_parsed(
        &self,
        dialogue_args: &dialogue::Args,
    ) -> Result<ArgsState, Box<dyn std::error::Error>> {
        let schema = dialogue_args.to_json_schema();
        if let Err(validation_error) = jsonschema::validate(&schema, &self.0) {
            return Err(validation_error.to_owned().into());
        }

        let map = match &self.0 {
            serde_json::Value::Object(map) => map,
            _ => unreachable!("validated as an object by the schema"),
        };

        let mut state = ArgsState::default();
        for (key, value) in map {
            let arg_var = dialogue_args
                .get(key.as_str())
                .expect("validated by the schema (additionalProperties: false)");
            state.insert(
                key.clone(),
                arg_var.type_of().clone(),
                arg_var.is_mutable(),
                value.clone(),
            );
        }

        Ok(state)
    }
}
