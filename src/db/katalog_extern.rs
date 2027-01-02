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

/// Tabellen, die jeder Katalog haben muss. Die Klartext-Hinweise
/// (`katalogregel`/`katalogtreffer`) sind dagegen freiwillig, siehe [`export_seite`].
const TABELLEN: &[&str] = &["zeile", "export", "rod_status", "rod_alias", "suche"];

/// Eigene, schreibgeschützte Verbindung zur Katalogdatei.
fn oeffnen(pfad: &Path) -> Result<Connection> {
    Connection::open_with_flags(pfad, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| crate::tr!("{a} öffnen", a = pfad.display()))
}

fn tabelle_vorhanden(con: &Connection, tabelle: &str) -> Result<bool> {
    Ok(con.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = ?1", [tabelle], |r| r.get::<_, i64>(0))? > 0)
}

fn tabellen_pruefen(con: &Connection, pfad: &Path) -> Result<()> {
    for tabelle in TABELLEN {
        if !tabelle_vorhanden(con, tabelle)? {
            bail!(crate::tr!("{a} ist kein ECUWerkbank-Diagnosekatalog (Tabelle „{b}“ fehlt).", a = pfad.display(), b = tabelle));
        }
    }
    Ok(())
}

impl Db {
    /// Externen Diagnosekatalog (eigene SQLite-Datei) als Quelle registrieren,
    /// ohne seine Zeilen zu kopieren. Prüft nur, ob die Datei eine gültige
    /// SQLite-Datei mit den erwarteten Tabellen ist ([`TABELLEN`]). Eine erneute
    /// Registrierung unter gleichem Namen ersetzt den vorhandenen Eintrag
    /// (z. B. nach Umbenennen/Verschieben der Datei), statt ihn zu verdoppeln.
    pub fn katalog_registrieren(&self, pfad: &Path, name: &str) -> Result<i64> {
        let con = oeffnen(pfad)?;
        tabellen_pruefen(&con, pfad)?;
        let id = self.quelle_fuer_import(QuellArt::Manual, Importart::Katalog, name, "", &crate::tr!("nur lokal, nicht weitergeben"), &pfad.display().to_string())?;
        self.con.execute("UPDATE data_source SET local_only = 1 WHERE id = ?1", params![id])?;
        Ok(id)
    }
}

/// Live-Zeilenzahl eines externen Katalogs (keine gespeicherte Zahl — die
/// Datei bleibt die einzige Wahrheit). Für die Anzeige in der Quellen-Liste
/// und für die Suche (Task 4/5). Prüft dabei auch die Tabellen: eine nach dem
/// Registrieren beschädigte Datei trägt zur ASAM-Auflösung still nichts mehr
/// bei — der Grund soll wenigstens in der Quellen-Liste stehen.
pub fn zeilenzahl(pfad: &Path) -> Result<u64> {
    let con = oeffnen(pfad)?;
    tabellen_pruefen(&con, pfad)?;
    Ok(con.query_row("SELECT COUNT(*) FROM zeile", [], |r| r.get::<_, i64>(0))? as u64)
}

/// Suchfilter für den externen Katalog. Leere Felder schränken nichts ein;
/// alle gesetzten Felder werden UND-verknüpft.
#[derive(Debug, Clone, Default)]
pub struct KatalogFilter {
    /// Volltextsuche über den Rohtext: alle Wörter müssen vorkommen. Eingaben
    /// sind immer Text, nie FTS5-Abfragesprache (siehe [`fts_woertlich`]).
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

/// Freitext als FTS5-Abfrage, die jedes Wort wörtlich nimmt: in
/// Anführungszeichen, enthaltene verdoppelt. Sonst wären `-`, `:`, `*` oder `(`
/// Abfragesprache und „04E-906“ ein SQL-Fehler.
fn fts_woertlich(freitext: &str) -> String {
    freitext.split_whitespace().map(|w| format!("\"{}\"", w.replace('"', "\"\""))).collect::<Vec<_>>().join(" ")
}

/// Durchsucht den externen Katalog seitenweise per Keyset-Paginierung: es
/// werden nur Zeilen mit `id > nach_id` geliefert, aufsteigend sortiert, bis
/// zu `grenze` Stück. Die letzte `id` einer Seite ist der Startpunkt der
/// nächsten. Kein `OFFSET`, damit auch große Kataloge konstant schnell bleiben.
/// Alle Filterwerte werden als Parameter gebunden, nie in den SQL-Text kopiert.
pub fn suche(pfad: &Path, filter: &KatalogFilter, nach_id: i64, grenze: u32) -> Result<Vec<KatalogZeile>> {
    let con = oeffnen(pfad)?;
    let mut sql = String::from("SELECT z.id, z.export_id, z.abschnitt, z.nummer, z.kennung, z.rohtext FROM zeile z");
    let mut bedingungen = vec!["z.id > ?1".to_string()];
    let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(nach_id)];
    if !filter.freitext.trim().is_empty() {
        sql.push_str(" JOIN suche s ON s.rowid = z.id");
        bedingungen.push(format!("s.rohtext MATCH ?{}", args.len() + 1));
        args.push(Box::new(fts_woertlich(&filter.freitext)));
    }
    if !filter.datei.is_empty() {
        sql.push_str(" JOIN export e ON e.id = z.export_id");
        bedingungen.push(format!("e.datei = ?{}", args.len() + 1));
        args.push(Box::new(filter.datei.clone()));
    }
    if !filter.kennung.is_empty() {
        // Numerisch vergleichen (führende Nullen egal), wenn die Eingabe rein
        // numerisch ist — "98291" muss auch eine als "098291" gespeicherte
        // Kennung finden, und umgekehrt (siehe Design-Beispiel „RF/FFMUX/5").
        // Ist die Eingabe nicht rein numerisch (z. B. eine alphanumerische
        // Kennung), bleibt es beim exakten Textvergleich — ein numerischer
        // Vergleich würde dafür über `CAST(... AS INTEGER)` ohnehin nur 0
        // liefern und falsch matchen.
        if filter.kennung.chars().all(|c| c.is_ascii_digit()) {
            bedingungen.push(format!(
                "(z.kennung = ?{a} OR (z.kennung != '' AND z.kennung NOT GLOB '*[^0-9]*' AND CAST(z.kennung AS INTEGER) = CAST(?{a} AS INTEGER)))",
                a = args.len() + 1
            ));
        } else {
            bedingungen.push(format!("z.kennung = ?{}", args.len() + 1));
        }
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

/// Status eines Abschnitts, dessen Inhalt (noch) nicht im Klartext vorliegt.
pub const STATUS_OFFEN: &str = "Inhalt offen";

/// Ein Abschnitt mit Status [`STATUS_OFFEN`]. Er hat keine Zeilen in `zeile`,
/// [`suche`] kann ihn deshalb nie finden — siehe [`offene_abschnitte`].
#[derive(Debug, Clone, PartialEq)]
pub struct OffenerAbschnitt {
    /// Startpunkt der nächsten Seite (Keyset)
    pub id: i64,
    pub export_id: i64,
    pub datei: String,
    pub name: String,
    pub abschnitt: String,
}

/// Exporte und Abschnitte mit offenem Inhalt, seitenweise wie [`suche`]. Es
/// gelten nur die Filter `datei` und `abschnitt`: Freitext und Kennung
/// beziehen sich auf Zeilen, die es hier nicht gibt.
pub fn offene_abschnitte(pfad: &Path, filter: &KatalogFilter, nach_id: i64, grenze: u32) -> Result<Vec<OffenerAbschnitt>> {
    let con = oeffnen(pfad)?;
    let mut st = con.prepare(
        "SELECT r.rowid, r.export_id, e.datei, e.name, r.abschnitt FROM rod_status r JOIN export e ON e.id = r.export_id
         WHERE r.rowid > ?1 AND r.status = ?2 AND (?3 = '' OR e.datei = ?3) AND (?4 = '' OR r.abschnitt = ?4)
         ORDER BY r.rowid LIMIT ?5",
    )?;
    let v = st
        .query_map(params![nach_id, STATUS_OFFEN, filter.datei, filter.abschnitt, grenze], |r| {
            Ok(OffenerAbschnitt { id: r.get(0)?, export_id: r.get(1)?, datei: r.get(2)?, name: r.get(3)?, abschnitt: r.get(4)? })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(v)
}

/// Kopfdaten zu genau einer ROD-Fassung (einem `export`-Datensatz): ihr Umfang,
/// ihr Status je Abschnitt (`rod_status`) und die Dateiname-Aliase, die auf sie
/// verweisen (`rod_alias`). Die Zeilen selbst kommen seitenweise über
/// [`export_seite`] — einzelne Exporte haben über 200 000 davon.
#[derive(Debug, Clone)]
pub struct KatalogExportDetails {
    /// (id, datei, bereich, name, format, datensatz_id)
    pub export: (i64, String, String, String, String, String),
    /// Anzahl der Zeilen des Exports
    pub zeilen: u64,
    /// (abschnitt, status)
    pub status: Vec<(String, String)>,
    /// `rod_alias.alias`-Werte, die auf diesen Export zeigen.
    pub aliase: Vec<String>,
    /// `original_txt.datei`, wenn für diesen Export ein Original-Rohtext
    /// vorliegt — Schlüssel für [`original_txt_lesen`]. `original_txt` ist
    /// keine Pflichttabelle (siehe [`TABELLEN`]), daher `None`, wenn sie fehlt
    /// oder keine passende Zeile hat.
    pub original_txt_datei: Option<String>,
}

/// Kopfdaten einer geöffneten ROD-Fassung für die Katalog-Ansicht in der GUI.
pub fn export_details(pfad: &Path, export_id: i64) -> Result<KatalogExportDetails> {
    let con = oeffnen(pfad)?;
    let export = con.query_row("SELECT id, datei, bereich, name, format, datensatz_id FROM export WHERE id = ?1", params![export_id], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
    })?;
    let zeilen = con.query_row("SELECT COUNT(*) FROM zeile WHERE export_id = ?1", params![export_id], |r| r.get::<_, i64>(0))? as u64;
    let mut st = con.prepare("SELECT abschnitt, status FROM rod_status WHERE export_id = ?1 ORDER BY abschnitt")?;
    let status = st.query_map(params![export_id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut st = con.prepare("SELECT alias FROM rod_alias WHERE ziel_export_id = ?1 ORDER BY alias")?;
    let aliase = st.query_map(params![export_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let original_txt_datei = if tabelle_vorhanden(&con, "original_txt")? {
        con.query_row("SELECT datei FROM original_txt WHERE export_id = ?1", params![export_id], |r| r.get(0)).optional()?
    } else {
        None
    };
    Ok(KatalogExportDetails { export, zeilen, status, aliase, original_txt_datei })
}

/// Eine Zeile der Detailansicht mit ihren aufgelösten Feldbezügen.
#[derive(Debug, Clone)]
pub struct KatalogSeitenzeile {
    pub zeile: KatalogZeile,
    pub bezuege: Vec<KatalogBezugTreffer>,
}

/// Seite `seite` (ab 0, je `groesse` Zeilen) eines Exports, Feldbezüge nur für
/// diese Zeilen aufgelöst, alles über eine Verbindung. Seitennummern statt
/// Keyset, damit die Ansicht vor- und zurückblättern und bei einer bestimmten
/// Zeile einsteigen kann ([`seite_der_zeile`]); sortiert werden dabei nur die
/// Nummern aus dem Index, das bleibt auch bei den größten Exporten schnell.
/// Ohne `katalogregel`/`katalogtreffer` im Katalog gibt es keine Bezüge.
pub fn export_seite(pfad: &Path, export_id: i64, seite: u64, groesse: u32) -> Result<Vec<KatalogSeitenzeile>> {
    let con = oeffnen(pfad)?;
    let mut st = con.prepare(
        "SELECT id, export_id, abschnitt, nummer, kennung, rohtext FROM zeile
         WHERE id IN (SELECT id FROM zeile WHERE export_id = ?1 ORDER BY id LIMIT ?2 OFFSET ?3) ORDER BY id",
    )?;
    let zeilen: Vec<KatalogZeile> = st
        .query_map(params![export_id, groesse, (seite * u64::from(groesse)) as i64], |r| {
            Ok(KatalogZeile { id: r.get(0)?, export_id: r.get(1)?, abschnitt: r.get(2)?, nummer: r.get(3)?, kennung: r.get(4)?, rohtext: r.get(5)? })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut bezug = if tabelle_vorhanden(&con, "katalogregel")? && tabelle_vorhanden(&con, "katalogtreffer")? { Some(con.prepare(BEZUG_SQL)?) } else { None };
    zeilen
        .into_iter()
        .map(|zeile| {
            let bezuege = match &mut bezug {
                Some(st) => bezuege_der_zeile(st, zeile.id)?,
                None => Vec::new(),
            };
            Ok(KatalogSeitenzeile { zeile, bezuege })
        })
        .collect()
}

/// Auf welcher Seite von [`export_seite`] die Zeile `zeile_id` steht.
pub fn seite_der_zeile(pfad: &Path, export_id: i64, zeile_id: i64, groesse: u32) -> Result<u64> {
    let davor: i64 = oeffnen(pfad)?.query_row("SELECT COUNT(*) FROM zeile WHERE export_id = ?1 AND id < ?2", params![export_id, zeile_id], |r| r.get(0))?;
    Ok(davor as u64 / u64::from(groesse))
}

/// Ein über `katalogregel` aufgelöster Feldbezug: Feldnummer, aufgelöster
/// Klartext bzw. Einheit, und die Trefferquote dieser Regel (wie oft sie in
/// der Vergangenheit stimmte). **Nur ein Hinweis, nie ein sicherer Wert** —
/// so auch in der GUI darzustellen (siehe `ui_db_katalog_extern`).
#[derive(Debug, Clone, PartialEq)]
pub struct KatalogBezugTreffer {
    pub feld: i64,
    /// Name des Ziel-Exports, aus dem der Klartext stammt (z. B. „TTText-DRV“)
    pub ziel: String,
    pub klartext: String,
    /// (treffer, werte) — als Text „{treffer} von {werte}"
    pub trefferquote: (i64, i64),
}

/// Feldbezüge einer Zeile (`?1` = `zeile.id`), Klartext wie in der View
/// `katalogbezug` des Katalogs: `zeile.felder` ist ein JSON-Array ohne die
/// Rohtext-Spalte, `export.kopfzeile` nennt alle Spalten — ab `rohspalte` ist
/// der Index deshalb um eins verschoben. Anders als die View sucht die Abfrage
/// über den Index von `katalogtreffer` statt über Namen.
const BEZUG_SQL: &str = "
    SELECT k.feld, x.name,
           (SELECT j.value FROM json_each(z.felder) j
            JOIN json_each(x.kopfzeile) h ON j.key = h.key - (h.key > x.rohspalte)
            WHERE h.value IN ('Feld 2', 'Beschreibung') ORDER BY h.value DESC LIMIT 1),
           k.treffer, k.werte
    FROM katalogtreffer t
    JOIN katalogregel k ON k.id = t.regel_id
    JOIN zeile z ON z.id = t.ziel_zeile_id
    JOIN export x ON x.id = k.ziel_export_id
    WHERE t.zeile_id = ?1 ORDER BY k.feld";

/// [`BEZUG_SQL`] für eine Zeile auswerten; Treffer ohne Klartext entfallen.
fn bezuege_der_zeile(st: &mut rusqlite::Statement, zeile_id: i64) -> Result<Vec<KatalogBezugTreffer>> {
    let alle: Vec<(i64, String, Option<String>, (i64, i64))> =
        st.query_map(params![zeile_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, (r.get(3)?, r.get(4)?))))?.collect::<rusqlite::Result<_>>()?;
    Ok(alle
        .into_iter()
        .filter_map(|(feld, ziel, klartext, trefferquote)| Some(KatalogBezugTreffer { feld, ziel, klartext: klartext.filter(|t| !t.is_empty())?, trefferquote }))
        .collect())
}

/// Feldbezüge der Zeile `export_id`/`abschnitt`/`nummer` — dieselbe Auflösung
/// wie in [`export_seite`], für eine einzelne Zeile.
pub fn katalogbezug(pfad: &Path, export_id: i64, abschnitt: &str, nummer: &str) -> Result<Vec<KatalogBezugTreffer>> {
    let con = oeffnen(pfad)?;
    let zeile_id: i64 =
        con.query_row("SELECT id FROM zeile WHERE export_id = ?1 AND abschnitt = ?2 AND nummer = ?3", params![export_id, abschnitt, nummer], |r| r.get(0))?;
    let mut st = con.prepare(BEZUG_SQL)?;
    bezuege_der_zeile(&mut st, zeile_id)
}

// --------------------------------------- Rohtext/Referenzdokumente (Addendum)

/// Entpackt einen gzip-komprimierten Blob, wie ihn `original_txt.gzip_bytes`
/// enthält (real gegen `testdaten-diagnosekatalog.sqlite3` geprüft: alle
/// 20.433 Zeilen beginnen mit der gzip-Magie `1f 8b` und einem minimalen
/// 10-Byte-Header ohne Zusatzfelder, `FLG = 0`). Die 10 Header-Bytes werden
/// übersprungen, der Rest ist ein roher DEFLATE-Strom — `miniz_oxide` (schon
/// Abhängigkeit für PNG/Firmenkopf-Daten, siehe `bild.rs`) entpackt den direkt,
/// ohne einen neuen Crate wie `flate2`. Der 8-Byte-Trailer (CRC32/Länge) wird
/// dabei ignoriert, `decompress_to_vec` endet am Ende des DEFLATE-Stroms.
///
/// Ein gzip mit Zusatzfeldern (FNAME/FEXTRA/FCOMMENT/FHCRC, `FLG != 0`) wäre
/// im echten Katalog nie vorgekommen — klar abgelehnt statt falsch entpackt.
fn gzip_entpacken(bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.len() < 10 || bytes[0] != 0x1f || bytes[1] != 0x8b {
        bail!(crate::tr!("kein gzip-Datenstrom (fehlende Kennung)"));
    }
    if bytes[3] != 0 {
        bail!(crate::tr!("gzip mit Zusatzfeldern (Name/Kommentar) wird nicht unterstützt"));
    }
    miniz_oxide::inflate::decompress_to_vec(&bytes[10..]).map_err(|e| anyhow::anyhow!(crate::tr!("gzip entpacken: {a:?}", a = e)))
}

/// Originaltext zu einem Export laden und entpacken (`original_txt.gzip_bytes`,
/// Schlüssel `datei`, siehe [`KatalogExportDetails::original_txt_datei`]). Kann
/// mehrere MB groß sein (größter real geprüfter Blob ~2,7 MB) — deshalb nie
/// automatisch aufgerufen, nur über einen eigenen „Quelltext anzeigen"-Knopf,
/// und in der GUI im Hintergrund (siehe `katalog_original_txt_anzeigen`).
pub fn original_txt_lesen(pfad: &Path, datei: &str) -> Result<String> {
    let con = oeffnen(pfad)?;
    let bytes: Vec<u8> = con.query_row("SELECT gzip_bytes FROM original_txt WHERE datei = ?1", params![datei], |r| r.get(0))?;
    let entpackt = gzip_entpacken(&bytes)?;
    Ok(String::from_utf8_lossy(&entpackt).into_owned())
}

/// Referenzdokumente des Katalogs (`quellendokument`, 30 Zeilen real geprüft):
/// Name und Format, ohne den — teils mehrere MB großen — Inhalt. `quellendokument`
/// ist keine Pflichttabelle; eine leere Liste bei fehlender Tabelle statt `Err`,
/// damit ein Katalog ohne Referenzdokumente die Ansicht nicht verhindert.
pub fn quellendokumente(pfad: &Path) -> Result<Vec<(String, String)>> {
    let con = oeffnen(pfad)?;
    if !tabelle_vorhanden(&con, "quellendokument")? {
        return Ok(Vec::new());
    }
    let mut st = con.prepare("SELECT name, format FROM quellendokument ORDER BY name")?;
    let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(v)
}

/// Inhalt eines Referenzdokuments (`quellendokument.inhalt`, Schlüssel `name`).
/// Real geprüft: anders als in der Design-Annahme ist `inhalt` **kein** gzip
/// (alle 30 Zeilen beginnen mit lesbarem Text/TSV, nicht mit der gzip-Magie
/// `1f 8b`) — hier wird deshalb nicht entpackt, nur als UTF-8 gelesen (verlustfrei
/// bei ungültigen Bytes, `from_utf8_lossy`, wie bei [`original_txt_lesen`]).
/// Nicht automatisch geladen (bis zu ~8,7 MB real geprüft), siehe [`quellendokumente`].
pub fn quellendokument_lesen(pfad: &Path, name: &str) -> Result<String> {
    let con = oeffnen(pfad)?;
    let inhalt: Vec<u8> = con.query_row("SELECT inhalt FROM quellendokument WHERE name = ?1", params![name], |r| r.get(0))?;
    Ok(String::from_utf8_lossy(&inhalt).into_owned())
}

// ------------------------------------------------- uds_beleg (Addendum)

/// Ein strukturierter Web-Diagnosenachweis aus `uds_beleg` (9 Zeilen real
/// geprüft) — die strukturierte Fassung derselben Belege, die unstrukturiert
/// auch in `web_beleg_eintrag` stehen (siehe `super::web_beleg`). Mehrere
/// Zeilen mit gleichem `did`/`signal`, aber unterschiedlichem `kontext`, sind
/// **unterschiedliche Belege** (Beispiel DID `0286`: „Lesebefehl für VW e-up,
/// Batteriemanagement 8C" vs. „ODIS-Fehlerumgebungsdaten, 1 Byte", mit
/// unterschiedlichem `faktor`) — nie zu einem Wert zusammenfassen, siehe
/// [`gruppiert_nach_kontext`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UdsBeleg {
    pub signal: String,
    pub vcds_kennung: String,
    pub did: String,
    pub kontext: String,
    pub nutzdaten: String,
    pub wert: String,
    pub einheit: String,
    pub faktor: String,
    pub quelle: String,
}

/// Alle `uds_beleg`-Zeilen zu einer DID — numerisch verglichen, führende
/// Nullen egal (`"0286"` findet auch eine gespeicherte `"286"` und umgekehrt),
/// dieselbe Technik wie bei der Kennung-Suche in [`suche`]. Ist `did` nicht
/// rein numerisch (z. B. ein künftiger Hex-Wert mit Buchstaben), wird exakt
/// verglichen statt numerisch. `uds_beleg` ist keine Pflichttabelle; eine
/// leere Liste bei fehlender Tabelle statt `Err`.
pub fn uds_belege_fuer_did(pfad: &Path, did: &str) -> Result<Vec<UdsBeleg>> {
    let con = oeffnen(pfad)?;
    if !tabelle_vorhanden(&con, "uds_beleg")? {
        return Ok(Vec::new());
    }
    let sql = if did.chars().all(|c| c.is_ascii_digit()) && !did.is_empty() {
        "SELECT signal, vcds_kennung, did, kontext, nutzdaten, wert, einheit, faktor, quelle FROM uds_beleg
         WHERE did = ?1 OR (did != '' AND did NOT GLOB '*[^0-9]*' AND CAST(did AS INTEGER) = CAST(?1 AS INTEGER))"
    } else {
        "SELECT signal, vcds_kennung, did, kontext, nutzdaten, wert, einheit, faktor, quelle FROM uds_beleg WHERE did = ?1"
    };
    let mut st = con.prepare(sql)?;
    let v = st
        .query_map(params![did], |r| {
            Ok(UdsBeleg {
                signal: r.get(0)?,
                vcds_kennung: r.get(1)?,
                did: r.get(2)?,
                kontext: r.get(3)?,
                nutzdaten: r.get(4)?,
                wert: r.get(5)?,
                einheit: r.get(6)?,
                faktor: r.get(7)?,
                quelle: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(v)
}

/// Gruppiert Belege nach `kontext`, in der Reihenfolge ihres ersten Auftretens.
/// Mehrere Belege mit **gleichem** `kontext` bleiben als eigene Einträge
/// innerhalb derselben Gruppe erhalten — diese Funktion fasst nie zwei Belege
/// zu einem zusammen, sie ordnet sie nur der richtigen Gruppe zu (dieselbe
/// Regel wie die bestehende `web_beleg_eintrag`-Anzeige: nie kollabieren).
pub fn gruppiert_nach_kontext(belege: Vec<UdsBeleg>) -> Vec<(String, Vec<UdsBeleg>)> {
    let mut gruppen: Vec<(String, Vec<UdsBeleg>)> = Vec::new();
    for b in belege {
        match gruppen.iter_mut().find(|(k, _)| *k == b.kontext) {
            Some((_, v)) => v.push(b),
            None => gruppen.push((b.kontext.clone(), vec![b])),
        }
    }
    gruppen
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
/// Deshalb `Ok(vec![])` statt `Err` bei einem Verbindungsfehler. Schäden, die
/// erst eine Abfrage zeigt (SQLite öffnet verzögert), kommen als `Err` zurück;
/// der Aufrufer fängt sie ab.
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
                STATUS_OFFEN => offen.push(abschnitt.clone()),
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
             CREATE TABLE export (id INTEGER PRIMARY KEY, datei TEXT, bereich TEXT, name TEXT, format TEXT, datensatz_id TEXT, kopfzeile TEXT, rohspalte INTEGER);
             CREATE TABLE rod_status (export_id INTEGER, abschnitt TEXT, status TEXT, belege TEXT);
             CREATE TABLE rod_alias (alias TEXT, ziel_export_id INTEGER);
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

    /// Führende Nullen egal — Design-Beispiel „RF/FFMUX/5": Suche nach
    /// `98291` muss die als `098291` gespeicherte Kennung finden (und
    /// umgekehrt), numerischer statt Text-Vergleich.
    #[test]
    fn filter_kennung_vergleicht_numerisch_fuehrende_nullen_egal() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_zeilen(&dir, &[
            (1, "TXT", "1", "098291", "Spannung Klemme 30"),
            (1, "TXT", "2", "000009", "andere Kennung"),
        ]);
        let filter = KatalogFilter { kennung: "98291".into(), ..Default::default() };
        assert_eq!(kennungen(&suche(&pfad, &filter, 0, 10).unwrap()), vec!["098291"]);
        // und umgekehrt: mit führenden Nullen gesucht, ohne gespeichert
        let dir2 = testverzeichnis("katalog");
        let pfad2 = fixture_mit_zeilen(&dir2, &[(1, "TXT", "1", "9", "ohne führende Null")]);
        let filter2 = KatalogFilter { kennung: "00009".into(), ..Default::default() };
        assert_eq!(kennungen(&suche(&pfad2, &filter2, 0, 10).unwrap()), vec!["9"]);
    }

    /// Eine nicht rein numerische Eingabe bleibt exakter Textvergleich — ein
    /// numerischer Vergleich würde `CAST('AB12' AS INTEGER)` zu `0` machen und
    /// jede andere nicht-numerische Kennung fälschlich treffen.
    #[test]
    fn filter_kennung_alphanumerisch_bleibt_exakter_textvergleich() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_zeilen(&dir, &[
            (1, "TXT", "1", "AB12", "eins"),
            (1, "TXT", "2", "XY99", "zwei — auch nicht numerisch, darf nicht mittreffen"),
        ]);
        let filter = KatalogFilter { kennung: "AB12".into(), ..Default::default() };
        assert_eq!(kennungen(&suche(&pfad, &filter, 0, 10).unwrap()), vec!["AB12"]);
    }

    /// N4 (Review): beweist den eigentlichen Zweck der `NOT GLOB
    /// '*[^0-9]*'`-Schutzklausel — ohne sie würde SQLite `CAST('AB12' AS
    /// INTEGER)` zu `0` und `CAST('12AB' AS INTEGER)` zu `12` auswerten
    /// (Abschneiden am ersten Nicht-Ziffern-Zeichen), wodurch eine rein
    /// numerische Eingabe versehentlich eine alphanumerische Kennung träfe.
    #[test]
    fn filter_kennung_numerisch_trifft_keine_alphanumerische_kennung_ueber_cast() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_zeilen(&dir, &[
            (1, "TXT", "1", "AB12", "alphanumerisch, CAST(...) ergäbe 0"),
            (1, "TXT", "2", "12AB", "alphanumerisch, CAST(...) ergäbe 12 (abgeschnitten)"),
        ]);
        // "0" darf "AB12" nicht treffen (CAST('AB12' AS INTEGER) == 0 == CAST('0' AS INTEGER))
        let filter = KatalogFilter { kennung: "0".into(), ..Default::default() };
        assert_eq!(kennungen(&suche(&pfad, &filter, 0, 10).unwrap()), Vec::<&str>::new());
        // "12" darf "12AB" nicht treffen (CAST('12AB' AS INTEGER) == 12 == CAST('12' AS INTEGER))
        let filter = KatalogFilter { kennung: "12".into(), ..Default::default() };
        assert_eq!(kennungen(&suche(&pfad, &filter, 0, 10).unwrap()), Vec::<&str>::new());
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
            "INSERT INTO export (id, datei, bereich, name, format, datensatz_id) VALUES (1, 'FFMUX.csv', '.', 'FFMUX', 'ROD-Stapelexport', '5');
             INSERT INTO zeile (export_id, abschnitt, nummer, kennung, rohtext, felder) VALUES (1,'FFMUX','5','98291','Text','[]');
             INSERT INTO rod_status (export_id, abschnitt, status, belege) VALUES (1,'FFMUX','Klartext vorhanden','{}');
             INSERT INTO rod_alias (alias, ziel_export_id) VALUES ('FFMUX.rod', 1);"
        ).unwrap();
        let d = export_details(&pfad, 1).unwrap();
        assert_eq!(d.zeilen, 1);
        assert_eq!(d.status, vec![("FFMUX".to_string(), "Klartext vorhanden".to_string())]);
        assert_eq!(d.aliase, vec!["FFMUX.rod".to_string()]);
        // kein original_txt in diesem Katalog: keine Tabelle, kein Absturz
        assert_eq!(d.original_txt_datei, None);
    }

    // ---------------------------------- Rohtext/Referenzdokumente (Addendum)

    /// `gzip.compress(b"Zeile 1\nZeile 2\n", mtime=0)` (Python) — derselbe
    /// minimale 10-Byte-Header ohne Zusatzfelder (`FLG = 0`), wie ihn alle
    /// 20.433 `original_txt`-Zeilen der echten Katalogdatei real tragen.
    const GZIP_BEISPIEL: &[u8] = &[31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 139, 74, 205, 204, 73, 85, 48, 228, 138, 2, 211, 70, 92, 0, 194, 146, 25, 100, 16, 0, 0, 0];

    #[test]
    fn gzip_entpacken_liest_minimalen_header_ohne_zusatzfelder() {
        assert_eq!(gzip_entpacken(GZIP_BEISPIEL).unwrap(), b"Zeile 1\nZeile 2\n");
    }

    #[test]
    fn gzip_entpacken_lehnt_keinen_gzip_strom_ab() {
        assert!(gzip_entpacken(b"kein gzip").is_err());
    }

    #[test]
    fn gzip_entpacken_lehnt_zusatzfelder_ab() {
        let mut mit_flag = GZIP_BEISPIEL.to_vec();
        mit_flag[3] = 0x08; // FNAME gesetzt — im echten Katalog nie der Fall
        assert!(gzip_entpacken(&mit_flag).is_err());
    }

    #[test]
    fn original_txt_lesen_entpackt_den_rohtext_einer_datei() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture(&dir);
        rusqlite::Connection::open(&pfad)
            .unwrap()
            .execute_batch("CREATE TABLE original_txt (datei TEXT PRIMARY KEY, export_id INTEGER, gzip_bytes BLOB NOT NULL);")
            .unwrap();
        rusqlite::Connection::open(&pfad).unwrap().execute("INSERT INTO original_txt (datei, export_id, gzip_bytes) VALUES ('a.txt', 1, ?1)", params![GZIP_BEISPIEL]).unwrap();
        assert_eq!(original_txt_lesen(&pfad, "a.txt").unwrap(), "Zeile 1\nZeile 2\n");
        assert!(original_txt_lesen(&pfad, "fehlt.txt").is_err());
    }

    /// `export_details` nennt die `original_txt.datei`, wenn für diesen
    /// Export ein Original-Rohtext vorliegt — Grundlage für den „Quelltext
    /// anzeigen"-Knopf in der GUI.
    #[test]
    fn export_details_nennt_original_txt_datei_wenn_vorhanden() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture(&dir);
        let con = rusqlite::Connection::open(&pfad).unwrap();
        con.execute_batch(
            "INSERT INTO export (id, datei, bereich, name, format, datensatz_id) VALUES (1, 'A.csv', '.', 'A', 'ROD-Stapelexport', '1');
             CREATE TABLE original_txt (datei TEXT PRIMARY KEY, export_id INTEGER, gzip_bytes BLOB NOT NULL);",
        )
        .unwrap();
        con.execute("INSERT INTO original_txt (datei, export_id, gzip_bytes) VALUES ('A.txt', 1, ?1)", params![GZIP_BEISPIEL]).unwrap();
        let d = export_details(&pfad, 1).unwrap();
        assert_eq!(d.original_txt_datei, Some("A.txt".to_string()));
    }

    #[test]
    fn quellendokumente_und_quellendokument_lesen_ohne_entpacken() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture(&dir);
        let con = rusqlite::Connection::open(&pfad).unwrap();
        con.execute_batch("CREATE TABLE quellendokument (name TEXT PRIMARY KEY, format TEXT NOT NULL, inhalt BLOB NOT NULL);").unwrap();
        con.execute("INSERT INTO quellendokument (name, format, inhalt) VALUES ('testdaten-zusammenhaenge.md', 'MD', ?1)", params![b"Hallo Welt".as_slice()]).unwrap();
        assert_eq!(quellendokumente(&pfad).unwrap(), vec![("testdaten-zusammenhaenge.md".to_string(), "MD".to_string())]);
        assert_eq!(quellendokument_lesen(&pfad, "testdaten-zusammenhaenge.md").unwrap(), "Hallo Welt");
    }

    #[test]
    fn quellendokumente_ohne_tabelle_liefert_leere_liste_statt_fehler() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture(&dir);
        assert_eq!(quellendokumente(&pfad).unwrap(), Vec::new());
    }

    // ---------------------------------------------------- uds_beleg (Addendum)

    fn uds_beleg_tabelle(con: &rusqlite::Connection) {
        con.execute_batch(
            "CREATE TABLE uds_beleg (signal TEXT NOT NULL, vcds_kennung TEXT NOT NULL, did TEXT NOT NULL, kontext TEXT NOT NULL, nutzdaten TEXT NOT NULL, wert TEXT NOT NULL, einheit TEXT NOT NULL, faktor TEXT NOT NULL, quelle TEXT NOT NULL);",
        )
        .unwrap();
    }

    /// Reales Beispiel aus der Design-Abnahme: zwei Zeilen zu DID `0286` mit
    /// unterschiedlichem `kontext`/`faktor` — beide müssen gefunden UND als
    /// getrennte Einträge gruppiert werden, nie zu einem Wert zusammengefasst.
    #[test]
    fn uds_belege_fuer_did_findet_beide_0286_zeilen_getrennt_nach_kontext() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture(&dir);
        let con = rusqlite::Connection::open(&pfad).unwrap();
        uds_beleg_tabelle(&con);
        con.execute_batch(
            "INSERT INTO uds_beleg VALUES
                ('Spannung Klemme 30','','0286','Lesebefehl für VW e-up, Batteriemanagement 8C','','','','','q1'),
                ('Spannung Klemme 30','','0286','ODIS-Fehlerumgebungsdaten, 1 Byte','8E','14.2','V','0.1','q2');",
        )
        .unwrap();
        let belege = uds_belege_fuer_did(&pfad, "0286").unwrap();
        assert_eq!(belege.len(), 2);
        let gruppiert = gruppiert_nach_kontext(belege);
        assert_eq!(gruppiert.len(), 2, "zwei unterschiedliche Kontexte dürfen nicht zusammengefasst werden");
        assert_eq!(gruppiert[0].0, "Lesebefehl für VW e-up, Batteriemanagement 8C");
        assert_eq!(gruppiert[1].0, "ODIS-Fehlerumgebungsdaten, 1 Byte");
        assert_eq!(gruppiert[1].1[0].faktor, "0.1");
    }

    /// Führende Nullen egal, wie bei der Kennung-Suche (Item 3) — `"286"`
    /// findet auch eine gespeicherte `"0286"`.
    #[test]
    fn uds_belege_fuer_did_vergleicht_numerisch_fuehrende_nullen_egal() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture(&dir);
        let con = rusqlite::Connection::open(&pfad).unwrap();
        uds_beleg_tabelle(&con);
        con.execute("INSERT INTO uds_beleg VALUES ('S','','0286','K','','','','','q')", []).unwrap();
        assert_eq!(uds_belege_fuer_did(&pfad, "286").unwrap().len(), 1);
    }

    #[test]
    fn uds_belege_fuer_did_ohne_tabelle_liefert_leere_liste() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture(&dir);
        assert_eq!(uds_belege_fuer_did(&pfad, "0286").unwrap(), Vec::new());
    }

    /// Zwei Belege mit **gleichem** Kontext bleiben als eigene Einträge INNERHALB
    /// derselben Gruppe erhalten — ein naives Dedup, das pro Kontext nur den
    /// ersten Treffer behält, wäre hier ein Regressionsfehler.
    #[test]
    fn gruppiert_nach_kontext_fasst_gleichen_kontext_nie_zu_einem_eintrag_zusammen() {
        let belege = vec![
            UdsBeleg { kontext: "K1".into(), wert: "1".into(), ..Default::default() },
            UdsBeleg { kontext: "K2".into(), wert: "2".into(), ..Default::default() },
            UdsBeleg { kontext: "K1".into(), wert: "3".into(), ..Default::default() },
        ];
        let g = gruppiert_nach_kontext(belege);
        assert_eq!(g.len(), 2);
        let k1 = &g.iter().find(|(k, _)| k == "K1").unwrap().1;
        assert_eq!(k1.len(), 2, "beide K1-Belege müssen in der Gruppe erhalten bleiben");
        assert_eq!(k1.iter().map(|b| b.wert.as_str()).collect::<Vec<_>>(), vec!["1", "3"]);
    }

    /// Kopfzeile der ROD-Stapelexporte in der echten Katalogdatei (`rohspalte` = 9:
    /// die Spalte „Rohtext“ steht nicht in `zeile.felder`).
    const KOPF: &str = r#"["Abschnitt","Beschreibung","Zeile","Feld 1","Feld 2","Feld 3","Feld 4","Feld 5","Weitere Felder","Rohtext"]"#;

    /// Fixture für das „RF / FFMUX / 5"-Beispiel aus den Abnahmekriterien, Zeilen
    /// und Spalten wie in der echten Katalogdatei: `felder` ist ein an
    /// `export.kopfzeile`/`rohspalte` ausgerichtetes JSON-**Array**, die Auflösung
    /// selbst steht fertig in `katalogtreffer` (Regel, Zeile → Zielzeile).
    pub(crate) fn fixture_mit_katalogbezug(dir: &Path) -> PathBuf {
        let pfad = fixture(dir);
        let con = rusqlite::Connection::open(&pfad).unwrap();
        con.execute_batch(
            r#"CREATE TABLE katalogregel (id INTEGER PRIMARY KEY, export_id INTEGER, abschnitt TEXT, feld INTEGER, ziel_export_id INTEGER, ziel_abschnitt TEXT, werte INTEGER, treffer INTEGER);
               CREATE TABLE katalogtreffer (regel_id INTEGER, zeile_id INTEGER, ziel_zeile_id INTEGER, PRIMARY KEY (regel_id, zeile_id));
               INSERT INTO export (id, datei, bereich, name, format, datensatz_id, rohspalte) VALUES
                  (1, 'RF.csv', '.', 'RF', 'ROD-Stapelexport', '547768', 9),
                  (2, 'TTText-DRV.csv', '.', 'TTText-DRV', 'ROD-Stapelexport', '361645', 9),
                  (3, 'Unit-DRV.csv', '.', 'Unit-DRV', 'ROD-Stapelexport', '', 9);
               INSERT INTO zeile (id, export_id, abschnitt, nummer, kennung, rohtext, felder) VALUES
                  (10, 1, 'FFMUX', '4', '000003', '000003,101', '["FFMUX","Umgebungsdaten / Freeze Frame","4","000003","101","","","",""]'),
                  (11, 1, 'FFMUX', '5', '000003', '000003,101,1,0,0,0.1,1,9,0,0,8,98291', '["FFMUX","Umgebungsdaten / Freeze Frame","5","000003","101","1","0","0","0.1 | 1 | 9 | 0 | 0 | 8 | 98291"]'),
                  (20, 2, 'TXT', '1', '098291', '098291,Spannung Klemme 30,2,00019', '["TXT","Texte","1","098291","Spannung Klemme 30","2","00019","",""]'),
                  (30, 3, 'UNT', '1', '000009', '000009,V', '["UNT","Einheiten","1","000009","V","","","",""]');
               INSERT INTO katalogregel (id, export_id, abschnitt, feld, ziel_export_id, ziel_abschnitt, werte, treffer) VALUES
                  (1, 1, 'FFMUX', 12, 2, 'TXT', 20813, 20800),
                  (2, 1, 'FFMUX', 8, 3, 'UNT', 9, 7);
               INSERT INTO katalogtreffer VALUES (1, 11, 20), (2, 11, 30);"#,
        ).unwrap();
        con.execute("UPDATE export SET kopfzeile = ?1", [KOPF]).unwrap();
        pfad
    }

    #[test]
    fn katalogbezug_liefert_klartext_und_einheit_mit_trefferquote() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_katalogbezug(&dir);
        let treffer = katalogbezug(&pfad, 1, "FFMUX", "5").unwrap();
        let feld12 = treffer.iter().find(|t| t.feld == 12).unwrap();
        assert_eq!(feld12.klartext, "Spannung Klemme 30");
        assert_eq!(feld12.trefferquote, (20800, 20813));
        let feld8 = treffer.iter().find(|t| t.feld == 8).unwrap();
        assert_eq!(feld8.klartext, "V");
        assert_eq!(treffer.len(), 2);
        // Zeile ohne Eintrag in `katalogtreffer`: nichts aufzulösen
        assert!(katalogbezug(&pfad, 1, "FFMUX", "4").unwrap().is_empty());
    }

    /// Gewöhnliche Eingaben sind Text, keine FTS5-Abfragesprache.
    #[test]
    fn freitext_mit_sonderzeichen_wird_woertlich_gesucht() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_zeilen(&dir, &[
            (1, "A", "1", "K1", "04E-906-027-HF.LBL Motor"),
            (1, "A", "2", "K2", "siehe TTText-DRV"),
            (1, "A", "3", "K3", "Klemme \"30\" Spannung"),
            (1, "A", "4", "K4", "Spannung (Klemme 15)"),
        ]);
        let such = |t: &str| {
            let f = KatalogFilter { freitext: t.into(), ..Default::default() };
            suche(&pfad, &f, 0, 10).unwrap_or_else(|e| panic!("„{t}“: {e:#}")).into_iter().map(|z| z.kennung).collect::<Vec<_>>()
        };
        assert_eq!(such("04E-906"), ["K1"]);
        assert_eq!(such("TTText-DRV"), ["K2"]);
        assert_eq!(such("\"30\""), ["K3"]);
        assert_eq!(such("(Klemme 15)"), ["K4"]);
        // mehrere Wörter: alle müssen vorkommen, Reihenfolge egal (wie bisher)
        assert_eq!(such("Spannung Klemme"), ["K3", "K4"]);
        assert_eq!(such("Motor - 906"), ["K1"]);
        for t in ["\"", "*", "rohtext:Motor", "NEAR(", "^Motor", "04E-906*", "a + b", "-", "'"] {
            such(t);
        }
        // Operatoren sind gewöhnliche Wörter
        assert!(such("Motor OR Spannung").is_empty());
        // nur Leerzeichen: kein Filter
        assert_eq!(such("  ").len(), 4);
    }

    #[test]
    fn lehnt_katalog_ohne_rod_alias_ab() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture(&dir);
        rusqlite::Connection::open(&pfad).unwrap().execute_batch("DROP TABLE rod_alias;").unwrap();
        let e = Db::im_speicher().unwrap().katalog_registrieren(&pfad, "x").unwrap_err();
        assert!(format!("{e:#}").contains("rod_alias"), "{e:#}");
        // schon registriert und später unvollständig: die Quellenliste zeigt den Grund
        assert!(format!("{:#}", zeilenzahl(&pfad).unwrap_err()).contains("rod_alias"));
    }

    #[test]
    fn export_seite_blaettert_und_loest_bezuege_nur_der_seite_auf() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_mit_katalogbezug(&dir);
        let seite = |n| export_seite(&pfad, 1, n, 1).unwrap();
        assert_eq!(seite(0).iter().map(|z| z.zeile.nummer.as_str()).collect::<Vec<_>>(), ["4"]);
        assert!(seite(0)[0].bezuege.is_empty());
        assert_eq!(seite(1)[0].zeile.nummer, "5");
        assert_eq!(seite(1)[0].bezuege, katalogbezug(&pfad, 1, "FFMUX", "5").unwrap());
        assert!(seite(2).is_empty());
        assert_eq!(seite_der_zeile(&pfad, 1, 11, 1).unwrap(), 1);
        assert_eq!(seite_der_zeile(&pfad, 1, 11, 200).unwrap(), 0);
        // Katalog ohne Bezugstabellen: Zeilen trotzdem, nur ohne Hinweise
        rusqlite::Connection::open(&pfad).unwrap().execute_batch("DROP TABLE katalogtreffer;").unwrap();
        assert!(seite(1)[0].bezuege.is_empty());
    }

    /// „Inhalt offen“ hat keine Zeilen: `suche` findet nichts, die eigene Liste
    /// nennt Export und Abschnitt.
    #[test]
    fn offene_abschnitte_nennt_export_und_abschnitt() {
        let dir = testverzeichnis("katalog");
        let pfad = fixture_katalogkandidaten(&dir);
        rusqlite::Connection::open(&pfad).unwrap().execute_batch("INSERT INTO rod_status (export_id, abschnitt, status) VALUES (1, 'DTC', 'Inhalt offen');").unwrap();
        let f = KatalogFilter { status: STATUS_OFFEN.into(), ..Default::default() };
        assert!(suche(&pfad, &f, 0, 10).unwrap().is_empty());
        let kurz = |v: Vec<OffenerAbschnitt>| v.into_iter().map(|o| format!("{} {}", o.name, o.abschnitt)).collect::<Vec<_>>();
        let alle = offene_abschnitte(&pfad, &f, 0, 10).unwrap();
        assert_eq!(kurz(offene_abschnitte(&pfad, &f, alle[0].id, 10).unwrap()), ["TTText-DRV DTC"]);
        assert_eq!(kurz(alle), ["TTText2-DRV TXT", "TTText-DRV DTC"]);
        let f = KatalogFilter { abschnitt: "DTC".into(), ..f };
        assert_eq!(kurz(offene_abschnitte(&pfad, &f, 0, 10).unwrap()), ["TTText-DRV DTC"]);
        let f = KatalogFilter { datei: "TTText2-DRV.csv".into(), ..f };
        assert!(offene_abschnitte(&pfad, &f, 0, 10).unwrap().is_empty());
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
            r#"INSERT INTO export (id, datei, bereich, name, format, datensatz_id) VALUES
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
