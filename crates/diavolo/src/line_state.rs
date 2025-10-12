pub(crate) mod call;
pub(crate) mod choice;
pub(crate) mod confirm;
pub(crate) mod eval;
pub(crate) mod goto;
pub(crate) mod message;
pub(crate) mod r#return;

pub(crate) use call::CallState;
pub(crate) use choice::ChoiceState;
pub(crate) use confirm::ConfirmState;
pub(crate) use eval::EvalState;
pub(crate) use goto::GotoState;
pub(crate) use message::MessageState;
pub(crate) use r#return::ReturnState;

#[allow(unused)]
pub(crate) trait LineState: std::any::Any {
    fn as_any(&self) -> &dyn std::any::Any;
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
    fn visited_at(&self) -> crate::clock::Timestamp;
}
