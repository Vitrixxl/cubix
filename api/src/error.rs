use std::borrow::Cow;

pub type Result<T> = std::result::Result<T, ApiError>;

/// What a request is refused with; the apps translate the message, so its words are part of the API.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub message: Cow<'static, str>,
}

impl ApiError {
    pub fn new(status: u16, message: impl Into<Cow<'static, str>>) -> Self {
        Self { status, message: message.into() }
    }

    /// A failure of ours: told in the log, not to the client.
    pub fn internal(error: impl std::fmt::Display) -> Self {
        eprintln!("API error: {error}");
        Self::new(500, "Internal server error")
    }

    pub fn validation() -> Self {
        Self::new(422, "Invalid request")
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(error: rusqlite::Error) -> Self {
        Self::internal(error)
    }
}

/// `return fail(404, "Unknown account")`.
pub fn fail<T>(status: u16, message: &'static str) -> Result<T> {
    Err(ApiError::new(status, message))
}
