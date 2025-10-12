use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::time::Duration;

pub fn deserialize<'de, D>(deserializer: D) -> Result<Duration, D::Error>
where
    D: Deserializer<'de>,
{
    let seconds = f32::deserialize(deserializer)?;
    Duration::try_from_secs_f32(seconds).map_err(|e| {
        serde::de::Error::custom(format!(
            "invalid duration {seconds}: must be a finite, non-negative number of seconds ({e})"
        ))
    })
}

pub fn serialize<S>(duration: &Duration, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    duration.as_secs_f32().serialize(serializer)
}

#[cfg(test)]
mod tests {
    use serde::de::IntoDeserializer;
    use serde::de::value::{Error, F32Deserializer};

    fn parse(seconds: f32) -> Result<std::time::Duration, Error> {
        let deserializer: F32Deserializer<Error> = seconds.into_deserializer();
        super::deserialize(deserializer)
    }

    #[test]
    fn rejects_invalid_seconds_without_panicking() {
        assert_eq!(parse(1.5).unwrap(), std::time::Duration::from_millis(1500));
        assert!(parse(-1.0).is_err());
        assert!(parse(f32::NAN).is_err());
        assert!(parse(f32::INFINITY).is_err());
    }
}
