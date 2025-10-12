#[derive(Debug, Clone, PartialEq)]
pub struct ConfirmList {
    pub yes: String,
    pub no: String,
}

impl Default for ConfirmList {
    fn default() -> Self {
        Self {
            yes: "Yes".to_string(),
            no: "No".to_string(),
        }
    }
}

impl ConfirmList {
    pub fn is_approved(&self, selected_idx: usize) -> bool {
        match selected_idx {
            0 => true,
            1 => false,
            _ => unreachable!(),
        }
    }
}
