use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::state::AppState;

use super::error::{PugError, PugResult};
use super::require_internal;
use super::wire::{id_text, optional_snowflake, parse_body};

const HASH_MAX: usize = 128;

#[derive(Debug, Clone, Serialize)]
pub struct AnchorView {
    pub entity_kind: String,
    pub entity_id: i64,
    pub slot: String,
    pub channel_id: String,
    pub message_id: String,
    pub render_hash: String,
    pub updated_at: DateTime<Utc>,
}

type AnchorRow = (String, i64, String, i64, i64, String, DateTime<Utc>);

fn anchor_view(row: AnchorRow) -> AnchorView {
    let (entity_kind, entity_id, slot, channel_id, message_id, render_hash, updated_at) = row;
    AnchorView {
        entity_kind,
        entity_id,
        slot,
        channel_id: id_text(channel_id),
        message_id: id_text(message_id),
        render_hash,
        updated_at,
    }
}

const ANCHOR_COLUMNS: &str =
    "entity_kind, entity_id, slot, channel_id, message_id, render_hash, updated_at";

pub async fn list(state: &AppState, scope: Option<(&str, i64)>) -> PugResult<Vec<AnchorView>> {
    let rows: Vec<AnchorRow> = match scope {
        Some((kind, id)) => {
            sqlx::query_as(&format!(
                "SELECT {ANCHOR_COLUMNS} FROM turnier.discord_message_anchors \
                 WHERE entity_kind = $1 AND entity_id = $2 ORDER BY slot"
            ))
            .bind(kind)
            .bind(id)
            .fetch_all(&state.pool)
            .await?
        }
        None => {
            sqlx::query_as(&format!(
                "SELECT {ANCHOR_COLUMNS} FROM turnier.discord_message_anchors \
                 ORDER BY entity_kind, entity_id, slot"
            ))
            .fetch_all(&state.pool)
            .await?
        }
    };
    Ok(rows.into_iter().map(anchor_view).collect())
}

#[derive(Debug, Deserialize)]
struct AnchorBody {
    entity_kind: String,
    entity_id: i64,
    slot: String,
    #[serde(default, deserialize_with = "optional_snowflake")]
    channel_id: Option<i64>,
    #[serde(default, deserialize_with = "optional_snowflake")]
    message_id: Option<i64>,
    render_hash: Option<String>,
    #[serde(default)]
    delete: bool,
}

fn check_key(body: &AnchorBody) -> PugResult<()> {
    let valid = match body.entity_kind.as_str() {
        "request" => body.slot == "request",
        "tournament" => matches!(body.slot.as_str(), "signup" | "captain_pick" | "teams"),
        _ => false,
    };
    if !valid || body.entity_id <= 0 {
        return Err(PugError::invalid(
            "Unbekannte Kombination aus entity_kind und slot.",
        ));
    }
    Ok(())
}

struct Target {
    channel_id: i64,
    message_id: i64,
    render_hash: String,
}

fn target(body: &AnchorBody) -> PugResult<Target> {
    let render_hash = body
        .render_hash
        .as_deref()
        .map(str::trim)
        .filter(|hash| !hash.is_empty() && hash.chars().count() <= HASH_MAX);
    match (body.channel_id, body.message_id, render_hash) {
        (Some(channel_id), Some(message_id), Some(hash)) => Ok(Target {
            channel_id,
            message_id,
            render_hash: hash.to_string(),
        }),
        _ => Err(PugError::invalid(
            "channel_id, message_id und render_hash sind Pflicht.",
        )),
    }
}

pub async fn upsert(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> PugResult<Json<Value>> {
    require_internal(&headers, &state)?;
    let body: AnchorBody = parse_body(&body)?;
    check_key(&body)?;
    if body.delete {
        sqlx::query(
            "DELETE FROM turnier.discord_message_anchors \
             WHERE entity_kind = $1 AND entity_id = $2 AND slot = $3",
        )
        .bind(&body.entity_kind)
        .bind(body.entity_id)
        .bind(&body.slot)
        .execute(&state.pool)
        .await?;
        return Ok(Json(json!({ "deleted": true })));
    }
    let target = target(&body)?;
    let row: AnchorRow = sqlx::query_as(&format!(
        "INSERT INTO turnier.discord_message_anchors \
         (entity_kind, entity_id, slot, channel_id, message_id, render_hash, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, now()) \
         ON CONFLICT (entity_kind, entity_id, slot) DO UPDATE SET \
           channel_id = EXCLUDED.channel_id, message_id = EXCLUDED.message_id, \
           render_hash = EXCLUDED.render_hash, updated_at = now() \
         RETURNING {ANCHOR_COLUMNS}"
    ))
    .bind(&body.entity_kind)
    .bind(body.entity_id)
    .bind(&body.slot)
    .bind(target.channel_id)
    .bind(target.message_id)
    .bind(&target.render_hash)
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(json!({ "anchor": anchor_view(row) })))
}
