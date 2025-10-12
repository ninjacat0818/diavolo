mod choice_list;
mod confirm_list;

pub use choice_list::{ChoiceItem, ChoiceList};
pub use confirm_list::ConfirmList;

use diavolo::Selectable;

#[derive(Debug, Clone, PartialEq)]
pub struct SelectableList {
    pub r#type: ListType,
    pub state: ListState,
}

impl SelectableList {
    pub fn new(r#type: ListType) -> Self {
        Self {
            r#type,
            state: ListState::default().with_selected(Some(0)),
        }
    }

    /// Number of selectable items.
    pub fn len(&self) -> usize {
        match &self.r#type {
            ListType::Confirm(_) => 2,
            ListType::Choice(choice_list) => choice_list.items.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Display texts of the items, in order.
    pub fn texts(&self) -> Vec<&str> {
        match &self.r#type {
            ListType::Confirm(confirm_list) => vec![&confirm_list.yes, &confirm_list.no],
            ListType::Choice(choice_list) => {
                choice_list.items.iter().map(ChoiceItem::text).collect()
            }
        }
    }

    pub fn selected(&self) -> Option<usize> {
        self.state.selected()
    }

    /// Moves the selection down, stopping at the last item.
    pub fn select_next(&mut self) {
        self.state.select_next();
        self.clamp();
    }

    /// Moves the selection up, stopping at the first item.
    pub fn select_previous(&mut self) {
        self.state.select_previous();
        self.clamp();
    }

    /// Moves the selection to `index`. Returns `false`, changing nothing, if there is no
    /// item at `index`.
    pub fn select(&mut self, index: usize) -> bool {
        let exists = index < self.len();
        if exists {
            self.state.select(Some(index));
        }
        exists
    }

    fn clamp(&mut self) {
        let last = self.len().checked_sub(1);
        let selected = self.state.selected().zip(last).map(|(i, last)| i.min(last));
        self.state.select(selected);
    }
}

impl From<Selectable<'_>> for SelectableList {
    fn from(value: Selectable<'_>) -> Self {
        match value {
            Selectable::Confirm(confirm) => {
                let confirm_list = confirm
                    .map(|(yes, no)| ConfirmList {
                        yes: yes.to_string(),
                        no: no.to_string(),
                    })
                    .unwrap_or_default();
                Self::new(ListType::Confirm(confirm_list))
            }
            Selectable::Choice(choices) => {
                let choice_list = choices.into_iter().collect::<ChoiceList>();
                Self::new(ListType::Choice(choice_list))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ListType {
    Confirm(ConfirmList),
    Choice(ChoiceList),
}

/// This struct is partially ported from [`ratatui::widgets::ListState`](https://docs.rs/ratatui/0.29.0/src/ratatui/widgets/list/state.rs.html#47-50)
#[derive(Debug, Default, Clone, Eq, PartialEq, Hash)]
pub struct ListState {
    pub(crate) offset: usize,
    pub(crate) selected: Option<usize>,
}

impl ListState {
    pub const fn with_selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }

    pub const fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn select(&mut self, index: Option<usize>) {
        self.selected = index;
        if index.is_none() {
            self.offset = 0;
        }
    }

    pub fn select_next(&mut self) {
        let next = self.selected.map_or(0, |i| i.saturating_add(1));
        self.select(Some(next));
    }

    pub fn select_previous(&mut self) {
        let previous = self.selected.map_or(usize::MAX, |i| i.saturating_sub(1));
        self.select(Some(previous));
    }
}
