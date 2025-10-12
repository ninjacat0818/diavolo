use super::dialogue::location::Location;

#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error("JSON parsing error: {0}")]
    JsonError(#[from] serde_json::Error),
    #[error("YAML parsing error: {0}")]
    YamlError(#[from] serde_yaml::Error),
    #[error("Owner {owner} exceeds maximum {max_owner} at {location}")]
    OwnerOutOfRange {
        owner: u8,
        max_owner: u8,
        location: Location,
    },
    #[error("actor.num is 0, so no message is allowed at {location}")]
    MessageNotAllowed { location: Location },
    #[error("Choice default '{default}' is not one of the choice keys at {location}")]
    ChoiceDefaultNotFound { default: String, location: Location },
    #[error("Duplicate line id '{id}' at {location} (first defined at {first})")]
    DuplicateLineId {
        id: String,
        location: Location,
        first: Location,
    },
    #[error("Referenced node '{referenced_node}' not found at {location}")]
    NodeNotFound {
        referenced_node: String,
        location: String,
    },
}
