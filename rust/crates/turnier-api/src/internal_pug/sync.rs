use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::Json;
use chrono::Utc;
use serde::Serialize;
use serde_json::{json, Value};

use crate::state::AppState;

use super::anchors::{self, AnchorView};
use super::error::{PugError, PugResult};
use super::render::{self, RequestRow, REQUEST_COLUMNS};
use super::require_internal;

#[derive(Debug, Clone, Copy)]
enum Filter {
    All,
    Request(i64),
    Tournament(i64),
}

#[derive(Debug, Serialize)]
struct GoneEntry {
    entity_kind: String,
    entity_id: i64,
}

fn parse_filter(pairs: &HashMap<String, String>) -> PugResult<Filter> {
    let id = |key: &str| -> PugResult<Option<i64>> {
        pairs
            .get(key)
            .map(|value| {
                value
                    .trim()
                    .parse::<i64>()
                    .ok()
                    .filter(|id| *id > 0)
                    .ok_or_else(|| PugError::invalid("Die Anfrage konnte nicht gelesen werden."))
            })
            .transpose()
    };
    match (id("request_id")?, id("tournament_id")?) {
        (Some(_), Some(_)) => Err(PugError::invalid(
            "Bitte nur request_id oder tournament_id angeben.",
        )),
        (Some(request), None) => Ok(Filter::Request(request)),
        (None, Some(tournament)) => Ok(Filter::Tournament(tournament)),
        (None, None) => Ok(Filter::All),
    }
}

pub async fn sync(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> PugResult<Json<Value>> {
    require_internal(&headers, &state)?;
    let filter = parse_filter(&query)?;
    let generated_at = Utc::now();
    let requests = requests(&state, filter).await?;
    let mut tournaments = Vec::new();
    for id in tournament_ids(&state, filter).await? {
        if let Some(view) = render::tournament_state(&state, id).await? {
            tournaments.push(view);
        }
    }
    let anchors = anchors::list(&state, anchor_scope(filter)).await?;
    let gone = gone(&state, &anchors).await?;
    Ok(Json(json!({
        "generated_at": generated_at,
        "requests": requests,
        "tournaments": tournaments,
        "anchors": anchors,
        "gone": gone,
    })))
}

fn anchor_scope(filter: Filter) -> Option<(&'static str, i64)> {
    match filter {
        Filter::All => None,
        Filter::Request(id) => Some(("request", id)),
        Filter::Tournament(id) => Some(("tournament", id)),
    }
}

async fn requests(state: &AppState, filter: Filter) -> PugResult<Vec<Value>> {
    let rows: Vec<RequestRow> = match filter {
        Filter::Tournament(_) => Vec::new(),
        Filter::Request(id) => {
            sqlx::query_as(&format!("SELECT {REQUEST_COLUMNS} WHERE r.id = $1"))
                .bind(id)
                .fetch_all(&state.pool)
                .await?
        }
        Filter::All => {
            sqlx::query_as(&format!(
                "SELECT {REQUEST_COLUMNS} WHERE r.state = 'pending' \
                 OR r.decided_at > now() - interval '24 hours' ORDER BY r.id"
            ))
            .fetch_all(&state.pool)
            .await?
        }
    };
    rows.into_iter()
        .map(|row| Ok(json!(render::request_view(row)?)))
        .collect()
}

async fn tournament_ids(state: &AppState, filter: Filter) -> PugResult<Vec<i64>> {
    Ok(match filter {
        Filter::Request(_) => Vec::new(),
        Filter::Tournament(id) => {
            sqlx::query_scalar(
                "SELECT id FROM turnier.tournaments WHERE id = $1 AND discord_mirror \
                 AND status NOT IN ('draft', 'archived')",
            )
            .bind(id)
            .fetch_all(&state.pool)
            .await?
        }
        Filter::All => {
            sqlx::query_scalar(
                "SELECT id FROM turnier.tournaments WHERE discord_mirror \
                 AND status NOT IN ('draft', 'archived') \
                 AND (status <> 'completed' OR updated_at > now() - interval '24 hours') \
                 ORDER BY id",
            )
            .fetch_all(&state.pool)
            .await?
        }
    })
}

async fn gone(state: &AppState, anchors: &[AnchorView]) -> PugResult<Vec<GoneEntry>> {
    let mut out: Vec<GoneEntry> = Vec::new();
    for anchor in anchors {
        let key = (anchor.entity_kind.as_str(), anchor.entity_id);
        if out
            .iter()
            .any(|entry| (entry.entity_kind.as_str(), entry.entity_id) == key)
        {
            continue;
        }
        if !entity_alive(state, key.0, key.1).await? {
            out.push(GoneEntry {
                entity_kind: anchor.entity_kind.clone(),
                entity_id: anchor.entity_id,
            });
        }
    }
    Ok(out)
}

async fn entity_alive(state: &AppState, kind: &str, id: i64) -> PugResult<bool> {
    let sql = match kind {
        "request" => "SELECT EXISTS(SELECT 1 FROM turnier.pug_requests WHERE id = $1)",
        _ => {
            "SELECT EXISTS(SELECT 1 FROM turnier.tournaments WHERE id = $1 \
             AND discord_mirror AND status <> 'archived')"
        }
    };
    Ok(sqlx::query_scalar(sql)
        .bind(id)
        .fetch_one(&state.pool)
        .await?)
}
