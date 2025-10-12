use super::super::error::Error;
use super::Dialogue;
use super::line::{LineType, Owner};
use super::location::{Location, NodeKey};

use std::collections::HashMap;

fn location(node_key: &NodeKey, line_idx: usize) -> Location {
    Location {
        node_key: node_key.clone(),
        line_position: line_idx.into(),
    }
}

impl Dialogue {
    pub(super) fn validate(&self) -> Result<(), Error> {
        self.validate_owners()?;
        self.validate_choice_defaults()?;
        self.validate_line_ids()?;
        Ok(())
    }

    fn validate_owners(&self) -> Result<(), Error> {
        for (node_key, node) in self.nodes.iter() {
            for (line_idx, line) in node.iter().enumerate() {
                let validate_owner = |owner: &Owner| {
                    if !self.is_message_allowed() {
                        return Err(Error::MessageNotAllowed {
                            location: location(node_key, line_idx),
                        });
                    } else if !self.actor.is_owner_in_range(**owner) {
                        return Err(Error::OwnerOutOfRange {
                            owner: **owner,
                            max_owner: self.actor.max_owner(),
                            location: location(node_key, line_idx),
                        });
                    }
                    Ok(())
                };

                match &line.r#type {
                    LineType::Message(message) => {
                        validate_owner(&message.owner)?;
                    }
                    LineType::Confirm(confirm) => {
                        validate_owner(&confirm.message.owner)?;
                    }
                    LineType::Choice(choice) => {
                        choice
                            .options
                            .as_ref()
                            .and_then(|opts| opts.message.as_ref())
                            .map(|message| validate_owner(&message.owner))
                            .transpose()?;
                    }
                    _ => {}
                }
            }
        }

        Ok(())
    }

    /// A choice's `options.default` must be one of its choice keys.
    fn validate_choice_defaults(&self) -> Result<(), Error> {
        for (node_key, node) in self.nodes.iter() {
            for (line_idx, line) in node.iter().enumerate() {
                let LineType::Choice(choice) = &line.r#type else {
                    continue;
                };
                let Some(default) = choice.options.as_ref().and_then(|o| o.default.as_ref()) else {
                    continue;
                };
                if !choice.texts.contains_key(default) {
                    return Err(Error::ChoiceDefaultNotFound {
                        default: default.to_string(),
                        location: location(node_key, line_idx),
                    });
                }
            }
        }
        Ok(())
    }

    /// Line ids must be unique within a node (`goto` and `lines.<id>` resolve per node).
    fn validate_line_ids(&self) -> Result<(), Error> {
        for (node_key, node) in self.nodes.iter() {
            let mut seen: HashMap<&str, usize> = HashMap::new();
            for (line_idx, line) in node.iter().enumerate() {
                let Some(id) = line.id.as_ref() else {
                    continue;
                };
                if let Some(&first_idx) = seen.get(id.as_ref()) {
                    return Err(Error::DuplicateLineId {
                        id: id.to_string(),
                        location: location(node_key, line_idx),
                        first: location(node_key, first_idx),
                    });
                }
                seen.insert(id.as_ref(), line_idx);
            }
        }
        Ok(())
    }
}
