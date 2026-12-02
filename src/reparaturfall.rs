//! Reparaturfall über mehrere Sitzungen: Vorher-Scan, Arbeiten, Fehler löschen,
//! Probefahrt, Nachprüfung. Der Stand liegt im Fahrzeugordner (`reparaturfall.toml`)
//! und überlebt Neustart, Adapter- und Fahrzeugwechsel.
//!
//! Gespeichert wird nur, was schon passiert ist. Jede Aktion am Auto prüft weiter selbst
//! die Fahrgestellnummer ([`crate::repair::loeschen_geprueft`], [`crate::repair::zuordnen`]) —
//! ein fortgesetzter Fall gibt dafür keine Freigabe.

use crate::report::ScanReport;
use crate::tr;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Fall {
    /// Dateiname des Vorher-Scans in der Historie des Fahrzeugs (z. B. `1796232464.toml`).
    /// Nur der Name: Der Ordner kann sich ändern (Umbenennung Kennzeichen → VIN).
    pub vorher: String,
    /// Fahrgestellnummer des Vorher-Scans (leer = keine lesbar)
    #[serde(default)]
    pub vin: String,
    /// Zeitpunkt des Vorher-Scans (Anzeige)
    #[serde(default)]
    pub begonnen: String,
    /// Durchgeführte Arbeiten (wird fortlaufend gespeichert)
    #[serde(default)]
    pub arbeiten: String,
    /// Fehler gelöscht: (Zeit, Ergebnis)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geloescht: Option<(String, String)>,
    /// Probefahrten: (Zeit, Notiz)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub probefahrten: Vec<(String, String)>,
}

impl Fall {
    /// Ablauf als Zeilen für den Reparaturbericht und die Anzeige.
    pub fn verlauf(&self) -> Vec<String> {
        let mut z = vec![tr!("{a}: Vorher-Stand gesichert", a = self.begonnen)];
        if let Some((t, e)) = &self.geloescht {
            z.push(tr!("{a}: Fehler gelöscht ({b})", a = t, b = e));
        }
        for (t, n) in &self.probefahrten {
            z.push(if n.trim().is_empty() { tr!("{a}: Probefahrt", a = t) } else { tr!("{a}: Probefahrt — {b}", a = t, b = n.trim()) });
        }
        z
    }

    /// Was als Nächstes dran ist (Hinweis beim Fortsetzen).
    pub fn naechster_schritt(&self) -> String {
        if self.geloescht.is_none() {
            tr!("Nächster Schritt: reparieren, dann Fehler löschen.")
        } else if self.probefahrten.is_empty() {
            tr!("Nächster Schritt: Probefahrt.")
        } else {
            tr!("Nächster Schritt: nachher prüfen » Reparaturbericht.")
        }
    }

    /// Arbeiten plus Ablauf — so steht es im Reparaturbericht.
    pub fn bericht_text(&self, arbeiten: &str) -> String {
        let mut t = arbeiten.trim().to_string();
        let v = self.verlauf();
        if v.len() > 1 {
            if !t.is_empty() {
                t.push_str("\n\n");
            }
            t.push_str(&tr!("Ablauf:"));
            for z in v {
                t.push_str("\n  ");
                t.push_str(&z);
            }
        }
        t
    }

    /// Vorher-Scan aus der Historie des Fahrzeugs laden.
    pub fn vorher_laden(&self, key: &str) -> Result<ScanReport> {
        let p = crate::history::history_dir(key).join(&self.vorher);
        crate::history::load(&p).with_context(|| tr!("Vorher-Scan des Reparaturfalls nicht lesbar: {a}", a = p.display()))
    }
}

fn pfad(key: &str) -> PathBuf {
    crate::vehicle::dir(key).join("reparaturfall.toml")
}

/// Offener Reparaturfall des Fahrzeugs (None = keiner oder unlesbar).
pub fn laden(key: &str) -> Option<Fall> {
    if key.is_empty() {
        return None;
    }
    toml::from_str(&crate::ablage::lesen(pfad(key)).ok()?).ok()
}

