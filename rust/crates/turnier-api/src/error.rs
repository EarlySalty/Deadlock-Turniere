//! Einheitlicher Web-Fehler und seine Übersetzung in eine HTTP-Response.
//!
//! Alle Routen geben `WebResult<T>` zurück; Domänenfehler aus den tb-*-Crates
//! werden über `?` in einen [`WebError`] mit passendem HTTP-Status übersetzt. Die
//! Response-Form entspricht exakt FastAPI: `{"detail": "<text>"}` plus Statuscode.
//!
//! Die hier gewählten Status sind sinnvolle Defaults der Domänenfehler. Wo eine
//! Route im Python-Original einen abweichenden Status verlangt, konstruiert sie
//! den `WebError` explizit (z. B. [`WebError::bad_request`]).

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

/// Fehler einer HTTP-Route: Status + Detailmeldung.
#[derive(Debug, Clone)]
pub struct WebError {
    pub status: StatusCode,
    pub detail: String,
}

/// Bequemer Result-Alias für Handler.
pub type WebResult<T> = Result<T, WebError>;

pub(crate) fn map_unique_conflict(err: sqlx::Error, detail: &'static str) -> WebError {
    match &err {
        sqlx::Error::Database(db_err) if db_err.code().as_deref() == Some("23505") => {
            WebError::conflict(detail)
        }
        _ => err.into(),
    }
}

impl WebError {
    /// Erzeugt einen Fehler mit explizitem Status und Meldung.
    pub fn new(status: StatusCode, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: detail.into(),
        }
    }

    /// 400 Bad Request.
    pub fn bad_request(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, detail)
    }
    /// 401 Unauthorized.
    pub fn unauthorized(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, detail)
    }
    /// 403 Forbidden.
    pub fn forbidden(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, detail)
    }
    /// 404 Not Found.
    pub fn not_found(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, detail)
    }
    /// 409 Conflict.
    pub fn conflict(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, detail)
    }
    /// 422 Unprocessable Entity (FastAPIs Validierungs-Status).
    pub fn unprocessable(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, detail)
    }
    /// 500 Internal Server Error.
    pub fn internal(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, detail)
    }
}

impl IntoResponse for WebError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "detail": self.detail }))).into_response()
    }
}

fn status_from_u16(code: u16) -> StatusCode {
    StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

impl From<turnier_auth::AuthError> for WebError {
    fn from(err: turnier_auth::AuthError) -> Self {
        Self::new(status_from_u16(err.status_code()), err.to_string())
    }
}

impl From<turnier_db::DbError> for WebError {
    fn from(err: turnier_db::DbError) -> Self {
        tracing::error!(error = %err, "DB-Fehler in Route");
        Self::internal("Interner Datenbankfehler")
    }
}

impl From<sqlx::Error> for WebError {
    fn from(err: sqlx::Error) -> Self {
        tracing::error!(error = %err, "DB-Fehler in Route");
        Self::internal("Interner Datenbankfehler")
    }
}

impl From<turnier_engine::TournamentError> for WebError {
    fn from(err: turnier_engine::TournamentError) -> Self {
        use turnier_engine::TournamentError::*;
        match err {
            Validation(msg) => Self::bad_request(msg),
            SnapshotMismatch => Self::conflict("Daten wurden zwischenzeitlich geändert"),
            StatusConflict => Self::conflict("Statuswechsel kollidiert"),
            StartGapConflict(msg) => Self::conflict(msg),
            Conflict(msg) => Self::conflict(msg),
            Steam(_) => Self::internal("Rang-/Steam-Fehler"),
            Db(e) => e.into(),
        }
    }
}

impl From<turnier_match::MatchError> for WebError {
    fn from(err: turnier_match::MatchError) -> Self {
        use turnier_match::MatchError::*;
        match err {
            NotFound(msg) => Self::not_found(msg),
            State(msg) => Self::conflict(msg),
            Invalid(msg) => Self::bad_request(msg),
            Db(e) => e.into(),
        }
    }
}

impl From<turnier_match::SteamTaskError> for WebError {
    fn from(err: turnier_match::SteamTaskError) -> Self {
        use turnier_match::SteamTaskError::*;
        match err {
            Timeout { .. } => Self::new(StatusCode::GATEWAY_TIMEOUT, err.to_string()),
            Failed(msg) => Self::new(StatusCode::BAD_GATEWAY, msg),
            State(msg) => Self::conflict(msg),
            NotFound(msg) => Self::not_found(msg),
            Db(e) => e.into(),
            Bridge(_) => Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "Steam-Bridge nicht verfügbar",
            ),
            InvalidResult(msg) => Self::new(StatusCode::BAD_GATEWAY, msg),
        }
    }
}

