use super::LineState;
use super::message::MessageState;
use dialogue::{ChoiceKey, ChoiceTexts, Texts};

use crate::clock::Timestamp;

impl LineState for ChoiceState {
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
pub(crate) struct ChoiceState {
    pub visited_at: Timestamp,
    pub texts: ChoiceTexts,
    pub selected: Option<Selected>,
    pub message_state: Option<MessageState>,
}

impl ChoiceState {
    pub(crate) fn new(texts: ChoiceTexts, now: Timestamp) -> Self {
        Self {
            visited_at: now,
            texts,
            selected: None,
            message_state: None,
        }
    }

    pub(crate) fn new_with_message(
        texts: ChoiceTexts,
        fast_forward: bool,
        messages: Texts,
        now: Timestamp,
    ) -> Self {
        let visited_at = now;
        Self {
            visited_at,
            texts,
            selected: None,
            message_state: Some(MessageState::new(visited_at, fast_forward, messages)),
        }
    }

    pub(crate) fn _is_selected(&self) -> bool {
        self.selected.is_some()
    }

    pub(crate) fn select(&mut self, choice_key: &ChoiceKey, now: Timestamp) {
        if self.selected.is_some() {
            tracing::warn!("Choice already selected");
        }
        self.selected = Some(Selected {
            selected_at: now,
            choice_key: choice_key.clone(),
        });
    }

    pub(crate) fn try_commit_fast_forward(
        &mut self,
        duration: std::time::Duration,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.message_state
            .as_mut()
            .map(|message_state| message_state.commit_fast_forward(duration))
            .ok_or("No message visiting state to commit fast forward".into())
    }

    pub(crate) fn complete_message_or_panic(&mut self, now: Timestamp) {
        self.message_state
            .as_mut()
            .expect("No message visiting state to complete")
            .complete(now);
    }

    pub(crate) fn try_skip_message(&mut self, now: Timestamp) -> Result<(), Box<dyn std::error::Error>> {
        match &mut self.message_state {
            None => Err("No message visiting state to skip".into()),
            Some(message_state) => {
                if message_state.is_completed() {
                    return Err("Message already completed, cannot skip".into());
                }
                message_state.skip(now);
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Selected {
    pub selected_at: Timestamp,
    pub choice_key: ChoiceKey,
}

impl std::ops::Deref for Selected {
    type Target = ChoiceKey;

    fn deref(&self) -> &Self::Target {
        &self.choice_key
    }
}
