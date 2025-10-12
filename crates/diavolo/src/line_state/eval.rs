use super::LineState;
use crate::clock::Timestamp;

#[derive(Debug)]
pub(crate) struct EvalState {
    visited_at: Timestamp,
    pub value: boa_engine::JsValue,
}

impl EvalState {
    pub(crate) fn new(value: boa_engine::JsValue, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            value,
        }
    }
}

impl LineState for EvalState {
    fn visited_at(&self) -> Timestamp {
        self.visited_at
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
