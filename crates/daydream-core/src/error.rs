use std::io;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("unknown {kind} \"{name}\". Valid values: {valid}")]
    Unknown { kind: &'static str, name: String, valid: String },
    #[error("{field} must be between {min} and {max}, got {value}")]
    OutOfRange { field: String, min: f32, max: f32, value: f32 },
    #[error("{0}")]
    Invalid(String),
    #[error("another edit is in progress ({0}); try again when it finishes")]
    Busy(String),
    #[error("damaged asset {0}: {1}")]
    Asset(String, String),
    #[error("not a readable DayDream project: {0}")]
    Project(String),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl Error {
    pub fn unknown<'a>(kind: &'static str, name: &str, valid: impl IntoIterator<Item = &'a str>) -> Self {
        let valid = valid.into_iter().collect::<Vec<_>>().join(", ");
        Self::Unknown { kind, name: name.to_owned(), valid }
    }
}

/// Reject non-finite and out-of-range numbers instead of clamping them silently.
pub fn check_range(field: &str, value: f32, min: f32, max: f32) -> Result<f32> {
    if value.is_finite() && (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(Error::OutOfRange { field: field.to_owned(), min, max, value })
    }
}
