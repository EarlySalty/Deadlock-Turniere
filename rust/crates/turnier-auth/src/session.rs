//! Opake Server-Sessions: Token-Erzeugung, Persistenz und Auflösung.
//!
//! Sessions sind KEINE JWTs (trotz `JWT_SECRET` in der Config); sie sind reine
//! Zufalls-Tokens in der DB-Tabelle `sessions`. Diese Crate erzeugt das Token
//! wie das Python-Original (`secrets.token_urlsafe(48)` = 48 Zufalls-Bytes,
//! base64url ohne Padding), persistiert die Zeile mit konfigurierbarem Ablauf und löst sie
//! beim Request wieder auf.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{DateTime, Duration, Utc};
use rand::RngCore;
use turnier_core::{discord_id_to_string, is_guest_participant, parse_discord_id, UserSession};
use turnier_db::{bearer, Pool};

use crate::error::{AuthError, AuthResult};
use crate::roles::RoleSets;

/// Lebensdauer einer frisch erzeugten Session (7 Tage, wie im Original).
pub const SESSION_LIFETIME_DAYS: i64 = 7;

/// Anzahl Zufalls-Bytes hinter einem Token (`secrets.token_urlsafe(48)`).
const TOKEN_BYTES: usize = 48;

/// Eine roh aus der DB gelesene Session-Zeile.
///
/// Die `is_admin`/`is_mod`-Flags werden NICHT gespeichert, sondern beim Auflösen
/// frisch aus `discord_roles` gegen die Config-Rollen berechnet, exakt wie im
/// Original.
#[derive(Debug, Clone, sqlx::FromRow)]
struct SessionRow {
    discord_id: i64,
    discord_name: Option<String>,
    discord_avatar: Option<String>,
    discord_roles: Option<String>,
    expires_at: DateTime<Utc>,
    created_at: Option<DateTime<Utc>>,
}

