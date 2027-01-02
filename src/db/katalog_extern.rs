//! Externen Diagnosekatalog registrieren — nie kopieren.
//!
//! Ein solcher Katalog (z. B. eine mehrere Gigabyte große SQLite-Datei) bleibt
//! an seinem Ort liegen und wird nur schreibgeschützt angehängt/gelesen; in
//! der eigenen Datenbank landet ausschließlich ein schlanker Quellen-Eintrag
//! (Pfad, Name) als Zeiger darauf. `local_only` wird dabei immer erzwungen —
//! ein solcher Katalog wird nie weitergegeben.

use super::asam_katalog::AsamKandidat;
use super::{Db, Importart, QuellArt};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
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

/// Details zu genau einer ROD-Fassung (einem `export`-Datensatz): ihre
/// Zeilen, ihr Status je Abschnitt (`rod_status`) und die Dateiname-Aliase,
/// die auf sie verweisen (`rod_alias`). Keine Paginierung nötig — ein
/// einzelner Export hat laut Recherche nie mehr als ein paar hundert
/// `zeile`-Einträge, nicht Millionen (das betrifft nur die globale
/// Katalogsuche, `suche()` oben).
#[derive(Debug, Clone)]
pub struct KatalogExportDetails {
    /// (id, datei, bereich, name, format, datensatz_id)
    pub export: (i64, String, String, String, String, String),
    pub zeilen: Vec<KatalogZeile>,
    /// (abschnitt, status)
    pub status: Vec<(String, String)>,
    /// `rod_alias.alias`-Werte, die auf diesen Export zeigen.
    pub aliase: Vec<String>,
}

