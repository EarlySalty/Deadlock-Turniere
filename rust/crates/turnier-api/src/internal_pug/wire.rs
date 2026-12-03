use axum::body::Bytes;
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};

use super::error::{PugError, PugResult};

pub fn parse_body<T: DeserializeOwned>(body: &Bytes) -> PugResult<T> {
    serde_json::from_slice(body)
        .map_err(|_| PugError::invalid("Die Anfrage konnte nicht gelesen werden."))
}

pub fn parse_path_id(raw: &str) -> PugResult<i64> {
    raw.parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| PugError::not_found("Nicht gefunden."))
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawSnowflake {
    Text(String),
    Number(i64),
}

pub fn snowflake<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    let id = match RawSnowflake::deserialize(deserializer)? {
        RawSnowflake::Text(text) => text.trim().parse::<i64>().map_err(D::Error::custom)?,
        RawSnowflake::Number(number) => number,
    };
    if id <= 0 {
        return Err(D::Error::custom("Discord-ID muss positiv sein"));
    }
    Ok(id)
}

pub fn optional_player_id<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i64>, D::Error> {
    let Some(raw) = Option::<RawSnowflake>::deserialize(deserializer)? else {
        return Ok(None);
    };
    let id = match raw {
        RawSnowflake::Text(text) => text.trim().parse::<i64>().map_err(D::Error::custom)?,
        RawSnowflake::Number(number) => number,
    };
    if id == 0 {
        return Err(D::Error::custom("Spieler-ID darf nicht 0 sein"));
    }
    Ok(Some(id))
}

pub fn optional_snowflake<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<i64>, D::Error> {
    #[derive(Deserialize)]
    struct Wrapped(#[serde(deserialize_with = "snowflake")] i64);
    Ok(Option::<Wrapped>::deserialize(deserializer)?.map(|Wrapped(id)| id))
}

pub fn snowflake_list<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    let raw: Vec<RawSnowflake> = Vec::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .map(|entry| match entry {
            RawSnowflake::Text(text) => text.trim().to_string(),
            RawSnowflake::Number(number) => number.to_string(),
        })
        .collect())
}

pub fn id_text(id: i64) -> String {
    id.to_string()
}

pub fn render_hash<T: Serialize>(value: &T) -> PugResult<String> {
    let bytes = serde_json::to_vec(value).map_err(|error| {
        tracing::error!(%error, "PUG-Schnittstelle: Darstellung nicht serialisierbar");
        PugError::internal()
    })?;
    Ok(Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[derive(Debug, Clone, Serialize)]
pub struct Hashed<T: Serialize> {
    #[serde(flatten)]
    pub body: T,
    pub render_hash: String,
}

impl<T: Serialize> Hashed<T> {
    pub fn new(body: T) -> PugResult<Self> {
        let render_hash = render_hash(&body)?;
        Ok(Self { body, render_hash })
    }
}

pub fn truncate_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}
