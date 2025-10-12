use super::LineState;
use crate::clock::Timestamp;

#[derive(Debug)]
pub(crate) struct GotoState {
    visited_at: Timestamp,
    pub line_id_or_index: String,
}

impl GotoState {
    pub(crate) fn new(line_id_or_index: String, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            line_id_or_index,
        }
    }
}

impl LineState for GotoState {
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