impl From<turnier_draft::DraftError> for WebError {
    fn from(err: turnier_draft::DraftError) -> Self {
        use turnier_draft::DraftError::*;
        match err {
            SessionNotFound => Self::not_found("Draft-Session nicht gefunden"),
            LobbyNotFound => Self::not_found("Diesen Draft-Code gibt es nicht"),
            InvalidToken => Self::unauthorized("Du bist in diesem Draft kein Captain"),
            InvalidTeam => Self::bad_request("Ungültiges Team"),
            SlotTaken => Self::conflict("Dieser Captain-Platz ist schon belegt"),
            RoomNotOpen => Self::conflict("Dieser Draft läuft bereits"),
            RematchUnavailable => {
                Self::conflict("Ein Rematch ist erst nach Abschluss des Drafts möglich")
            }
            NotYourTurn => Self::forbidden("Das andere Team ist am Zug"),
            UnknownHero(msg) => Self::bad_request(msg),
            SessionNotActive => Self::bad_request("Draft ist nicht aktiv"),
            HeroAlreadyTaken(msg) => Self::bad_request(msg),
            ActionConflict => Self::conflict("Draft-Aktion kollidiert"),
            InvalidDiscordId(_) => Self::bad_request("Ungültige Discord-ID"),
            Db(e) => e.into(),
        }
    }
}

impl From<turnier_scheduler::SchedulerError> for WebError {
    fn from(err: turnier_scheduler::SchedulerError) -> Self {
        use turnier_scheduler::SchedulerError::*;
        match err {
            InvalidRoutineConfig(msg) => Self::bad_request(msg),
            InvalidTransition(msg) => Self::bad_request(msg),
            StatusConflict => Self::conflict("Turnierstatus wurde parallel geändert"),
            StartGapConflict(msg) => Self::conflict(msg),
            InvalidActorId(_) => Self::bad_request("Ungültige Actor-Discord-ID"),
            Tournament(e) => e.into(),
            Db(e) => e.into(),
        }
    }
}

impl From<turnier_automatik::AutomatikError> for WebError {
    fn from(err: turnier_automatik::AutomatikError) -> Self {
        use turnier_automatik::AutomatikError::*;
        match err {
            InvalidTransition { .. } => Self::conflict("Dieser Statuswechsel ist nicht möglich"),
            MissingApproval { .. } => {
                Self::conflict("Für diesen Vorschlag liegt noch keine Caster-Freigabe vor.")
            }
            MissingFeedback => Self::bad_request("Feedback darf nicht leer sein"),
            RevisionInProgress => {
                Self::conflict("Für diesen Vorschlag wird bereits eine Änderung verarbeitet.")
            }
            RevisionParentMismatch => {
                Self::conflict("Der Änderungsentwurf gehört zu einem anderen Vorschlag.")
            }
            PlanLocked => Self::conflict(
                "Der Vorschlagsplan ist bereits sichtbar oder bewertet und kann nicht ersetzt werden.",
            ),
            InvalidProposalConfig => Self::bad_request("Vorschlagsplan muss ein JSON-Objekt sein"),
            InvalidNumericId(_) => Self::bad_request("Ungültige numerische ID"),
            Json(_) => Self::bad_request("Ungültiges JSON"),
            Time(_) => Self::bad_request("Ungültiger Zeitstempel"),
            Db(e) => e.into(),
        }
    }
}

impl From<turnier_steam::SteamError> for WebError {
    fn from(err: turnier_steam::SteamError) -> Self {
        tracing::error!(error = %err, "Steam-/Rang-Fehler in Route");
        Self::internal("Rang-/Steam-Fehler")
    }
}

impl From<turnier_scrim::ScrimError> for WebError {
    fn from(err: turnier_scrim::ScrimError) -> Self {
        use turnier_scrim::ScrimError::*;
        match err {
            CoachUnauthorized => Self::forbidden("Aktiver Scrim-Coach erforderlich"),
            ParticipantUnauthorized => {
                Self::forbidden("Diese Scrim-Aktion gehört nicht zu deinem Team")
            }
            ReplacementRequestUnauthorized => {
                Self::forbidden("Diese Ersatzanfrage ist nicht für dich bestimmt")
            }
            RuntimeNotWritable { .. } => Self::conflict(
                "Scrim-Runtime erlaubt Turniere-Mutationen nur in draining/turniere.",
            ),
            IdempotencyConflict => {
                Self::conflict("Idempotency-Key wurde bereits mit anderem Payload verwendet")
            }
            CommandInProgress => Self::conflict("Scrim-Befehl wird bereits verarbeitet"),
            NotFound(message) => Self::not_found(message),
            Conflict(message) => Self::conflict(message),
            InvalidProposal(message) | InvalidResponse(message) => Self::bad_request(message),
            InvalidStoredData(message) => {
                tracing::error!(detail = %message, "Ungültige gespeicherte Scrim-Daten");
                Self::internal("Interner Scrim-Datenfehler")
            }
            InvalidActor => Self::bad_request("Ungültige Actor-Discord-ID"),
            Database(error) => error.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use turnier_draft::DraftError;

    #[test]
    fn lobby_fehler_erhalten_passende_http_status() {
        for (error, status) in [
            (DraftError::LobbyNotFound, StatusCode::NOT_FOUND),
            (DraftError::InvalidToken, StatusCode::UNAUTHORIZED),
            (DraftError::NotYourTurn, StatusCode::FORBIDDEN),
        ] {
            assert_eq!(WebError::from(error).status, status);
        }
    }
}