/// Erzeugt ein neues opakes Session-Token (base64url ohne Padding).
///
/// Entspricht `secrets.token_urlsafe(48)`: 48 kryptografisch zufällige Bytes,
/// URL-safe Base64-kodiert, kein Padding.
pub fn generate_token() -> String {
    let mut bytes = [0u8; TOKEN_BYTES];
    rand::thread_rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Parst die kommaseparierte Rollen-Spalte in eine getrimmte, leere-Werte-freie
/// Liste (wie `[r.strip() for r in s.split(",") if r.strip()]`).
fn parse_roles(raw: Option<&str>) -> Vec<String> {
    raw.unwrap_or("")
        .split(',')
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .collect()
}

/// Legt eine neue Session an (Login-Completion). Gibt das erzeugte Token zurück.
///
/// `roles` wird kommasepariert gespeichert (un-normalisiert wie im Original;
/// Map-Befund `needs-decision`: Rollen werden als CSV-String eingefroren). Der
/// Ablauf wird als RFC3339-UTC geschrieben.
pub async fn create_session(
    pool: &Pool,
    discord_id: &str,
    discord_name: &str,
    discord_avatar: &str,
    roles: &[String],
) -> AuthResult<String> {
    create_session_with_lifetime(
        pool,
        discord_id,
        discord_name,
        discord_avatar,
        roles,
        SESSION_LIFETIME_DAYS,
    )
    .await
}

pub async fn create_session_with_lifetime(
    pool: &Pool,
    discord_id: &str,
    discord_name: &str,
    discord_avatar: &str,
    roles: &[String],
    lifetime_days: i64,
) -> AuthResult<String> {
    let discord_id = parse_discord_id(discord_id)
        .map_err(|_| AuthError::BadRequest("Discord-ID muss numerisch sein"))?;
    insert_session(
        pool,
        discord_id,
        discord_name,
        discord_avatar,
        roles,
        lifetime_days,
    )
    .await
}

pub async fn create_guest_session(
    pool: &Pool,
    guest_id: i64,
    guest_name: &str,
    lifetime_days: i64,
) -> AuthResult<String> {
    if !is_guest_participant(guest_id) {
        return Err(AuthError::BadRequest("Gast-ID muss negativ sein"));
    }
    insert_session(pool, guest_id, guest_name, "", &[], lifetime_days).await
}

async fn insert_session(
    pool: &Pool,
    discord_id: i64,
    discord_name: &str,
    discord_avatar: &str,
    roles: &[String],
    lifetime_days: i64,
) -> AuthResult<String> {
    if !(1..=30).contains(&lifetime_days) {
        return Err(AuthError::BadRequest(
            "Session-Lebensdauer außerhalb der Sicherheitsgrenze",
        ));
    }
    let token = generate_token();
    let now = Utc::now();
    let expires_at = now + Duration::days(lifetime_days);
    let roles_csv = roles.join(",");

    sqlx::query(
        "INSERT INTO turnier.sessions \
         (token, discord_id, discord_name, discord_avatar, discord_roles, expires_at, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(bearer::lookup(&token))
    .bind(discord_id)
    .bind(discord_name)
    .bind(discord_avatar)
    .bind(roles_csv)
    .bind(expires_at)
    .bind(now)
    .execute(pool)
    .await?;

    Ok(token)
}

/// Löst ein Token zur aufgelösten [`UserSession`] auf.
///
/// Ablauf wie `get_current_user` im Original: SELECT der Zeile, RFC3339-Parse von
/// `expires_at`, Ablaufprüfung, Rollen-Split, Flag-Berechnung gegen [`RoleSets`].
///
/// Abweichung (Map-Befund „safe", behebt Zombie-Zeilen): Eine als abgelaufen
/// erkannte Session wird zusätzlich aus der DB gelöscht (Opportunistic-Cleanup),
/// bevor der 401 entsteht. Verhalten gegenüber dem Aufrufer bleibt identisch
/// (abgelaufen ⇒ nicht authentifiziert).
///
/// Gibt `Err(AuthError::Unauthorized)` bei fehlender/abgelaufener Session zurück.
pub async fn resolve_session(
    pool: &Pool,
    token: &str,
    role_sets: &RoleSets,
) -> AuthResult<UserSession> {
    let limits = turnier_config::LimitsConfig::default();
    Ok(resolve_session_with_lifetime(
        pool,
        token,
        role_sets,
        limits.session_lifetime_days,
        limits.session_absolute_lifetime_days,
    )
    .await?
    .0)
}

fn session_deadline(
    created_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    days: i64,
) -> AuthResult<DateTime<Utc>> {
    created_at
        .filter(|created| *created <= now)
        .and_then(|created| created.checked_add_signed(Duration::days(days)))
        .ok_or(AuthError::Unauthorized("Session ungültig oder abgelaufen"))
}

pub async fn resolve_session_with_lifetime(
    pool: &Pool,
    token: &str,
    role_sets: &RoleSets,
    lifetime_days: i64,
    absolute_lifetime_days: i64,
) -> AuthResult<(UserSession, Option<i64>)> {
    if !(1..=30).contains(&lifetime_days) || !(lifetime_days..=90).contains(&absolute_lifetime_days)
    {
        return Err(AuthError::BadRequest(
            "Session-Lebensdauer außerhalb der Sicherheitsgrenze",
        ));
    }
    let hashed = bearer::lookup(token);
    let row: Option<SessionRow> = sqlx::query_as(
        "SELECT discord_id, discord_name, discord_avatar, discord_roles, expires_at, created_at
         FROM turnier.sessions WHERE token = $1",
    )
    .bind(&hashed)
    .fetch_optional(pool)
    .await?;

    let Some(row) = row else {
        return Err(AuthError::Unauthorized("Session ungültig oder abgelaufen"));
    };

    let now = Utc::now();
    let roles = parse_roles(row.discord_roles.as_deref());
    let flags = role_sets.flags(&roles);
    let sliding = !is_guest_participant(row.discord_id) && !flags.is_admin && !flags.is_mod;
    let deadline = session_deadline(
        row.created_at,
        now,
        if sliding {
            absolute_lifetime_days
        } else {
            lifetime_days
        },
    );
    let effective_expiry = deadline.as_ref().map(|cap| row.expires_at.min(*cap));
    if effective_expiry.is_err() || effective_expiry.is_ok_and(|expiry| expiry <= now) {
        tracing::info!("Session expired or invalid during authentication");
        if let Err(error) = sqlx::query(
            "DELETE FROM turnier.sessions WHERE token = $1 AND expires_at = $2
             AND created_at IS NOT DISTINCT FROM $3",
        )
        .bind(&hashed)
        .bind(row.expires_at)
        .bind(row.created_at)
        .execute(pool)
        .await
        {
            tracing::warn!(%error, "Expired session cleanup failed");
        }
        return Err(AuthError::Unauthorized("Session abgelaufen"));
    }

    let deadline = deadline?;
    let lifetime = Duration::days(lifetime_days);
    let target = (now + lifetime).min(deadline);
    let threshold = now + lifetime / 2;
    let refreshed = if sliding && row.expires_at < threshold && row.expires_at < target {
        let expires_at = sqlx::query_scalar::<_, DateTime<Utc>>(
            "UPDATE turnier.sessions SET expires_at = $2 WHERE token = $1
             AND created_at = $3 AND discord_roles IS NOT DISTINCT FROM $4
             AND expires_at > $5 AND expires_at < $6 AND expires_at < $2
             RETURNING expires_at",
        )
        .bind(&hashed)
        .bind(target)
        .bind(row.created_at)
        .bind(&row.discord_roles)
        .bind(now)
        .bind(threshold)
        .fetch_optional(pool)
        .await?;
        let expires_at = match expires_at {
            Some(expiry) => expiry,
            None => sqlx::query_scalar::<_, DateTime<Utc>>(
                "SELECT expires_at FROM turnier.sessions WHERE token = $1
                 AND created_at = $2 AND discord_roles IS NOT DISTINCT FROM $3
                 AND expires_at > $4",
            )
            .bind(&hashed)
            .bind(row.created_at)
            .bind(&row.discord_roles)
            .bind(now)
            .fetch_optional(pool)
            .await?
            .ok_or(AuthError::Unauthorized("Session abgelaufen"))?,
        };
        let remaining = (expires_at.min(deadline) - Utc::now()).num_seconds();
        if remaining <= 0 {
            return Err(AuthError::Unauthorized("Session abgelaufen"));
        }
        Some(remaining)
    } else {
        None
    };

    Ok((
        UserSession {
            discord_id: discord_id_to_string(row.discord_id),
            discord_name: row.discord_name,
            discord_avatar: row.discord_avatar,
            roles,
            is_admin: flags.is_admin,
            is_mod: flags.is_mod,
        },
        refreshed,
    ))
}

/// Parst `expires_at` als RFC3339-UTC.
///
/// Das eigene Schema schreibt ausschließlich tz-aware ISO (`to_rfc3339()`), daher
/// gibt es (anders als der defensive naive-Fallback im Original) hier keinen
/// Pfad für tz-naive Werte. Ein unparsbarer Wert ist ein echter Datenfehler und
/// wird als ungültige Session (401) behandelt, nicht stillschweigend als UTC
/// angenommen.
#[cfg(test)]
fn parse_expires_at(raw: &str) -> AuthResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|_| AuthError::Unauthorized("Session ungültig oder abgelaufen"))
}

