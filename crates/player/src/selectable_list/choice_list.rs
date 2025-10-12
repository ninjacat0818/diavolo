use diavolo::dialogue::ChoiceKey;

#[derive(Debug, Clone, PartialEq)]
pub struct ChoiceList {
    pub items: Vec<ChoiceItem>,
}

impl ChoiceList {
    pub fn selected_key(&self, idx: usize) -> &ChoiceKey {
        self.items
            .get(idx)
            .map(|item| &item.key)
            .expect("There should be a selected choice")
    }
}

impl<'a> FromIterator<(&'a ChoiceKey, &'a str)> for ChoiceList {
    fn from_iter<T: IntoIterator<Item = (&'a ChoiceKey, &'a str)>>(iter: T) -> Self {
        let items = iter
            .into_iter()
            .map(|(key, text)| ChoiceItem::new(key.clone(), text.to_string()))
            .collect::<Vec<_>>();

        Self { items }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChoiceItem {
    pub key: ChoiceKey,
    text: String,
}

impl ChoiceItem {
    fn new(key: ChoiceKey, text: String) -> Self {
        Self { key, text }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}
