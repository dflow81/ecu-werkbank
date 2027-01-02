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

/// Suchfilter für den externen Katalog. Leere Felder schränken nichts ein;
/// alle gesetzten Felder werden UND-verknüpft.
#[derive(Debug, Clone, Default)]
pub struct KatalogFilter {
    /// Volltextsuche über den Rohtext (FTS5-`MATCH`).
    pub freitext: String,
    /// Exakter Dateiname des Exports (`export.datei`).
    pub datei: String,
    /// Exakte Kennung der Zeile.
    pub kennung: String,
    /// Exakter Abschnitt der Zeile.
    pub abschnitt: String,
    /// Exakter Status aus `rod_status`.
    pub status: String,
}

/// Eine Zeile aus dem externen Katalog, wie sie für die Anzeige gebraucht wird.
#[derive(Debug, Clone)]
pub struct KatalogZeile {
    pub id: i64,
    pub export_id: i64,
    pub abschnitt: String,
    pub nummer: String,
    pub kennung: String,
    pub rohtext: String,
}

/// Durchsucht den externen Katalog seitenweise per Keyset-Paginierung: es
/// werden nur Zeilen mit `id > nach_id` geliefert, aufsteigend sortiert, bis
/// zu `grenze` Stück. Die letzte `id` einer Seite ist der Startpunkt der
/// nächsten. Kein `OFFSET`, damit auch große Kataloge konstant schnell bleiben.
/// Alle Filterwerte werden als Parameter gebunden, nie in den SQL-Text kopiert.
pub fn suche(pfad: &Path, filter: &KatalogFilter, nach_id: i64, grenze: u32) -> Result<Vec<KatalogZeile>> {
    let con = Connection::open_with_flags(pfad, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| crate::tr!("{a} öffnen", a = pfad.display()))?;
    let mut sql = String::from("SELECT z.id, z.export_id, z.abschnitt, z.nummer, z.kennung, z.rohtext FROM zeile z");
    let mut bedingungen = vec!["z.id > ?1".to_string()];
    let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(nach_id)];
    if !filter.freitext.is_empty() {
        sql.push_str(" JOIN suche s ON s.rowid = z.id");
        bedingungen.push(format!("s.rohtext MATCH ?{}", args.len() + 1));
        args.push(Box::new(filter.freitext.clone()));
    }
    if !filter.datei.is_empty() {
        sql.push_str(" JOIN export e ON e.id = z.export_id");
        bedingungen.push(format!("e.datei = ?{}", args.len() + 1));
        args.push(Box::new(filter.datei.clone()));
    }
    if !filter.kennung.is_empty() {
        bedingungen.push(format!("z.kennung = ?{}", args.len() + 1));
        args.push(Box::new(filter.kennung.clone()));
    }
    if !filter.abschnitt.is_empty() {
        bedingungen.push(format!("z.abschnitt = ?{}", args.len() + 1));
        args.push(Box::new(filter.abschnitt.clone()));
    }
    if !filter.status.is_empty() {
        // EXISTS statt JOIN: rod_status hat keinen eindeutigen Schlüssel, ein JOIN
        // würde dieselbe Zeile mehrfach liefern und die Keyset-Seiten verfälschen.
        bedingungen.push(format!(
            "EXISTS (SELECT 1 FROM rod_status rs WHERE rs.export_id = z.export_id AND rs.abschnitt = z.abschnitt AND rs.status = ?{})",
            args.len() + 1
        ));
        args.push(Box::new(filter.status.clone()));
    }
    sql.push_str(&format!(" WHERE {} ORDER BY z.id LIMIT {}", bedingungen.join(" AND "), grenze));
    let mut st = con.prepare(&sql)?;
    let params: Vec<&dyn rusqlite::ToSql> = args.iter().map(|b| b.as_ref()).collect();
    let zeilen = st
        .query_map(params.as_slice(), |r| {
            Ok(KatalogZeile {
                id: r.get(0)?,
                export_id: r.get(1)?,
                abschnitt: r.get(2)?,
                nummer: r.get(3)?,
                kennung: r.get(4)?,
                rohtext: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(zeilen)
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

    /// Fixture mit Testzeilen `(export_id, abschnitt, nummer, kennung, rohtext)`.
    /// Die FTS5-Tabelle `suche` hat in `fixture()` keine Trigger, daher wird
    /// jede Zeile hier zusätzlich manuell in `suche` eingetragen.
    fn fixture_mit_zeilen(dir: &Path, zeilen: &[(i64, &str, &str, &str, &str)]) -> PathBuf {
        let pfad = fixture(dir);
        let con = rusqlite::Connection::open(&pfad).unwrap();
        for (export_id, abschnitt, nummer, kennung, rohtext) in zeilen {
            con.execute(
                "INSERT INTO zeile (export_id, abschnitt, nummer, kennung, rohtext, felder) VALUES (?1, ?2, ?3, ?4, ?5, '[]')",
                rusqlite::params![export_id, abschnitt, nummer, kennung, rohtext],
            ).unwrap();
            con.execute(
                "INSERT INTO suche (rowid, rohtext) VALUES (last_insert_rowid(), ?1)",
                [rohtext],
            ).unwrap();
        }
        pfad
    }

    #[test]
    fn suche_paginiert_per_keyset_ohne_offset() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_zeilen(&dir, &[
            (1, "FFMUX", "1", "020969", "erste"),
            (1, "FFMUX", "2", "019512", "zweite"),
            (1, "FFMUX", "3", "018288", "dritte"),
        ]);
        let filter = KatalogFilter::default();
        let seite1 = suche(&pfad, &filter, 0, 2).unwrap();
        assert_eq!(seite1.iter().map(|z| &z.kennung).collect::<Vec<_>>(), vec!["020969", "019512"]);
        let seite2 = suche(&pfad, &filter, seite1.last().unwrap().id, 2).unwrap();
        assert_eq!(seite2.iter().map(|z| &z.kennung).collect::<Vec<_>>(), vec!["018288"]);
    }

    /// Kennungen der Treffer einer Suche, in Reihenfolge.
    fn kennungen(zeilen: &[KatalogZeile]) -> Vec<&str> {
        zeilen.iter().map(|z| z.kennung.as_str()).collect()
    }

    #[test]
    fn filter_datei_schraenkt_auf_export_ein() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_zeilen(&dir, &[
            (1, "FFMUX", "1", "K1", "gleich"),
            (2, "FFMUX", "1", "K2", "gleich"),
        ]);
        rusqlite::Connection::open(&pfad).unwrap().execute_batch(
            "INSERT INTO export (id, datei) VALUES (1, 'a.ppa'), (2, 'b.ppa');",
        ).unwrap();
        let filter = KatalogFilter { datei: "b.ppa".into(), ..Default::default() };
        assert_eq!(kennungen(&suche(&pfad, &filter, 0, 10).unwrap()), vec!["K2"]);
    }

    #[test]
    fn filter_kennung_schraenkt_auf_kennung_ein() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_zeilen(&dir, &[
            (1, "FFMUX", "1", "020969", "gleich"),
            (1, "FFMUX", "2", "019512", "gleich"),
        ]);
        let filter = KatalogFilter { kennung: "019512".into(), ..Default::default() };
        assert_eq!(kennungen(&suche(&pfad, &filter, 0, 10).unwrap()), vec!["019512"]);
    }

    #[test]
    fn filter_abschnitt_schraenkt_auf_abschnitt_ein() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_zeilen(&dir, &[
            (1, "FFMUX", "1", "K1", "gleich"),
            (1, "GWSPEICH", "1", "K2", "gleich"),
        ]);
        let filter = KatalogFilter { abschnitt: "GWSPEICH".into(), ..Default::default() };
        assert_eq!(kennungen(&suche(&pfad, &filter, 0, 10).unwrap()), vec!["K2"]);
    }

    #[test]
    fn filter_status_schraenkt_auf_status_ein_ohne_doppelte_treffer() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_zeilen(&dir, &[
            (1, "FFMUX", "1", "K1", "gleich"),
            (1, "GWSPEICH", "1", "K2", "gleich"),
        ]);
        rusqlite::Connection::open(&pfad).unwrap().execute_batch(
            "INSERT INTO rod_status (export_id, abschnitt, status) VALUES
                (1, 'FFMUX', 'fehlt'), (1, 'FFMUX', 'fehlt'), (1, 'GWSPEICH', 'ok');",
        ).unwrap();
        let filter = KatalogFilter { status: "fehlt".into(), ..Default::default() };
        assert_eq!(kennungen(&suche(&pfad, &filter, 0, 10).unwrap()), vec!["K1"]);
    }

    #[test]
    fn filter_freitext_findet_nur_passende_zeilen_per_fts5() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_zeilen(&dir, &[
            (1, "FFMUX", "1", "K1", "Kupplung prüfen"),
            (1, "FFMUX", "2", "K2", "Bremse prüfen"),
        ]);
        let filter = KatalogFilter { freitext: "Kupplung".into(), ..Default::default() };
        assert_eq!(kennungen(&suche(&pfad, &filter, 0, 10).unwrap()), vec!["K1"]);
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
