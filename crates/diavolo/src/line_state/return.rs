use super::LineState;

use crate::clock::Timestamp;
use boa_engine::JsValue;

impl LineState for ReturnState {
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

#[derive(Debug)]
pub(crate) struct ReturnState {
    visited_at: Timestamp,
    pub value: JsValue,
}

impl ReturnState {
    pub(crate) fn new(value: JsValue, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            value,
        }
    }
}
