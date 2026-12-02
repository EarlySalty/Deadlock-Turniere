//! Alle Domänen-Enums als ein Satz typsicherer Werte.
//!
//! Jedes Enum bildet exakt das Vokabular des Python-Originals ab und wird sowohl
//! über `serde` (Wire-Format) als auch über `sqlx::Type` (TEXT-Spalten) als
//! kleingeschriebener String repräsentiert. Damit ersetzt EIN Typ die früheren
//! Magic-Strings, die verstreut in Routen und SQL standen.

use serde::{Deserialize, Serialize};

/// Makro für die wiederkehrende Ableitungs-Salve eines String-Enums.
macro_rules! str_enum {
    (
        $(#[$meta:meta])*
        $name:ident { $( $variant:ident ),+ $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type)]
        #[serde(rename_all = "snake_case")]
        #[sqlx(type_name = "text", rename_all = "snake_case")]
        pub enum $name {
            $( $variant ),+
        }
    };
}

str_enum! {
    /// Lebenszyklus eines Turniers.
    TournamentStatus { Draft, Registration, Checkin, GroupPhase, Bracket, Completed, Archived }
}

impl TournamentStatus {
    pub const ALL: [Self; 7] = [
        Self::Draft,
        Self::Registration,
        Self::Checkin,
        Self::GroupPhase,
        Self::Bracket,
        Self::Completed,
        Self::Archived,
    ];
    pub const PLANNED: [Self; 5] = [
        Self::Draft,
        Self::Registration,
        Self::Checkin,
        Self::GroupPhase,
        Self::Bracket,
    ];
    pub const PARTICIPATING: [Self; 4] = [
        Self::Registration,
        Self::Checkin,
        Self::GroupPhase,
        Self::Bracket,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Registration => "registration",
            Self::Checkin => "checkin",
            Self::GroupPhase => "group_phase",
            Self::Bracket => "bracket",
            Self::Completed => "completed",
            Self::Archived => "archived",
        }
    }

    pub fn registration_window_open(self) -> bool {
        matches!(self, Self::Registration | Self::Checkin)
    }

    pub fn is_match_phase(self) -> bool {
        matches!(self, Self::GroupPhase | Self::Bracket)
    }
}

impl std::fmt::Display for TournamentStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

str_enum! {
    /// Zustand eines einzelnen Matches (Gruppe oder Bracket).
    MatchStatus { Pending, Checkin, LobbyCreated, InProgress, Completed, Forfeit, Cancelled }
}

str_enum! {
    /// Bracket-Seite eines Matches.
    BracketType { Winners, Losers, GrandFinal }
}

str_enum! {
    /// Bracket-Verfahren.
    BracketFormat { SingleElimination, DoubleElimination }
}

str_enum! {
    /// Aus der Teamanzahl abgeleiteter (oder admin-erzwungener) Turnier-Modus.
    TournamentMode { GroupStage, BracketOnly, League }
}

str_enum! {
    /// Spielmodus, der das Hero-Assignment und die Lobby beeinflusst.
    TournamentGameMode { Standard, Mirror, AllSame, RandomHeroes, SingleLane }
}

str_enum! {
    /// Vordefinierte Lobby-Einstellungs-Presets.
    LobbySettingsPreset {
        Standard, FastMode, HighDamage, LowGravity, SpeedMode, GlassCannon,
        RichStart, ChaosMode, AllSameHero, Immortal, Custom,
    }
}

str_enum! {
    /// Rolle eines Mitglieds innerhalb eines Teams.
    TeamRole { Captain, Member }
}

str_enum! {
    /// Aufnahmestatus eines Teams (offen, Bewerbung nötig, geschlossen).
    RecruitmentStatus { Open, Application, Closed }
}

str_enum! {
    /// Einladungspolitik eines Turniers.
    InviteMode { Always, Window, Never, SoloOnly }
}

str_enum! {
    TeamFormation { Auto, CaptainPick, Players, Orga }
}

impl TeamFormation {
    pub fn effective(self, invite_mode: InviteMode) -> Self {
        if invite_mode == InviteMode::SoloOnly {
            self
        } else {
            Self::Players
        }
    }

    pub fn requires_solo_only(self) -> bool {
        !matches!(self, Self::Players)
    }

    pub fn check_invite_mode(self, invite_mode: InviteMode) -> Result<(), String> {
        let solo = invite_mode == InviteMode::SoloOnly;
        if self.requires_solo_only() && !solo {
            return Err("Diese Teambildung ist nur mit Solo-Anmeldungen möglich.".to_string());
        }
        if !self.requires_solo_only() && solo {
            return Err("Spieler-Teams brauchen eine Einladungsoption mit Teams.".to_string());
        }
        Ok(())
    }
}

str_enum! {
    MatchFormat { Tournament, SingleMatch }
}

str_enum! {
    /// Status einer Team-Einladung.
    InvitationStatus { Pending, Accepted, Rejected, Expired }
}

str_enum! {
    /// Status einer Team-Bewerbung.
    ApplicationStatus { Pending, Accepted, Rejected }
}

str_enum! {
    /// Herkunft eines Match-Ergebnisses.
    ResultSource { Manual, Automatic }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialisiert_als_snake_case_string() {
        assert_eq!(
            serde_json::to_string(&TournamentStatus::GroupPhase).unwrap(),
            "\"group_phase\""
        );
        assert_eq!(
            serde_json::to_string(&MatchStatus::LobbyCreated).unwrap(),
            "\"lobby_created\""
        );
        assert_eq!(
            serde_json::to_string(&BracketType::GrandFinal).unwrap(),
            "\"grand_final\""
        );
        assert_eq!(
            serde_json::to_string(&TournamentGameMode::RandomHeroes).unwrap(),
            "\"random_heroes\""
        );
    }

    #[test]
    fn status_as_str_matches_the_wire_name() {
        for status in TournamentStatus::ALL {
            assert_eq!(
                serde_json::to_string(&status).unwrap(),
                format!("\"{}\"", status.as_str())
            );
        }
    }

    #[test]
    fn formation_matrix_and_effective_rule() {
        assert_eq!(
            TeamFormation::Auto.effective(InviteMode::Always),
            TeamFormation::Players
        );
        assert_eq!(
            TeamFormation::CaptainPick.effective(InviteMode::SoloOnly),
            TeamFormation::CaptainPick
        );
        assert!(TeamFormation::Auto
            .check_invite_mode(InviteMode::SoloOnly)
            .is_ok());
        assert!(TeamFormation::Auto
            .check_invite_mode(InviteMode::Window)
            .is_err());
        assert!(TeamFormation::Players
            .check_invite_mode(InviteMode::SoloOnly)
            .is_err());
        assert!(TeamFormation::Players
            .check_invite_mode(InviteMode::Never)
            .is_ok());
        assert_eq!(
            serde_json::to_string(&TeamFormation::CaptainPick).unwrap(),
            "\"captain_pick\""
        );
        assert_eq!(
            serde_json::to_string(&MatchFormat::SingleMatch).unwrap(),
            "\"single_match\""
        );
    }

    #[test]
    fn deserialisiert_python_werte() {
        let s: TournamentMode = serde_json::from_str("\"bracket_only\"").unwrap();
        assert_eq!(s, TournamentMode::BracketOnly);
        let p: LobbySettingsPreset = serde_json::from_str("\"all_same_hero\"").unwrap();
        assert_eq!(p, LobbySettingsPreset::AllSameHero);
    }
}
