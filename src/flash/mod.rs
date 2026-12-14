//! Flashen: Flash-Plan (`FlashPlan`) und Leser für freie Dateiformate
//! (BIN, Intel-HEX, Motorola-S19) mit `.flash.toml`-Beschreibung.

pub mod frei;
pub mod odxf;
pub mod plan;
pub mod sa2;
pub mod vorpruefung;

pub use frei::{beschreibung_pfad, intel_hex, laden, plan_aus_frei, s19, Beschreibung};
pub use odxf::{sessions, OdxSession};
pub use plan::{
    Block, DateiFormat, FlashPlan, Freischaltung, Herkunft, Pruefsumme, Quelle, Routinen, VerfahrenArt, Ziel,
};
