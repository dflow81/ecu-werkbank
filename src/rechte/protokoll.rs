//! Protokoll der Eingriffe: wer hat wann was an welchem Steuergerät geschrieben.
//!
//! Je Fahrzeug `…/fahrzeuge/<Schlüssel>/eingriffe.jsonl`, ohne bekanntes Fahrzeug
//! `<Datenordner>/eingriffe-ohne-fahrzeug.jsonl`. Es wird nur angehängt.
//!
//! Zu einem Eingriff gibt es zwei Zeilen mit derselben `id`: beim Holen der
//! Freigabe („begonnen“, beweist auch, dass das Protokoll schreibbar ist) und
//! beim Ende (Ergebnis). Bricht das Programm mitten im Schreiben ab, bleibt
//! „begonnen“ stehen.

use super::{Aktion, Stufe};
use crate::tr;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Art {
    /// Freigegebener Eingriff
    Eingriff,
    /// Gesperrter Versuch (Stufe reicht nicht, oder Schreiben ohne Freigabe)
    Gesperrt,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Eintrag {
    /// Gleiche id für Beginn und Ende eines Eingriffs
    pub id: u64,
    /// Unix-Zeit in Sekunden
    pub zeit: u64,
    /// Lokale Zeit zum Anzeigen („TT.MM.JJJJ HH:MM“)
    pub anzeige: String,
    pub name: String,
    pub stufe: Stufe,
    /// Unbekannt bei einem Schreibversuch ohne Freigabe
    pub aktion: Option<Aktion>,
    /// Steuergerät (UDS-Anfrage-ID „0x7E0“, TP-2.0-Adresse „01“) oder Dienst
    pub ziel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teilenummer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neu: Option<String>,
    pub ergebnis: String,
    pub art: Art,
}

impl Eintrag {
    #[cfg(test)]
    pub fn test() -> Eintrag {
        Eintrag {
            id: 1,
            zeit: 0,
            anzeige: String::new(),
            name: "Test".into(),
            stufe: Stufe::Lesen,
            aktion: Some(Aktion::FehlerLoeschen),
            ziel: "0x7E0".into(),
            teilenummer: None,
            alt: None,
            neu: None,
            ergebnis: tr!("begonnen"),
            art: Art::Eingriff,
        }
    }
}

thread_local! {
    /// Nur Tests: eigener Ordner statt Datenordner.
    static TEST_ORDNER: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

fn wurzel() -> Option<PathBuf> {
    TEST_ORDNER.with(|t| t.borrow().clone())
}

/// Datei für ein Fahrzeug (Schlüssel wie bei [`crate::vehicle::dir`]).
pub fn pfad_fahrzeug(key: &str) -> PathBuf {
    match wurzel() {
        Some(w) => w.join("fahrzeuge").join(key).join("eingriffe.jsonl"),
        None => crate::vehicle::dir(key).join("eingriffe.jsonl"),
    }
}

/// Sammeldatei, wenn kein Fahrzeug bekannt ist.
pub fn pfad_ohne_fahrzeug() -> PathBuf {
    match wurzel() {
        Some(w) => w.join("eingriffe-ohne-fahrzeug.jsonl"),
        None => crate::history::data_dir().join("eingriffe-ohne-fahrzeug.jsonl"),
    }
}

/// Eine Zeile anhängen und auf die Platte bringen. Fehler = kein Nachweis.
pub fn anhaengen(fahrzeug: Option<&str>, e: &Eintrag) -> Result<()> {
    let p = match fahrzeug {
        Some(k) => pfad_fahrzeug(k),
        None => pfad_ohne_fahrzeug(),
    };
    let ctx = || tr!("Eingriffsprotokoll {a} schreiben", a = p.display());
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).with_context(ctx)?;
    }
    let mut zeile = serde_json::to_string(e)?;
    zeile.push('\n');
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p).with_context(ctx)?;
    f.write_all(zeile.as_bytes()).with_context(ctx)?;
    f.sync_data().with_context(ctx)?;
    Ok(())
}

/// Alle Zeilen einer Datei; fehlende Datei = leer, unlesbare Zeilen werden übersprungen.
pub fn lesen_datei(p: &Path) -> Result<Vec<Eintrag>> {
    let text = match std::fs::read_to_string(p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| tr!("{a} lesen", a = p.display())),
    };
    Ok(text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
}

/// Protokoll eines Fahrzeugs.
pub fn protokoll_lesen(key: &str) -> Result<Vec<Eintrag>> {
    lesen_datei(&pfad_fahrzeug(key))
}

/// Nur Tests: Protokoll in einen eigenen, leeren Ordner umleiten (für diesen Thread).
#[cfg(test)]
pub fn test_ordner() -> TestOrdner {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("ecuwb-eingriffe-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TEST_ORDNER.with(|t| *t.borrow_mut() = Some(d.clone()));
    TestOrdner(d)
}

#[cfg(test)]
pub struct TestOrdner(PathBuf);

#[cfg(test)]
impl TestOrdner {
    pub fn wurzel(&self) -> &Path {
        &self.0
    }
    pub fn ohne_fahrzeug(&self) -> PathBuf {
        pfad_ohne_fahrzeug()
    }
    pub fn fahrzeug(&self, key: &str) -> PathBuf {
        pfad_fahrzeug(key)
    }
}

#[cfg(test)]
impl Drop for TestOrdner {
    fn drop(&mut self) {
        TEST_ORDNER.with(|t| *t.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anhaengen_und_lesen() {
        let p = test_ordner();
        let mut e = Eintrag::test();
        anhaengen(None, &e).unwrap();
        e.ergebnis = "ok".into();
        anhaengen(None, &e).unwrap();
        let alle = lesen_datei(&p.ohne_fahrzeug()).unwrap();
        assert_eq!(alle.len(), 2);
        assert_eq!(alle[1].ergebnis, "ok");
    }

    #[test]
    fn kaputte_zeile_wird_uebersprungen() {
        let p = test_ordner();
        anhaengen(None, &Eintrag::test()).unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).open(p.ohne_fahrzeug()).unwrap();
        std::io::Write::write_all(&mut f, b"{kaputt\n").unwrap();
        anhaengen(None, &Eintrag::test()).unwrap();
        assert_eq!(lesen_datei(&p.ohne_fahrzeug()).unwrap().len(), 2);
    }

    #[test]
    fn fehlende_datei_ist_leer() {
        let p = test_ordner();
        assert!(lesen_datei(&p.fahrzeug("GIBTSNICHT")).unwrap().is_empty());
    }
}