/// Details einer geöffneten ROD-Fassung für die Katalog-Ansicht in der GUI:
/// drei einfache `SELECT`s nach `export_id`, keine Paginierung (siehe oben).
pub fn export_details(pfad: &Path, export_id: i64) -> Result<KatalogExportDetails> {
    let con = Connection::open_with_flags(pfad, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| crate::tr!("{a} öffnen", a = pfad.display()))?;
    let export = con.query_row("SELECT id, datei, bereich, name, format, datensatz_id FROM export WHERE id = ?1", params![export_id], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
    })?;
    let mut st = con.prepare("SELECT id, export_id, abschnitt, nummer, kennung, rohtext FROM zeile WHERE export_id = ?1 ORDER BY id")?;
    let zeilen = st
        .query_map(params![export_id], |r| {
            Ok(KatalogZeile { id: r.get(0)?, export_id: r.get(1)?, abschnitt: r.get(2)?, nummer: r.get(3)?, kennung: r.get(4)?, rohtext: r.get(5)? })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut st = con.prepare("SELECT abschnitt, status FROM rod_status WHERE export_id = ?1 ORDER BY abschnitt")?;
    let status = st.query_map(params![export_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut st = con.prepare("SELECT alias FROM rod_alias WHERE ziel_export_id = ?1 ORDER BY alias")?;
    let aliase = st.query_map(params![export_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(KatalogExportDetails { export, zeilen, status, aliase })
}

/// Ein über `katalogregel` aufgelöster Feldbezug: Feldnummer, aufgelöster
/// Klartext bzw. Einheit, und die Trefferquote dieser Regel (wie oft sie in
/// der Vergangenheit stimmte). **Nur ein Hinweis, nie ein sicherer Wert** —
/// so auch in der GUI darzustellen (siehe `ui_db_katalog_extern` unten).
#[derive(Debug, Clone, PartialEq)]
pub struct KatalogBezugTreffer {
    pub feld: i64,
    pub klartext: String,
    /// (treffer, werte) — als Text „{treffer} von {werte}"
    pub trefferquote: (i64, i64),
}

/// Löst die Felder einer Zeile (`export_id`/`abschnitt`/`nummer`) über
/// `katalogregel` auf: jede Regel für diesen Export+Abschnitt nennt ein
/// Feld, einen Ziel-Export und eine Trefferquote; der Feldwert aus
/// `zeile.felder` wird numerisch (führende Nullen egal) als `kennung` im
/// Ziel-Export gesucht, ihr `rohtext` ist der aufgelöste Klartext.
///
/// Eigene, vereinfachte Abfrage statt der im echten Katalog schon
/// vorhandenen `katalogbezug`-View — die setzt eine
/// `kopfzeile`/`rohspalte`-JSON-Struktur in `export` voraus, die hier nicht
/// nachgebildet ist (in Task 9 gegen die echte Datei zu prüfen, ob die View
/// direkt wiederverwendet werden kann). `zeile.felder` wird hier als
/// vereinfachtes, eigenes Schema gelesen: ein JSON-Objekt Feldnummer (als
/// Text) → Feldwert (als Text oder Zahl); ist `felder` kein Objekt (z. B.
/// das bisher übliche leere `[]`), gibt es nichts aufzulösen.
pub fn katalogbezug(pfad: &Path, export_id: i64, abschnitt: &str, nummer: &str) -> Result<Vec<KatalogBezugTreffer>> {
    let con = Connection::open_with_flags(pfad, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| crate::tr!("{a} öffnen", a = pfad.display()))?;
    let felder_json: String = con.query_row(
        "SELECT felder FROM zeile WHERE export_id = ?1 AND abschnitt = ?2 AND nummer = ?3",
        params![export_id, abschnitt, nummer],
        |r| r.get(0),
    )?;
    let felder_wert: serde_json::Value = serde_json::from_str(&felder_json).with_context(|| crate::tr!("Feldwerte ungültig: {a}", a = felder_json))?;
    let Some(felder) = felder_wert.as_object() else { return Ok(Vec::new()) };
    let mut st = con.prepare("SELECT feld, ziel_export_id, treffer, werte FROM katalogregel WHERE export_id = ?1 AND abschnitt = ?2")?;
    let regeln: Vec<(i64, i64, i64, i64)> =
        st.query_map(params![export_id, abschnitt], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut ergebnis = Vec::new();
    for (feld, ziel_export_id, treffer, werte) in regeln {
        let Some(wert) = felder.get(&feld.to_string()).and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string()))) else {
            continue;
        };
        let klartext: Option<String> = con
            .query_row("SELECT rohtext FROM zeile WHERE export_id = ?1 AND CAST(kennung AS INTEGER) = CAST(?2 AS INTEGER)", params![ziel_export_id, wert], |r| r.get(0))
            .optional()?;
        if let Some(klartext) = klartext {
            ergebnis.push(KatalogBezugTreffer { feld, klartext, trefferquote: (treffer, werte) });
        }
    }
    Ok(ergebnis)
}

/// ASAM-Kandidaten aus dem externen Katalog für einen `basisname` (`.rod`-
/// Dateiname), zur direkten Ergänzung der lokalen Textkatalog-Kandidaten in
/// [`super::asam_katalog::Db::asam_katalog_kandidaten`] — liefert den
/// bestehenden `AsamKandidat`-Typ, damit beide Quellen denselben Filter-/
/// Mehrdeutigkeits-Durchlauf durchlaufen (kein eigener Resolver).
///
/// Namensauflösung: erst `rod_alias.alias = basisname` → `ziel_export_id`;
/// kein Treffer → `export.name` gegen `basisname` ohne `.rod`-Endung (derselbe
/// Ersatzbeleg-Gedanke wie im lokalen Resolver, siehe
/// `asam_katalog::Db::asam_katalog_kandidaten`).
///
/// `asam_kennung` kommt NICHT aus `export.name` (nur der Dateiname), sondern
/// aus dem JSON-Feld `"ASAM-Kennung"` in `rod_status.belege`; fehlt es (keine
/// `rod_status`-Zeile oder JSON ohne dieses Feld), bleibt die Kennung leer —
/// wie beim lokalen Resolver zählt eine leere Kennung nie als Treffer.
///
/// `sammlung` und `datensatz_id` bekommen beide `export.datensatz_id` —
/// bewusst kein Äquivalent zur lokalen „Sammlung" (einer ASAM-
/// Versionszeichenkette): der externe Katalog hat keine zweite, unabhängige
/// Kennzahl dafür. Der bestehende Versions-Tie-Breaker (`k.sammlung ==
/// z.version`) greift dadurch bei externen Kandidaten so gut wie nie — das
/// ist beabsichtigt: zwei externe Kandidaten mit derselben `asam_kennung`
/// (wie TTText-DRV/TTText2-DRV) bleiben dann `Mehrdeutig` und laufen über die
/// bestehende manuelle Bestätigung, statt stillschweigend angenommen zu werden.
///
/// `vorhanden`/`offen` kommen aus allen `rod_status`-Zeilen desselben
/// `export_id`: Status `Klartext vorhanden`/`Klartext im Export vorhanden` →
/// `vorhanden`, Status `Inhalt offen` → `offen` (jeweils der Abschnittsname).
///
/// Eine fehlende/nicht erreichbare Katalogdatei (verschoben, gelöscht) darf
/// den ASAM-Resolver nicht scheitern lassen — dann trägt nur der externe
/// Katalog nichts bei, die lokale Auflösung funktioniert unabhängig weiter.
/// Deshalb `Ok(vec![])` statt `Err` bei einem Verbindungsfehler.
pub fn externe_asam_kandidaten(pfad: &Path, quelle_id: i64, quelle: &str, quelle_version: &str, basisname: &str) -> Result<Vec<AsamKandidat>> {
    let con = match Connection::open_with_flags(pfad, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX) {
        Ok(con) => con,
        Err(_) => return Ok(Vec::new()),
    };

    let mut st = con.prepare("SELECT ziel_export_id FROM rod_alias WHERE alias = ?1")?;
    let gefunden: rusqlite::Result<Vec<i64>> = st.query_map(params![basisname], |r| r.get(0))?.collect();
    let mut export_ids = gefunden?;
    drop(st);
    if export_ids.is_empty() {
        // Ersatzbeleg ohne .rod-Endung (derselbe Gedanke wie im lokalen
        // Resolver, siehe `asam_katalog::Db::asam_katalog_kandidaten`).
        let name_ohne_suffix = basisname.strip_suffix(".rod").unwrap_or(basisname);
        let mut st = con.prepare("SELECT id FROM export WHERE name = ?1")?;
        let gefunden: rusqlite::Result<Vec<i64>> = st.query_map(params![name_ohne_suffix], |r| r.get(0))?.collect();
        export_ids = gefunden?;
    }

    let mut kandidaten = Vec::new();
    for export_id in export_ids {
        let datensatz_id: String = con.query_row("SELECT datensatz_id FROM export WHERE id = ?1", params![export_id], |r| r.get(0))?;

        let mut st = con.prepare("SELECT abschnitt, status, belege FROM rod_status WHERE export_id = ?1")?;
        let status_zeilen: Vec<(String, String, Option<String>)> =
            st.query_map(params![export_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;

        let mut asam_kennung = String::new();
        let mut vorhanden = Vec::new();
        let mut offen = Vec::new();
        for (abschnitt, status, belege) in &status_zeilen {
            match status.as_str() {
                "Klartext vorhanden" | "Klartext im Export vorhanden" => vorhanden.push(abschnitt.clone()),
                "Inhalt offen" => offen.push(abschnitt.clone()),
                _ => {}
            }
            // Erste gefundene Kennung über alle Abschnitte gewinnt; fehlt das
            // Feld überall (oder ist `belege` kein gültiges JSON), bleibt die
            // Kennung leer statt einen Absturz zu verursachen.
            if asam_kennung.is_empty() {
                if let Some(belege) = belege {
                    if let Ok(json) = serde_json::from_str::<serde_json::Value>(belege) {
                        if let Some(k) = json.get("ASAM-Kennung").and_then(|v| v.as_str()) {
                            asam_kennung = k.to_string();
                        }
                    }
                }
            }
        }

        kandidaten.push(AsamKandidat {
            quelle_id,
            quelle: quelle.to_string(),
            quelle_version: quelle_version.to_string(),
            sammlung: datensatz_id.clone(),
            asam_kennung,
            datensatz_id,
            vorhanden,
            offen,
        });
    }

    Ok(kandidaten)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    /// (auch von anderen Modulen wie `asam_katalog::tests` verwendet, daher
    /// `pub(crate)`, statt dieselbe Einmalverzeichnis-Logik zu duplizieren)
    pub(crate) fn testverzeichnis(marke: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static ZAEHLER: AtomicU32 = AtomicU32::new(0);
        let n = ZAEHLER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("vag-{marke}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub(crate) fn fixture(dir: &Path) -> PathBuf {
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

    #[test]
    fn export_details_liefert_zeilen_status_und_aliase() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture(&dir);
        let con = rusqlite::Connection::open(&pfad).unwrap();
        con.execute_batch(
            "CREATE TABLE rod_alias (alias TEXT, ziel_export_id INTEGER);
             INSERT INTO export (id, datei, bereich, name, format, datensatz_id) VALUES (1, 'FFMUX.csv', '.', 'FFMUX', 'ROD-Stapelexport', '5');
             INSERT INTO zeile (export_id, abschnitt, nummer, kennung, rohtext, felder) VALUES (1,'FFMUX','5','98291','Text','[]');
             INSERT INTO rod_status (export_id, abschnitt, status, belege) VALUES (1,'FFMUX','Klartext vorhanden','{}');
             INSERT INTO rod_alias (alias, ziel_export_id) VALUES ('FFMUX.rod', 1);"
        ).unwrap();
        let d = export_details(&pfad, 1).unwrap();
        assert_eq!(d.zeilen.len(), 1);
        assert_eq!(d.status, vec![("FFMUX".to_string(), "Klartext vorhanden".to_string())]);
        assert_eq!(d.aliase, vec!["FFMUX.rod".to_string()]);
    }

    /// Fixture für das „RF / FFMUX / 5"-Beispiel aus den Abnahmekriterien:
    /// Export „RF" mit einer Zeile, deren `felder`-JSON (vereinfachtes, eigenes
    /// Schema: Objekt Feldnummer→Feldwert als Text) Feld 12 auf Kennung 98291
    /// und Feld 8 auf Kennung 9 setzt; zwei Zielexporte mit den aufzulösenden
    /// Klartexten/Einheiten; zwei `katalogregel`-Einträge, die die Felder
    /// darauf verweisen.
    fn fixture_mit_katalogbezug(dir: &Path) -> PathBuf {
        let pfad = fixture(dir);
        let con = rusqlite::Connection::open(&pfad).unwrap();
        con.execute_batch(
            r#"CREATE TABLE katalogregel (export_id INTEGER, abschnitt TEXT, feld INTEGER, ziel_export_id INTEGER, werte INTEGER, treffer INTEGER);
               INSERT INTO export (id, datei, bereich, name, format, datensatz_id) VALUES
                  (1, 'RF.csv', '.', 'RF', 'ROD-Stapelexport', '1'),
                  (2, 'TTText-DRV.csv', '.', 'TTText-DRV', 'ROD-Stapelexport', '2'),
                  (3, 'Unit-DRV.csv', '.', 'Unit-DRV', 'ROD-Stapelexport', '3');
               INSERT INTO zeile (export_id, abschnitt, nummer, kennung, rohtext, felder) VALUES
                  (1, 'FFMUX', '5', '', '', '{"12":"98291","8":"9"}'),
                  (2, 'TTText', '1', '098291', 'Spannung Klemme 30', '[]'),
                  (3, 'Unit', '1', '9', 'V', '[]');
               INSERT INTO katalogregel (export_id, abschnitt, feld, ziel_export_id, werte, treffer) VALUES
                  (1, 'FFMUX', 12, 2, 20813, 20813),
                  (1, 'FFMUX', 8, 3, 1, 1);"#,
        ).unwrap();
        pfad
    }

    #[test]
    fn katalogbezug_liefert_klartext_und_einheit_mit_trefferquote() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_katalogbezug(&dir);
        let treffer = katalogbezug(&pfad, 1, "FFMUX", "5").unwrap();
        let feld12 = treffer.iter().find(|t| t.feld == 12).unwrap();
        assert_eq!(feld12.klartext, "Spannung Klemme 30");
        assert_eq!(feld12.trefferquote, (20813, 20813));
        let feld8 = treffer.iter().find(|t| t.feld == 8).unwrap();
        assert_eq!(feld8.klartext, "V");
    }

    // --------------------------------------------------- ASAM-Resolver (Task 8)

    /// Fixture für das „TTText-DRV/TTText2-DRV"-Beispiel aus der echten
    /// Katalogdatei (per Python/sqlite3 geprüft, siehe Task-8-Brief): zwei
    /// `export`-Zeilen mit unterschiedlicher `datensatz_id`, aber gleicher
    /// `"ASAM-Kennung":"TTText"` im jeweiligen `rod_status.belege`-JSON; nur
    /// die erste hat einen `rod_alias`-Eintrag, die zweite muss über den
    /// Ersatzbeleg `export.name` (ohne `.rod`-Endung) gefunden werden.
    ///
    /// `pub(crate)`, damit `asam_katalog::tests` (Task 8, Regressionstest über
    /// lokale UND externe Kandidaten) dieselbe Fixture verwenden kann, statt
    /// sie zu duplizieren.
    pub(crate) fn fixture_katalogkandidaten(dir: &Path) -> PathBuf {
        let pfad = fixture(dir);
        let con = rusqlite::Connection::open(&pfad).unwrap();
        con.execute_batch(
            r#"CREATE TABLE rod_alias (alias TEXT, ziel_export_id INTEGER);
               INSERT INTO export (id, datei, bereich, name, format, datensatz_id) VALUES
                  (1, 'TTText-DRV.csv', '.', 'TTText-DRV', 'ROD-Stapelexport', '361645'),
                  (2, 'TTText2-DRV.csv', '.', 'TTText2-DRV', 'ROD-Stapelexport', '53922933');
               INSERT INTO rod_status (export_id, abschnitt, status, belege) VALUES
                  (1, 'TXT', 'Klartext vorhanden', '{"ASAM-Kennung":"TTText"}'),
                  (2, 'TXT', 'Inhalt offen', '{"ASAM-Kennung":"TTText"}');
               INSERT INTO rod_alias (alias, ziel_export_id) VALUES ('TTText-DRV.rod', 1);"#,
        )
        .unwrap();
        pfad
    }

    #[test]
    fn liefert_kandidat_mit_asam_kennung_aus_rod_status_und_offenem_abschnitt() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_katalogkandidaten(&dir);
        let k1 = externe_asam_kandidaten(&pfad, 99, "Mein Katalog", "", "TTText-DRV.rod").unwrap();
        assert_eq!(k1.len(), 1);
        assert_eq!(k1[0].asam_kennung, "TTText");
        assert_eq!(k1[0].sammlung, "361645");
        assert_eq!(k1[0].datensatz_id, "361645");
        assert_eq!(k1[0].vorhanden, vec!["TXT".to_string()]);

        // kein rod_alias für "TTText2-DRV.rod" — Fallback über den Dateinamen ohne .rod-Endung == export.name
        let k2 = externe_asam_kandidaten(&pfad, 99, "Mein Katalog", "", "TTText2-DRV.rod").unwrap();
        assert_eq!(k2.len(), 1);
        assert_eq!(k2[0].offen, vec!["TXT".to_string()]);
    }

    #[test]
    fn liefert_leere_liste_statt_fehler_bei_nicht_erreichbarer_katalogdatei() {
        let dir = testverzeichnis("katalog");
        let pfad = dir.join("existiert-nicht.sqlite3");
        assert_eq!(externe_asam_kandidaten(&pfad, 99, "Mein Katalog", "", "TTText-DRV.rod").unwrap(), Vec::new());
    }
}
