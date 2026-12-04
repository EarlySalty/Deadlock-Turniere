//! `turnier-api`: die HTTP-Schicht (axum) des Turnier-Backends.
//!
//! Verdrahtet die Domänen-Crates zu einer API: [`AppState`] hält die Handles,
//! [`build_router`] baut den Router aus den Router-Modulen, die Extractoren
//! ([`AuthUser`]/[`ModUser`]/[`AdminUser`]) setzen die Auth-Gates durch und
//! [`WebError`] übersetzt Domänenfehler in FastAPI-kompatible Responses.
//!
//! Diese Crate enthält keine Geschäftslogik; sie liest Requests, ruft die
//! Domänen-Crates und formt Responses.

pub mod app;
pub(crate) mod db;
pub mod error;
pub mod extract;
mod proposal_lock;
pub mod rate_limit;
pub mod state;

pub mod account;
pub mod admin;
pub mod auth;
pub mod captain_pick;
pub mod comp;
pub mod consent;
pub mod draft;
pub mod hud;
pub mod internal_automatik;
pub mod internal_lobby;
pub mod internal_pug;
pub mod internal_scrims;
pub mod leaderboard;
pub mod league_view;
pub mod mcp;
pub mod observer;
pub mod operations;
pub mod public;
pub mod scrim_lobby;
pub mod test_mode;

pub use app::build_router;
pub use error::{WebError, WebResult};
pub use extract::{AdminUser, AuthUser, ModUser, OptionalUser};
pub use state::{AppState, BuildError};
