//! Externen Diagnosekatalog registrieren — nie kopieren.
//!
//! Ein solcher Katalog (z. B. eine mehrere Gigabyte große SQLite-Datei) bleibt
//! an seinem Ort liegen und wird nur schreibgeschützt angehängt/gelesen; in
//! der eigenen Datenbank landet ausschließlich ein schlanker Quellen-Eintrag
//! (Pfad, Name) als Zeiger darauf. `local_only` wird dabei immer erzwungen —
//! ein solcher Katalog wird nie weitergegeben.

use super::{Db, Importart, QuellArt};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection};
use std::path::Path;

impl Db {
    /// Externen Diagnosekatalog (eigene SQLite-Datei) als Quelle registrieren,
    /// ohne seine Zeilen zu kopieren. Prüft nur, ob die Datei eine gültige
    /// SQLite-Datei mit den vier erwarteten Tabellen ist. Eine erneute
    /// Registrierung unter gleichem Namen ersetzt den vorhandenen Eintrag
    /// (z. B. nach Umbenennen/Verschieben der Datei), statt ihn zu verdoppeln.
    pub fn katalog_registrieren(&self, pfad: &Path, name: &str) -> Result<i64> {
        let con = Connection::open_with_flags(pfad, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .with_context(|| crate::tr!("{a} öffnen", a = pfad.display()))?;
        for tabelle in ["zeile", "export", "rod_status", "suche"] {
            let vorhanden: i64 = con.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = ?1", [tabelle], |r| r.get(0))?;
            if vorhanden == 0 {
                bail!(crate::tr!("{a} ist kein ECUWerkbank-Diagnosekatalog (Tabelle „{b}“ fehlt).", a = pfad.display(), b = tabelle));
            }
        }
        let id = self.quelle_fuer_import(QuellArt::Manual, Importart::Katalog, name, "", &crate::tr!("nur lokal, nicht weitergeben"), &pfad.display().to_string())?;
        self.con.execute("UPDATE data_source SET local_only = 1 WHERE id = ?1", params![id])?;
        Ok(id)
    }
}

/// Live-Zeilenzahl eines externen Katalogs (keine gespeicherte Zahl — die
/// Datei bleibt die einzige Wahrheit). Für die Anzeige in der Quellen-Liste
/// und für die Suche (Task 4/5).
pub fn zeilenzahl(pfad: &Path) -> Result<u64> {
    let con = Connection::open_with_flags(pfad, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| crate::tr!("{a} öffnen", a = pfad.display()))?;
    Ok(con.query_row("SELECT COUNT(*) FROM zeile", [], |r| r.get::<_, i64>(0))? as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn testverzeichnis(marke: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static ZAEHLER: AtomicU32 = AtomicU32::new(0);
        let n = ZAEHLER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("vag-{marke}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fixture(dir: &Path) -> PathBuf {
        let pfad = dir.join("katalog.sqlite3");
        let con = rusqlite::Connection::open(&pfad).unwrap();
        con.execute_batch(
            "CREATE TABLE zeile (id INTEGER PRIMARY KEY, export_id INTEGER, abschnitt TEXT, nummer TEXT, kennung TEXT, rohtext TEXT, felder TEXT);
             CREATE TABLE export (id INTEGER PRIMARY KEY, datei TEXT, bereich TEXT, name TEXT, format TEXT, datensatz_id TEXT);
             CREATE TABLE rod_status (export_id INTEGER, abschnitt TEXT, status TEXT, belege TEXT);
             CREATE VIRTUAL TABLE suche USING fts5(rohtext, content='zeile', content_rowid='id');",
        ).unwrap();
        pfad
    }

    #[test]
    fn registriert_katalog_als_nur_lokale_manual_quelle() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture(&dir);
        let db = Db::im_speicher().unwrap();
        let id = db.katalog_registrieren(&pfad, "Testdaten-Diagnosekatalog").unwrap();
        let q = db.quellen().unwrap().into_iter().find(|q| q.id == id).unwrap();
        assert_eq!(q.art, QuellArt::Manual);
        assert_eq!(q.import, Importart::Katalog);
        assert!(q.nur_lokal);
        assert_eq!(q.herkunft, pfad.display().to_string());
    }

    #[test]
    fn erneute_registrierung_mit_gleichem_namen_ersetzt_statt_verdoppelt() {
        let dir = testverzeichnis("katalog");
        let alt = fixture(&dir);
        let db = Db::im_speicher().unwrap();
        let id1 = db.katalog_registrieren(&alt, "Testdaten-Diagnosekatalog").unwrap();
        let neu_ort = dir.join("verschoben").join("katalog.sqlite3");
        std::fs::create_dir_all(neu_ort.parent().unwrap()).unwrap();
        std::fs::rename(&alt, &neu_ort).unwrap();
        let id2 = db.katalog_registrieren(&neu_ort, "Testdaten-Diagnosekatalog").unwrap();
        assert_eq!(id1, id2);
        let q = db.quellen().unwrap();
        assert_eq!(q.iter().filter(|q| q.import == Importart::Katalog).count(), 1);
        assert_eq!(q.iter().find(|q| q.id == id2).unwrap().herkunft, neu_ort.display().to_string());
    }

    #[test]
    fn lehnt_datei_ohne_katalog_tabellen_ab() {
        let dir = testverzeichnis("katalog");
        let pfad = dir.join("leer.sqlite3");
        rusqlite::Connection::open(&pfad).unwrap();
        let db = Db::im_speicher().unwrap();
        let e = db.katalog_registrieren(&pfad, "x").unwrap_err();
        assert!(format!("{e:#}").contains("zeile"));
    }

    #[test]
    fn zeilenzahl_zaehlt_echte_tabelle() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture(&dir); // aus Task 2
        let con = rusqlite::Connection::open(&pfad).unwrap();
        con.execute("INSERT INTO zeile (export_id, abschnitt, nummer, kennung, rohtext, felder) VALUES (1,'A','1','K','Text','[]')", []).unwrap();
        assert_eq!(zeilenzahl(&pfad).unwrap(), 1);
    }
}
