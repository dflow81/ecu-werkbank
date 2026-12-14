//! Flashen: gemeinsamer Flash-Plan ([`FlashPlan`]) aus freien Dateien
//! (BIN, Intel-HEX, Motorola-S19 mit `.flash.toml`-Beschreibung, siehe [`frei`]) und aus
//! unverschlüsselten ODX/PDX-Dateien des Nutzers ([`odxf`]). Dazu die Vorprüfungen
//! ([`vorpruefung`]), der Ablauf über UDS mit Abbruch/Wiederaufnahme ([`ablauf`]), das
//! Freischaltverfahren aus der Datei ([`sa2`]) und das Auslesen vorhandener Software
//! ([`auslesen`]). Entschlüsselt wird nichts; verschlüsselte Blöcke gehen unverändert ans
//! Steuergerät.

pub mod ablauf;
pub mod auslesen;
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
pub use ablauf::{abbruch_anfordern, flashen, stand_loeschen, wiederaufnahme_stand, Abschluss, Schritt};
