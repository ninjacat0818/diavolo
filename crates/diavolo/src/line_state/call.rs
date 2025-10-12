use super::LineState;

use crate::clock::Timestamp;
use boa_engine::JsValue;
use dialogue::NodeKey;

impl LineState for CallState {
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
pub(crate) struct CallState {
    pub visited_at: Timestamp,
    pub node_key: dialogue::NodeKey,
    pub returned_value: Option<JsValue>,
    pub returned_at: Option<Timestamp>,
}

impl CallState {
    pub(crate) fn new(node_key: NodeKey, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            node_key,
            returned_at: None,
            returned_value: None,
        }
    }

    pub(crate) fn _is_returned(&self) -> bool {
        self.returned_at.is_some()
    }

    pub(crate) fn ret(&mut self, value: JsValue, now: Timestamp) {
        if self.returned_at.is_some() {
            tracing::warn!("Call already returned");
            return;
        }
        self.returned_at.replace(now);
        self.returned_value.replace(value);
    }
}