/// Löscht die Session-Zeile zu einem Token (Logout / Opportunistic-Cleanup).
pub async fn delete_session(pool: &Pool, token: &str) -> AuthResult<()> {
    sqlx::query("DELETE FROM turnier.sessions WHERE token = $1")
        .bind(bearer::lookup(token))
        .execute(pool)
        .await?;
    Ok(())
}

/// Löscht alle abgelaufenen Sessions. Für einen periodischen Cleanup-Task.
///
/// Behebt den Map-Befund „safe" (Tabelle wächst sonst monoton, kein Cleanup im
/// Original).
pub async fn cleanup_expired(pool: &Pool) -> AuthResult<u64> {
    let now = Utc::now();
    let result = sqlx::query("DELETE FROM turnier.sessions WHERE expires_at < $1")
        .bind(now)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_future_creation_timestamp_is_invalid() {
        let now = Utc::now();
        assert!(session_deadline(None, now, 30).is_err());
        assert!(session_deadline(Some(now + Duration::seconds(1)), now, 30).is_err());
        assert_eq!(
            session_deadline(Some(now - Duration::days(30)), now, 30).unwrap(),
            now
        );
    }

    #[test]
    fn token_ist_url_safe_und_lang_genug() {
        let token = generate_token();
        // 48 Bytes base64url-ohne-Padding = 64 Zeichen.
        assert_eq!(token.len(), 64);
        assert!(token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }

    #[test]
    fn token_ist_zufaellig() {
        assert_ne!(generate_token(), generate_token());
    }

    #[test]
    fn rollen_parsen_trimmt_und_filtert_leer() {
        assert_eq!(parse_roles(Some(" a, b ,, c ")), vec!["a", "b", "c"]);
        assert!(parse_roles(Some("")).is_empty());
        assert!(parse_roles(None).is_empty());
    }

    #[test]
    fn expires_parse_rfc3339() {
        let dt = parse_expires_at("2030-01-01T00:00:00+00:00").unwrap();
        assert_eq!(dt.to_rfc3339(), "2030-01-01T00:00:00+00:00");
    }

    #[test]
    fn expires_parse_ungueltig_ist_401() {
        let err = parse_expires_at("nicht-iso").unwrap_err();
        assert_eq!(err.status_code(), 401);
    }
}
