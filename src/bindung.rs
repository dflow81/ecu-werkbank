//! Vor dem Zurückschreiben einer Sicherung: gehört sie zu **diesem** Auto und
//! **diesem** Steuergerät?
//!
//! Regeln (gleich für Codierung und Anpassung, Terminal und Oberfläche):
//! - VIN der Sicherung ≠ VIN des Autos → immer Abbruch, nichts geschrieben.
//! - Teilenummer der Sicherung ≠ Teilenummer des Steuergeräts → immer Abbruch.
//! - Fehlt eine Seite (Sicherung ohne VIN/Teilenummer, Auto liefert keine) →
//!   Abbruch mit [`NichtPruefbar`], außer der Nutzer hat ausdrücklich
//!   „ohne Abgleich“ bestätigt (Terminal: `--ohne-abgleich`, Oberfläche: Haken).

use crate::tr;
use crate::transport::Backend;
use anyhow::{bail, Result};

/// Der Abgleich war nicht möglich (eine Seite fehlt). Die Oberfläche erkennt
/// diesen Fehler (`downcast_ref`) und bietet die ausdrückliche Bestätigung an.
#[derive(Debug, Clone, PartialEq)]
pub struct NichtPruefbar(pub String);

impl std::fmt::Display for NichtPruefbar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NichtPruefbar {}

/// Ist der Fehler „Abgleich nicht möglich“ (und nicht „passt nicht“)?
pub fn ist_nicht_pruefbar(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<NichtPruefbar>().is_some())
}

/// Gültige Fahrgestellnummer (17 Zeichen, nur Buchstaben/Ziffern), getrimmt.
pub fn gueltige_vin(vin: &str) -> Option<&str> {
    let vin = vin.trim();
    (vin.len() == 17 && vin.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(vin)
}

/// VIN, zu der eine Sicherung gehört: die gespeicherte VIN, sonst der
/// Fahrzeugordner (ist er eine VIN oder steht dort eine).
pub fn erwartete_vin(vin: Option<&str>, fahrzeug: &str) -> Option<String> {
    if let Some(v) = vin.and_then(gueltige_vin) {
        return Some(v.to_ascii_uppercase());
    }
    if let Some(v) = gueltige_vin(fahrzeug) {
        return Some(v.to_ascii_uppercase());
    }
    crate::vehicle::load(fahrzeug).and_then(|v| gueltige_vin(&v.vin).map(str::to_ascii_uppercase))
}

/// Reine Regel (ohne Bus): `erwartet` aus der Sicherung, `gelesen` vom Auto.
pub fn vin_regel(erwartet: Option<&str>, gelesen: Option<&str>, ohne_abgleich: bool) -> Result<()> {
    match (erwartet, gelesen) {
        (Some(e), Some(g)) if !e.eq_ignore_ascii_case(g.trim()) => {
            bail!(tr!("Die Sicherung gehört zu {a}, angeschlossen ist {b} — nichts geschrieben.", a = e, b = g.trim()))
        }
        (Some(_), Some(_)) => Ok(()),
        _ if ohne_abgleich => Ok(()),
        (None, _) => Err(NichtPruefbar(tr!("Die Sicherung enthält keine VIN — der Abgleich mit dem Auto ist nicht möglich. Nichts geschrieben (ausdrücklich ohne Abgleich: --ohne-abgleich bzw. Haken setzen).")).into()),
        (Some(_), None) => Err(NichtPruefbar(tr!("Die VIN des Autos ist nicht lesbar — der Abgleich mit der Sicherung ist nicht möglich. Nichts geschrieben (Zündung an? Ausdrücklich ohne Abgleich: --ohne-abgleich bzw. Haken setzen).")).into()),
    }
}

/// VIN des angeschlossenen Autos lesen und mit der Sicherung abgleichen.
pub fn vin_pruefen(be: &Backend, erwartet: Option<&str>, ohne_abgleich: bool) -> Result<()> {
    // nur lesen, wenn es etwas zu vergleichen gibt
    let gelesen = if erwartet.is_some() { crate::profil::quick_vin(be) } else { None };
    vin_regel(erwartet, gelesen.as_deref(), ohne_abgleich)
}

fn teil_norm(t: &str) -> String {
    t.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase()
}

/// Teilenummer des Steuergeräts mit der Sicherung abgleichen (Regel wie bei der VIN).
pub fn teil_regel(gesichert: &str, gelesen: Option<&str>, ohne_abgleich: bool) -> Result<()> {
    let (s, g) = (teil_norm(gesichert), gelesen.map(teil_norm).unwrap_or_default());
    match (s.is_empty(), g.is_empty()) {
        (false, false) if s != g => bail!(tr!("Anderes Steuergerät: in der Sicherung {a}, verbaut ist {b} — nichts geschrieben.", a = gesichert.trim(), b = gelesen.unwrap_or("").trim())),
        (false, false) => Ok(()),
        _ if ohne_abgleich => Ok(()),
        (true, _) => Err(NichtPruefbar(tr!("Die Sicherung enthält keine Teilenummer für dieses Steuergerät — Abgleich nicht möglich. Nichts geschrieben.")).into()),
        (false, true) => Err(NichtPruefbar(tr!("Die Teilenummer des Steuergeräts ist nicht lesbar — Abgleich nicht möglich. Nichts geschrieben.")).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "WVWZZZ1KZAW000001";
    const B: &str = "WVWZZZ1KZAW000002";

    #[test]
    fn vin_regeln() {
        assert!(vin_regel(Some(A), Some(A), false).is_ok());
        assert!(vin_regel(Some(A), Some(&A.to_lowercase()), false).is_ok());
        // falsches Auto: auch mit Bestätigung nie
        let e = vin_regel(Some(A), Some(B), true).unwrap_err();
        assert!(!ist_nicht_pruefbar(&e) && e.to_string().contains(B));
        // eine Seite fehlt: nur mit ausdrücklicher Bestätigung
        let e = vin_regel(None, Some(A), false).unwrap_err();
        assert!(ist_nicht_pruefbar(&e));
        assert!(ist_nicht_pruefbar(&vin_regel(Some(A), None, false).unwrap_err()));
        assert!(vin_regel(None, None, true).is_ok());
        assert!(vin_regel(Some(A), None, true).is_ok());
    }

    #[test]
    fn teil_regeln() {
        assert!(teil_regel("5K0 937 086 A", Some("5K0937086A"), false).is_ok());
        let e = teil_regel("5K0937086A", Some("1K0937049N"), true).unwrap_err();
        assert!(!ist_nicht_pruefbar(&e));
        assert!(ist_nicht_pruefbar(&teil_regel("", Some("1K0"), false).unwrap_err()));
        assert!(ist_nicht_pruefbar(&teil_regel("1K0", None, false).unwrap_err()));
        assert!(teil_regel("1K0", None, true).is_ok());
    }

    #[test]
    fn erwartete_vin_aus_sicherung_oder_ordner() {
        assert_eq!(erwartete_vin(Some(A), "x").as_deref(), Some(A));
        assert_eq!(erwartete_vin(Some("kaputt"), B).as_deref(), Some(B));
        assert_eq!(erwartete_vin(None, "ordner-ohne-vin-xyz"), None);
    }

    #[test]
    fn simulation_vin_wird_gelesen() {
        let _s = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::sim::reset();
        let be = Backend::Demo;
        assert!(vin_pruefen(&be, Some(crate::sim::vin()), false).is_ok());
        assert!(vin_pruefen(&be, Some(A.replace('1', "9").as_str()), true).is_err());
    }
}
