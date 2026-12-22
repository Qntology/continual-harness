use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SurfaceKind {
    Emulator,
    Showdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GameTitle {
    Red,
    Emerald,
    Showdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Ruleset {
    Gen1,
    Gen3,
    Gen9,
}

impl GameTitle {
    pub fn ruleset(self) -> Ruleset {
        match self {
            GameTitle::Red => Ruleset::Gen1,
            GameTitle::Emerald => Ruleset::Gen3,
            GameTitle::Showdown => Ruleset::Gen9,
        }
    }
    pub fn surface(self) -> SurfaceKind {
        match self {
            GameTitle::Showdown => SurfaceKind::Showdown,
            _ => SurfaceKind::Emulator,
        }
    }
    /// Server `GAME_TYPE` string.
    pub fn game_arg(self) -> &'static str {
        match self {
            GameTitle::Red => "red",
            GameTitle::Emerald => "emerald",
            GameTitle::Showdown => "showdown",
        }
    }
}

/// Standard `screen_key` set (PRD 7.3 plus the two research extensions).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ScreenKind {
    FieldOverworld,
    SafariHud,
    BattleRoot,
    BattleMoves,
    BattleTarget2v2,
    BagScroll,
    PartySwitch,
    ShopModal4Depth,
    VendingModal,
    PcStorage,
    ModalConfirm,
    Dialog,
    Unknown,
}

impl ScreenKind {
    pub fn key(self) -> &'static str {
        match self {
            ScreenKind::FieldOverworld => "ui:field_overworld",
            ScreenKind::SafariHud => "ui:safari_hud",
            ScreenKind::BattleRoot => "ui:battle_root",
            ScreenKind::BattleMoves => "ui:battle_moves",
            ScreenKind::BattleTarget2v2 => "ui:battle_target_2v2",
            ScreenKind::BagScroll => "ui:bag_scroll",
            ScreenKind::PartySwitch => "ui:party_switch",
            ScreenKind::ShopModal4Depth => "ui:shop_modal_4depth",
            ScreenKind::VendingModal => "ui:vending_modal",
            ScreenKind::PcStorage => "ui:pc_storage",
            ScreenKind::ModalConfirm => "ui:modal_confirm",
            ScreenKind::Dialog => "ui:dialog",
            ScreenKind::Unknown => "ui:unknown",
        }
    }
    pub const ALL: [ScreenKind; 13] = [
        ScreenKind::FieldOverworld,
        ScreenKind::SafariHud,
        ScreenKind::BattleRoot,
        ScreenKind::BattleMoves,
        ScreenKind::BattleTarget2v2,
        ScreenKind::BagScroll,
        ScreenKind::PartySwitch,
        ScreenKind::ShopModal4Depth,
        ScreenKind::VendingModal,
        ScreenKind::PcStorage,
        ScreenKind::ModalConfirm,
        ScreenKind::Dialog,
        ScreenKind::Unknown,
    ];
    /// Tactical (slot assignment) vs spatial (tile dedup) routing.
    pub fn is_spatial(self) -> bool {
        matches!(self, ScreenKind::FieldOverworld | ScreenKind::SafariHud)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BattleContext {
    None,
    Wild,
    Trainer,
    Boss,
    Double,
    Pvp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Polarity {
    Battle,
    Move,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TieKind {
    Decisive,
    Contested,
    Tied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolvedPlane {
    Reflex,
    Cognitive,
    RuleFallback,
    Abstained,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NegKind {
    LabelEcho = 0,
    ValueCF = 1,
    SiblingField = 2,
    Chrome = 3,
    StalePriorOverride = 4,
}

impl NegKind {
    pub fn from_u8(v: u8) -> Option<NegKind> {
        Some(match v {
            0 => NegKind::LabelEcho,
            1 => NegKind::ValueCF,
            2 => NegKind::SiblingField,
            3 => NegKind::Chrome,
            4 => NegKind::StalePriorOverride,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SplitKind {
    Diag,
    Holdout,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum TypeError {
    #[error("unknown button '{0}' (strict parse: never defaults to A)")]
    UnknownButton(String),
    #[error("button {0:?} is not valid for {1:?}")]
    InvalidForTitle(crate::Button, GameTitle),
    #[error("non-finite value in {0}")]
    NonFinite(&'static str),
}