pub fn speichern(key: &str, f: &Fall) -> Result<()> {
    anyhow::ensure!(!key.is_empty(), "{}", tr!("Reparaturfall: kein Fahrzeug"));
    crate::ablage::schreiben(pfad(key), toml::to_string(f)?).with_context(|| tr!("Reparaturfall speichern"))
}

/// Fall beenden (nach dem Reparaturbericht) oder abbrechen. Der Vorher-Scan bleibt in der Historie.
pub fn beenden(key: &str) -> Result<()> {
    let p = pfad(key);
    if crate::ablage::existiert(&p) {
        crate::ablage::entfernen(&p)?;
    }
    Ok(())
}

/// Neuen Fall zum gerade gesicherten Vorher-Scan anlegen (ersetzt einen offenen Fall).
pub fn beginnen(vorher_pfad: &std::path::Path, r: &ScanReport) -> Result<Fall> {
    let f = Fall {
        vorher: vorher_pfad.file_name().map(|n| n.to_string_lossy().to_string()).context("Dateiname des Vorher-Scans")?,
        vin: r.vin.clone().unwrap_or_default(),
        begonnen: r.created.clone(),
        ..Default::default()
    };
    speichern(&r.vehicle, &f)?;
    Ok(f)
}

/// Fall ändern und gleich speichern (z. B. Arbeiten, Löschen, Probefahrt).
pub fn aendern(key: &str, f: impl FnOnce(&mut Fall)) -> Result<Fall> {
    let mut fall = laden(key).with_context(|| tr!("Kein offener Reparaturfall für {a}.", a = key))?;
    f(&mut fall);
    speichern(key, &fall)?;
    Ok(fall)
}

/// Jetzt als „TT.MM.JJJJ HH:MM“.
pub fn jetzt() -> String {
    crate::report::now_local()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fall_ueberlebt_neustart_und_umbenennung() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("vag-repfall-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::env::set_var("VAG_DATA_DIR", &d);
        let v = crate::vehicle::create("T-RF 1", "", "Demo").unwrap();
        let mut r = ScanReport { created: "01.12.2026 10:00".into(), timestamp: 1_796_000_000, vehicle: v.key.clone(), ..Default::default() };
        let p = crate::repair::vorher_festhalten(&mut r).unwrap();
        let f = beginnen(&p, &r).unwrap();
        assert_eq!(laden(&v.key), Some(f.clone()));
        assert!(f.naechster_schritt().contains("Fehler löschen"));
        aendern(&v.key, |f| {
            f.arbeiten = "Zündspule".into();
            f.geloescht = Some(("02.12.2026 09:00".into(), "3 von 3".into()));
            f.probefahrten.push(("02.12.2026 10:00".into(), "20 km".into()));
        })
        .unwrap();
        // „Neustart“: alles aus der Datei
        let f = laden(&v.key).unwrap();
        assert_eq!(f.vorher_laden(&v.key).unwrap().created, "01.12.2026 10:00");
        assert!(f.naechster_schritt().contains("nachher prüfen"));
        let t = f.bericht_text("Zündspule");
        assert!(t.starts_with("Zündspule\n\nAblauf:") && t.contains("Probefahrt — 20 km") && t.contains("Fehler gelöscht (3 von 3)"), "{t}");
        // Ordner wird umbenannt (VIN gelesen): Fall und Vorher-Scan ziehen mit
        let mut neu = crate::vehicle::load(&v.key).unwrap();
        neu.vin = "WVWZZZ1KZAW000123".into();
        let neu = crate::vehicle::update(neu).unwrap();
        assert_ne!(neu.key, v.key);
        let f = laden(&neu.key).expect("Fall im neuen Ordner");
        assert!(f.vorher_laden(&neu.key).is_ok());
        assert!(laden(&v.key).is_none());
        beenden(&neu.key).unwrap();
        assert!(laden(&neu.key).is_none());
        assert!(aendern(&neu.key, |_| {}).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
