use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{Map, Value};

use crate::error::WebError;

#[derive(Debug, Clone)]
pub struct PugError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    pub extra: Map<String, Value>,
}

pub type PugResult<T> = Result<T, PugError>;

impl PugError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            extra: Map::new(),
        }
    }

    pub fn with(mut self, key: &str, value: Value) -> Self {
        self.extra.insert(key.to_string(), value);
        self
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", message)
    }

    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Interne Authentifizierung fehlt",
        )
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", message)
    }

    pub fn closed(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "closed", message)
    }

    pub fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Das hat gerade nicht geklappt. Bitte versuche es gleich noch einmal.",
        )
    }
}

impl From<WebError> for PugError {
    fn from(error: WebError) -> Self {
        let code = match error.status {
            StatusCode::BAD_REQUEST => "invalid_request",
            StatusCode::UNAUTHORIZED => "unauthorized",
            StatusCode::FORBIDDEN => "forbidden",
            StatusCode::NOT_FOUND => "not_found",
            StatusCode::CONFLICT => "closed",
            status => {
                tracing::error!(%status, detail = %error.detail, "PUG-Schnittstelle: interner Fehler");
                return Self::internal();
            }
        };
        Self::new(error.status, code, error.detail)
    }
}

impl From<sqlx::Error> for PugError {
    fn from(error: sqlx::Error) -> Self {
        WebError::from(error).into()
    }
}

impl From<turnier_automatik::AutomatikError> for PugError {
    fn from(error: turnier_automatik::AutomatikError) -> Self {
        WebError::from(error).into()
    }
}

impl From<turnier_engine::TournamentError> for PugError {
    fn from(error: turnier_engine::TournamentError) -> Self {
        WebError::from(error).into()
    }
}

impl From<turnier_scheduler::SchedulerError> for PugError {
    fn from(error: turnier_scheduler::SchedulerError) -> Self {
        WebError::from(error).into()
    }
}

impl IntoResponse for PugError {
    fn into_response(self) -> Response {
        let mut body = self.extra;
        body.insert("error".to_string(), Value::from(self.code));
        body.insert("message".to_string(), Value::from(self.message));
        (self.status, Json(Value::Object(body))).into_response()
    }
}
