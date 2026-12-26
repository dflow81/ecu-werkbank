//! Lokaler Textkatalog: eine Sammlung lesbarer Diagnosetexte mit ihren
//! Originalkennungen, nur zum Nachschlagen.
//!
//! ```toml
//! [quelle]
//! name = "Meine Textsammlung"
//! version = "1"
//! sprache = "de"
//! nur_lokal = true          # Kataloge bleiben immer lokal, auch ohne Angabe
//!
//! [umfang]                  # freie Angaben, werden mit gespeichert
//! textkatalog_datei = "texte.rod"
//! einheiten_datei = "einheiten.rod"
//!
//! [code_drv]                # Code-Katalog: Kennung → Text
//! "00000004" = "Beispieltext"
//!
//! [rod_textkatalog]         # Textkatalog: Kennung → Text (mit Katalogfeldern)
//! "000003" = "100m - 125m,7,02562"
//!
//! [rod_einheiten]           # Einheiten: Kennung → Einheit
//! "000003" = "°C"
//!
//! [[quelle_datei]]          # Labelzeilen je Quelldatei, unverändert
//! datei = "Labels/beispiel.lbl"
//! kategorie = "Labeltext"
//! zeilen = ["001,0,Beispielblock"]
//! ```
//!
//! Was bewusst NICHT passiert: Aus den Kennungen werden keine DIDs,
//! Anpassungskanäle, Messwertblöcke oder Rückstellwerte abgeleitet, und kein
//! Eintrag wird einem Steuergerät zugeordnet. Die Kennungen bleiben Text
//! (führende Nullen bleiben erhalten). Eine Katalogquelle ist immer
//! `local_only` — kein Export, keine Schnittstelle.

use super::{Db, ImportErgebnis, QuellArt};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::params;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

/// Tabellen der obersten Ebene, an denen ein Textkatalog erkannt wird.
pub const TABELLEN: &[&str] = &["code_drv", "rod_textkatalog", "rod_einheiten", "quelle_datei"];

/// Interner Schlüssel in `text_catalog_info`: einmaliger Stempel je Import. Quell-
/// und Zeilennummern können nach dem Ersetzen wieder dieselben sein; der Stempel
/// macht jeden Import für zwischengespeicherte Auswertungen (Rohlabel-Index)
/// unterscheidbar. Wird in [`Db::katalog_info`] nicht gezeigt.
pub(crate) const STEMPEL: &str = "~importstempel";

fn neuer_stempel() -> String {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{t:x}-{:x}-{:x}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Textkatalog {
    pub quelle: KatalogQuelle,
    #[serde(default)]
    pub umfang: BTreeMap<String, String>,
    #[serde(default)]
    pub code_drv: BTreeMap<String, String>,
    #[serde(default)]
    pub rod_textkatalog: BTreeMap<String, String>,
    #[serde(default)]
    pub rod_einheiten: BTreeMap<String, String>,
    #[serde(default)]
    pub quelle_datei: Vec<QuellDatei>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct KatalogQuelle {
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub sprache: String,
    #[serde(default)]
    pub herkunft: String,
    #[serde(default)]
    pub lizenz: String,
    #[serde(default)]
    pub nur_lokal: bool,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct QuellDatei {
    pub datei: String,
    #[serde(default)]
    pub kategorie: String,
    pub zeilen: Vec<String>,
}

/// Art eines Katalogeintrags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eintragsart {
    Code,
    Text,
    Einheit,
    Label,
}

impl Eintragsart {
    fn sql(self) -> &'static str {
        match self {
            Eintragsart::Code => "CODE",
            Eintragsart::Text => "TEXT",
            Eintragsart::Einheit => "EINHEIT",
            Eintragsart::Label => "LABEL",
        }
    }

    fn aus_sql(s: &str) -> Self {
        match s {
            "CODE" => Eintragsart::Code,
            "EINHEIT" => Eintragsart::Einheit,
            "LABEL" => Eintragsart::Label,
            _ => Eintragsart::Text,
        }
    }

    pub fn text(self) -> String {
        match self {
            Eintragsart::Code => crate::tr!("Code-Katalog"),
            Eintragsart::Text => crate::tr!("Textkatalog"),
            Eintragsart::Einheit => crate::tr!("Einheit"),
            Eintragsart::Label => crate::tr!("Labelzeile"),
        }
    }
}

/// Wonach gesucht wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Suchfeld {
    /// Kennung, Dateiname oder Text
    #[default]
    Alles,
    /// Originalkennung (auch ohne führende Nullen: „4“ findet „00000004“)
    Kennung,
    /// Teil des Dateinamens
    Datei,
    /// Teil des Texts (Groß-/Kleinschreibung egal)
    Text,
}

/// Ein Treffer im Katalog.
#[derive(Debug, Clone, PartialEq)]
pub struct Treffer {
    pub quelle: String,
    pub art: Eintragsart,
    pub datei: String,
    pub kategorie: String,
    pub kennung: String,
    pub zeile: u32,
    pub text: String,
}

impl Treffer {
    /// Eine Zeile für Liste/Terminal.
    pub fn zeile(&self) -> String {
        let wo = if self.zeile > 0 { format!("{}:{}", self.datei, self.zeile) } else { self.datei.clone() };
        format!("{} {} · {} · {}", self.art.text(), self.kennung, self.text, wo)
    }
}

/// Kennung für die Suche: ohne führende Nullen, groß („00000004“ → „4“, „0“ → „0“).
fn kennung_schluessel(k: &str) -> String {
    let t = k.trim().to_uppercase();
    let ohne = t.trim_start_matches('0');
    if ohne.is_empty() && !t.is_empty() {
        "0".into()
    } else {
        ohne.to_string()
    }
}

/// Ident-Teil einer Labelzeile: alles vor dem ersten Komma.
fn label_kennung(zeile: &str) -> &str {
    zeile.split(',').next().unwrap_or("").trim()
}

impl Textkatalog {
    /// Aus einer TOML-Datei lesen und streng prüfen.
    pub fn lesen(pfad: &Path) -> Result<Textkatalog> {
        let text = std::fs::read_to_string(pfad).with_context(|| crate::tr!("{a} lesen", a = pfad.display()))?;
        Self::aus_text(&text).with_context(|| crate::tr!("{a} ist kein gültiger Textkatalog", a = pfad.display()))
    }

    pub fn aus_text(text: &str) -> Result<Textkatalog> {
        let k: Textkatalog = toml::from_str(text)?;
        k.pruefen()?;
        Ok(k)
    }

    /// Pflichtangaben und Einträge prüfen — vor dem Schreiben, damit nie ein
    /// Teilbestand entsteht.
    pub fn pruefen(&self) -> Result<()> {
        ensure!(!self.quelle.name.trim().is_empty(), crate::tr!("[quelle] name fehlt"));
        ensure!(self.anzahl() > 0, crate::tr!("Der Textkatalog enthält keine Einträge."));
        for (tabelle, liste) in [("code_drv", &self.code_drv), ("rod_textkatalog", &self.rod_textkatalog), ("rod_einheiten", &self.rod_einheiten)] {
            for (k, v) in liste {
                ensure!(!k.trim().is_empty() && k.trim() == k, crate::tr!("[{t}]: ungültige Kennung „{k}“", t = tabelle, k = k));
                ensure!(!v.trim().is_empty(), crate::tr!("[{t}]: leerer Text bei Kennung {k}", t = tabelle, k = k));
            }
        }
        for (i, d) in self.quelle_datei.iter().enumerate() {
            ensure!(!d.datei.trim().is_empty(), crate::tr!("[[quelle_datei]] Nr. {n}: datei fehlt", n = i + 1));
            ensure!(!d.zeilen.is_empty(), crate::tr!("[[quelle_datei]] {a}: keine Zeilen", a = d.datei));
            for (z, zeile) in d.zeilen.iter().enumerate() {
                ensure!(!zeile.trim().is_empty(), crate::tr!("[[quelle_datei]] {a}: Zeile {n} ist leer", a = d.datei, n = z + 1));
            }
        }
        Ok(())
    }

    pub fn labelzeilen(&self) -> usize {
        self.quelle_datei.iter().map(|d| d.zeilen.len()).sum()
    }

    pub fn anzahl(&self) -> usize {
        self.code_drv.len() + self.rod_textkatalog.len() + self.rod_einheiten.len() + self.labelzeilen()
    }
}

impl Db {
    /// Textkatalog als lokale Quelle übernehmen. Eine frühere Quelle mit
    /// gleichem Namen wird in derselben Transaktion ersetzt; geht etwas
    /// schief, bleibt der alte Stand vollständig erhalten.
    pub fn textkatalog_importieren(&self, k: &Textkatalog) -> Result<ImportErgebnis> {
        k.pruefen()?;
        let tx = self.con.unchecked_transaction()?;
        let herkunft = if k.quelle.sprache.trim().is_empty() { k.quelle.herkunft.clone() } else { format!("{} [{}]", k.quelle.herkunft, k.quelle.sprache.trim()) };
        let q = self.quelle_fuer_import(QuellArt::User, super::Importart::Textkatalog, &k.quelle.name, &k.quelle.version, &k.quelle.lizenz, herkunft.trim())?;
        // immer lokal — egal, was in der Datei steht
        tx.execute("UPDATE data_source SET local_only = 1 WHERE id = ?1", [q])?;
        let mut asam_uebersprungen = 0usize;
        let mut web_uebersprungen = 0usize;
        {
            let mut info = tx.prepare("INSERT INTO text_catalog_info (source_id, key, value) VALUES (?1, ?2, ?3)")?;
            for (key, wert) in &k.umfang {
                info.execute(params![q, key, wert])?;
            }
            if !k.quelle.sprache.trim().is_empty() {
                info.execute(params![q, "sprache", k.quelle.sprache.trim()])?;
            }
            info.execute(params![q, STEMPEL, neuer_stempel()])?;
            let mut ein = tx.prepare(
                "INSERT INTO text_catalog (source_id, kind, file, category, ident, ident_key, line_no, text, text_key)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            let datei = |schluessel: &str, ersatz: &str| k.umfang.get(schluessel).cloned().unwrap_or_else(|| ersatz.to_string());
            for (art, liste, d) in [
                (Eintragsart::Code, &k.code_drv, datei("code_datei", "[code_drv]")),
                (Eintragsart::Text, &k.rod_textkatalog, datei("textkatalog_datei", "[rod_textkatalog]")),
                (Eintragsart::Einheit, &k.rod_einheiten, datei("einheiten_datei", "[rod_einheiten]")),
            ] {
                for (kennung, text) in liste {
                    ein.execute(params![q, art.sql(), d, "", kennung, kennung_schluessel(kennung), 0, text, text.to_lowercase()])?;
                }
            }
            // zusätzlich zur normalen Kennung→Text-Zeile oben: Zeilen, die eine
            // konkrete .rod-Katalogdatei beschreiben (Schlüssel `ASAM/…`),
            // strukturiert ablegen (Task „Diagnosekataloge Steuergeräten
            // zuordnen"). Unerwartetes Format oder eine normale Kennung ergibt
            // `None` und wird hier übersprungen — die Zeile bleibt oben als
            // gewöhnlicher Volltext erhalten.
            let mut asam_ein = tx.prepare(
                "INSERT INTO asam_katalog_eintrag (source_id, sammlung, dateiname, asam_kennung, datensatz_id, vorhanden, offen)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (kennung, text) in &k.rod_textkatalog {
                match super::asam_katalog::asam_eintrag_parsen(kennung, text) {
                    Some(e) => {
                        asam_ein.execute(params![q, e.sammlung, e.dateiname, e.asam_kennung, e.datensatz_id, e.vorhanden.join(","), e.offen.join(",")])?;
                    }
                    // nur `ASAM/…`-Zeilen zählen als übersprungen — eine normale
                    // Kennung wird gar nicht erst als ASAM-Zeile erwartet (Finding 6).
                    None if kennung.starts_with("ASAM/") => asam_uebersprungen += 1,
                    None => {}
                }
            }
            // wie oben für ASAM, aber für Web-Diagnosenachweise (Schlüssel
            // `Web/<Tabelle>.tsv/<Zeile>`, siehe web_beleg.rs) — ebenfalls rein
            // additiv, die normale Kennung→Text-Zeile bleibt unverändert.
            for (kennung, text) in &k.rod_textkatalog {
                match super::web_beleg::web_beleg_parsen(kennung, text) {
                    Some(b) => super::web_beleg::web_beleg_insert(&tx, q, &b)?,
                    None if kennung.starts_with("Web/") => web_uebersprungen += 1,
                    None => {}
                }
            }
            for f in &k.quelle_datei {
                for (i, zeile) in f.zeilen.iter().enumerate() {
                    let kennung = label_kennung(zeile);
                    ein.execute(params![q, Eintragsart::Label.sql(), f.datei, f.kategorie, kennung, kennung_schluessel(kennung), i as i64 + 1, zeile, zeile.to_lowercase()])?;
                }
            }
        }
        tx.commit()?;
        Ok(ImportErgebnis {
            quelle_id: q,
            katalog_codes: k.code_drv.len(),
            katalog_texte: k.rod_textkatalog.len(),
            katalog_einheiten: k.rod_einheiten.len(),
            katalog_labelzeilen: k.labelzeilen(),
            katalog_asam_uebersprungen: asam_uebersprungen,
            katalog_web_uebersprungen: web_uebersprungen,
            ..Default::default()
        })
    }

    /// Anzahl Katalogeinträge einer Quelle je Art: (Codes, Texte, Einheiten, Labelzeilen).
    pub fn katalog_anzahl(&self, quelle: i64) -> Result<(usize, usize, usize, usize)> {
        let mut st = self.con.prepare("SELECT kind, COUNT(*) FROM text_catalog WHERE source_id = ?1 GROUP BY kind")?;
        let mut n = (0, 0, 0, 0);
        for r in st.query_map([quelle], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize)))? {
            let (art, z) = r?;
            match Eintragsart::aus_sql(&art) {
                Eintragsart::Code => n.0 = z,
                Eintragsart::Text => n.1 = z,
                Eintragsart::Einheit => n.2 = z,
                Eintragsart::Label => n.3 = z,
            }
        }
        Ok(n)
    }

    /// Angaben zum Umfang einer Katalogquelle (Schlüssel → Text).
    pub fn katalog_info(&self, quelle: i64) -> Result<Vec<(String, String)>> {
        let mut st = self.con.prepare("SELECT key, value FROM text_catalog_info WHERE source_id = ?1 AND key <> ?2 ORDER BY key")?;
        let v = st.query_map(params![quelle, STEMPEL], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Im Textkatalog suchen. Gibt höchstens `grenze` Treffer und die
    /// Gesamtzahl zurück. Leere Suche = Fehler.
    pub fn katalog_suchen(&self, suche: &str, feld: Suchfeld, grenze: usize) -> Result<(Vec<Treffer>, usize)> {
        let s = suche.trim();
        if s.is_empty() {
            bail!(crate::tr!("Bitte einen Suchbegriff eingeben."));
        }
        let muster = format!("%{}%", s.to_lowercase().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let kennung = kennung_schluessel(s);
        let bedingung = match feld {
            Suchfeld::Kennung => "t.ident_key = ?2",
            Suchfeld::Datei => "lower(t.file) LIKE ?1 ESCAPE '\\'",
            Suchfeld::Text => "t.text_key LIKE ?1 ESCAPE '\\'",
            Suchfeld::Alles => "(t.ident_key = ?2 OR lower(t.file) LIKE ?1 ESCAPE '\\' OR t.text_key LIKE ?1 ESCAPE '\\')",
        };
        // beide Parameter immer im Text, damit jede Abfrage beide bekommt
        let bedingung = format!("?1 IS NOT NULL AND ?2 IS NOT NULL AND {bedingung}");
        let gesamt: i64 = self.con.query_row(&format!("SELECT COUNT(*) FROM text_catalog t WHERE {bedingung}"), params![muster, kennung], |r| r.get(0))?;
        let mut st = self.con.prepare(&format!(
            "SELECT s.source_name, t.kind, t.file, t.category, t.ident, t.line_no, t.text
               FROM text_catalog t JOIN data_source s ON s.id = t.source_id
              WHERE {bedingung}
              ORDER BY (t.ident_key = ?2) DESC, t.kind, t.file, t.line_no, t.ident LIMIT ?3"
        ))?;
        let v = st
            .query_map(params![muster, kennung, grenze as i64], |r| {
                Ok(Treffer {
                    quelle: r.get(0)?,
                    art: Eintragsart::aus_sql(&r.get::<_, String>(1)?),
                    datei: r.get(2)?,
                    kategorie: r.get(3)?,
                    kennung: r.get(4)?,
                    zeile: r.get::<_, i64>(5)? as u32,
                    text: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((v, gesamt as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Erfundene Beispieldaten (keine echten Katalogtexte).
    const BEISPIEL: &str = r#"
# Testkatalog
[quelle]
name = "Testkatalog"
version = "1"
sprache = "de"
nur_lokal = false

[umfang]
textkatalog_datei = "TEST/Text.rod"
einheiten_datei = "TEST/Einheit.rod"
zuordnung = "keine"

[code_drv]
"00000004" = "Steuergerät für Testbetrieb"
"00012345" = "Pumpe für Prüfflüssigkeit"

[rod_textkatalog]
"000003" = "100m - 125m,7,02562"
"000120" = "Prüfwert erreicht,1,00007"

[rod_einheiten]
"000003" = "°C"

[[quelle_datei]]
datei = "Labels/TEST-0001.lbl"
kategorie = "Labeltext"
zeilen = ["001,0,Testblock Pumpe", "001,1,Druck,Sollwert: 1...2 bar"]

[[quelle_datei]]
datei = "Labels/TEST-0002.lbl"
kategorie = "Labeltext"
zeilen = ["B060,0,Grundeinstellung Test"]
"#;

    #[test]
    fn import_suche_ersetzen_loeschen() {
        let db = Db::im_speicher().unwrap();
        let k = Textkatalog::aus_text(BEISPIEL).unwrap();
        for _ in 0..2 {
            let e = db.textkatalog_importieren(&k).unwrap();
            assert_eq!((e.katalog_codes, e.katalog_texte, e.katalog_einheiten, e.katalog_labelzeilen), (2, 2, 1, 3));
        }
        // erneuter Import ersetzt — keine Duplikate
        let q = db.quellen().unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].zeilen, 8);
        assert!(q[0].nur_lokal && !q[0].ist_teilbar(), "Kataloge bleiben immer lokal");
        assert_eq!(db.katalog_anzahl(q[0].id).unwrap(), (2, 2, 1, 3));
        assert!(db.katalog_info(q[0].id).unwrap().contains(&("zuordnung".into(), "keine".into())));

        // Kennung mit und ohne führende Nullen
        let (t, n) = db.katalog_suchen("4", Suchfeld::Kennung, 10).unwrap();
        assert_eq!(n, 1);
        assert_eq!(t[0].kennung, "00000004", "Originalkennung bleibt");
        assert_eq!(t[0].art, Eintragsart::Code);
        assert_eq!(db.katalog_suchen("00000004", Suchfeld::Kennung, 10).unwrap().1, 1);
        // gleiche Kennung in zwei Katalogen, Quelldatei bleibt erhalten
        let (t, _) = db.katalog_suchen("000003", Suchfeld::Kennung, 10).unwrap();
        let dateien: Vec<&str> = t.iter().map(|t| t.datei.as_str()).collect();
        assert_eq!(dateien, ["TEST/Einheit.rod", "TEST/Text.rod"]);
        // Text (Groß/klein egal, Umlaute), Dateiname, Labelzeile mit Zeilennummer
        assert_eq!(db.katalog_suchen("PRÜF", Suchfeld::Text, 10).unwrap().1, 2);
        let (t, n) = db.katalog_suchen("test-0002", Suchfeld::Datei, 10).unwrap();
        assert_eq!((n, t[0].kennung.as_str(), t[0].zeile), (1, "B060", 1));
        assert_eq!(db.katalog_suchen("pumpe", Suchfeld::Alles, 10).unwrap().1, 2);
        // Platzhalter im Suchtext sind wörtlich
        assert_eq!(db.katalog_suchen("%", Suchfeld::Text, 10).unwrap().1, 0);
        // Grenze
        let (t, n) = db.katalog_suchen("test", Suchfeld::Alles, 2).unwrap();
        assert_eq!((t.len(), n), (2, 7));

        // nichts davon landet in Export oder Schnittstelle
        let (export, weg) = db.paket_exportieren("x", "CC0-1.0").unwrap();
        assert_eq!(weg.len(), 1);
        assert!(export.hersteller.is_empty() && export.fehler.is_empty());
        let (_, quellen) = super::super::api::antworten(&db, "GET", "/api/v1/quellen");
        assert_eq!(quellen, serde_json::json!([]));
        let (_, status) = super::super::api::antworten(&db, "GET", "/api/v1/status");
        assert!(status["tabellen"].get("text_catalog").is_none() && status["tabellen"]["data_source"] == 0, "{status}");

        // keine Ableitung: keine Steuergeräte, DIDs, Kanäle
        let stat: std::collections::HashMap<_, _> = db.statistik().unwrap().into_iter().collect();
        assert_eq!((stat["ecu"], stat["did"], stat["adaptation"], stat["text_catalog"]), (0, 0, 0, 8));

        // Löschen nach Quelle
        assert!(db.quelle_entfernen(q[0].id).unwrap());
        assert_eq!(db.katalog_suchen("test", Suchfeld::Alles, 10).unwrap().1, 0);
        assert!(db.katalog_info(q[0].id).unwrap().is_empty());
    }

    #[test]
    fn fehlerhafter_import_laesst_alten_stand_stehen() {
        let db = Db::im_speicher().unwrap();
        db.textkatalog_importieren(&Textkatalog::aus_text(BEISPIEL).unwrap()).unwrap();
        // strenge Prüfung: unbekannte Felder, leere Texte, leere Kennungen
        assert!(Textkatalog::aus_text(&BEISPIEL.replace("sprache = \"de\"", "sprache = \"de\"\nunbekannt = 1")).is_err());
        assert!(Textkatalog::aus_text(&BEISPIEL.replace("\"000003\" = \"°C\"", "\"000003\" = \"\"")).is_err());
        assert!(Textkatalog::aus_text(&BEISPIEL.replace("\"00000004\"", "\" 0004\"")).is_err());
        assert!(Textkatalog::aus_text(&BEISPIEL.replace("\"B060,0,Grundeinstellung Test\"", "\"  \"")).is_err());
        // Fehler mitten im Schreiben (Datenbank lehnt ab) → nichts Halbes, alter Stand bleibt
        let mut k = Textkatalog::aus_text(BEISPIEL).unwrap();
        k.rod_textkatalog.insert("999999".into(), "neu".into());
        db.con.execute_batch("CREATE TRIGGER stopp BEFORE INSERT ON text_catalog WHEN NEW.ident = '999999' BEGIN SELECT RAISE(ABORT, 'Test'); END;").unwrap();
        assert!(db.textkatalog_importieren(&k).is_err());
        let q = db.quellen().unwrap();
        assert_eq!((q.len(), q[0].zeilen), (1, 8));
        assert_eq!(db.katalog_suchen("neu", Suchfeld::Text, 10).unwrap().1, 0);
    }

    /// Erfundene Beispieldaten: ASAM-Katalogeinträge im `[rod_textkatalog]`
    /// (siehe `asam_katalog::asam_eintrag_parsen`).
    const ASAM_BEISPIEL: &str = r#"
[quelle]
name = "ASAM-Testkatalog"
version = "1"

[rod_textkatalog]
"000003" = "100m - 125m,7,02562"
"ASAM/30.0.0/DEMO_Motor.rod" = "DEMO_Motor.rod · 30.0.0 · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 123456 | Lesbare Abschnitte CMP, MWB"
"ASAM/Installation/DEMO_Getriebe.rod" = "DEMO_Getriebe.rod · Installation · Teilweise lesbar | ASAM-Kennung DEMO_Getriebe | Datensatz-ID 0087654321 | Lesbare Abschnitte CMP | Offene Abschnitte MWB"
"#;

    #[test]
    fn import_speichert_asam_eintraege_strukturiert() {
        let db = Db::im_speicher().unwrap();
        db.textkatalog_importieren(&Textkatalog::aus_text(ASAM_BEISPIEL).unwrap()).unwrap();

        // genau 2 ASAM-Zeilen, die normale Kennung-Zeile landet nicht dort
        let gesamt: i64 = db.con.query_row("SELECT COUNT(*) FROM asam_katalog_eintrag", [], |r| r.get(0)).unwrap();
        assert_eq!(gesamt, 2);

        let treffer = db.asam_eintraege_fuer("DEMO_Motor.rod").unwrap();
        assert_eq!(treffer.len(), 1);
        let (_, e) = &treffer[0];
        assert_eq!(e.sammlung, "30.0.0");
        assert_eq!(e.dateiname, "DEMO_Motor.rod");
        assert_eq!(e.asam_kennung, "DEMO_Motor");
        assert_eq!(e.datensatz_id, "123456");
        assert_eq!(e.vorhanden, vec!["CMP".to_string(), "MWB".to_string()]);
        assert_eq!(e.offen, Vec::<String>::new());

        let treffer2 = db.asam_eintraege_fuer("DEMO_Getriebe.rod").unwrap();
        assert_eq!(treffer2.len(), 1);
        assert_eq!(treffer2[0].1.datensatz_id, "0087654321", "führende Null bleibt erhalten");

        // die normale text_catalog-Zeile für die ASAM-Kennung bleibt bestehen
        // (Volltextsuche unverändert)
        let n: i64 = db.con.query_row("SELECT COUNT(*) FROM text_catalog WHERE ident = ?1", params!["ASAM/30.0.0/DEMO_Motor.rod"], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn import_ueberspringt_asam_zeile_mit_unerwartetem_format_ohne_absturz() {
        let db = Db::im_speicher().unwrap();
        let kaputt = r#"
[quelle]
name = "ASAM-Testkatalog kaputt"
version = "1"

[rod_textkatalog]
"ASAM/30.0.0/DEMO_Motor.rod" = "DEMO_Motor.rod · 30.0.0 · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 123456 | Lesbare Abschnitte CMP, MWB"
"ASAM/30.0.0/DEMO_Kaputt.rod" = "kein gültiges ASAM-Wertformat"
"#;
        let k = Textkatalog::aus_text(kaputt).unwrap();
        let e = db.textkatalog_importieren(&k).unwrap();
        assert_eq!(e.katalog_texte, 2, "Import läuft trotz kaputter ASAM-Zeile vollständig durch");
        // Review-Fund (Finding 6, Spec-Anforderung): eine übersprungene ASAM-Zeile
        // wird gemeldet, nicht nur stillschweigend übersprungen.
        assert_eq!(e.katalog_asam_uebersprungen, 1, "kaputte ASAM-Zeile wird als übersprungen gezählt");

        let gesamt: i64 = db.con.query_row("SELECT COUNT(*) FROM asam_katalog_eintrag", [], |r| r.get(0)).unwrap();
        assert_eq!(gesamt, 1, "nur die gültige Zeile landet strukturiert");
        assert_eq!(db.asam_eintraege_fuer("DEMO_Motor.rod").unwrap().len(), 1);
        assert!(db.asam_eintraege_fuer("DEMO_Kaputt.rod").unwrap().is_empty());

        // beide Zeilen bleiben als Volltext erhalten
        let n: i64 = db.con.query_row("SELECT COUNT(*) FROM text_catalog WHERE source_id = ?1", params![e.quelle_id], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn reimport_derselben_quelle_ersetzt_asam_eintraege_ohne_duplikate() {
        let db = Db::im_speicher().unwrap();
        let erste = r#"
[quelle]
name = "ASAM-Testkatalog Reimport"
version = "1"

[rod_textkatalog]
"ASAM/30.0.0/DEMO_Motor.rod" = "DEMO_Motor.rod · 30.0.0 · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 123456 | Lesbare Abschnitte CMP, MWB"
"ASAM/30.0.0/DEMO_Getriebe.rod" = "DEMO_Getriebe.rod · 30.0.0 · Vollständig lesbar | ASAM-Kennung DEMO_Getriebe | Datensatz-ID 654321 | Lesbare Abschnitte CMP"
"#;
        let e1 = db.textkatalog_importieren(&Textkatalog::aus_text(erste).unwrap()).unwrap();
        let alte_quelle = e1.quelle_id;
        assert_eq!(db.con.query_row::<i64, _, _>("SELECT COUNT(*) FROM asam_katalog_eintrag", [], |r| r.get(0)).unwrap(), 2);

        let zweite = r#"
[quelle]
name = "ASAM-Testkatalog Reimport"
version = "2"

[rod_textkatalog]
"ASAM/30.0.0/DEMO_Motor.rod" = "DEMO_Motor.rod · 30.0.0 · Teilweise lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 999999 | Lesbare Abschnitte CMP | Offene Abschnitte MWB"
"#;
        db.textkatalog_importieren(&Textkatalog::aus_text(zweite).unwrap()).unwrap();

        let gesamt: i64 = db.con.query_row("SELECT COUNT(*) FROM asam_katalog_eintrag", [], |r| r.get(0)).unwrap();
        assert_eq!(gesamt, 1, "keine Duplikate nach Reimport derselben Quelle");
        // die alte DEMO_Getriebe-Zeile ist keine Waise: sie ist (durch
        // ON DELETE CASCADE beim Ersetzen der data_source-Zeile) komplett weg,
        // nicht nur ungenutzt
        assert!(db.asam_eintraege_fuer("DEMO_Getriebe.rod").unwrap().is_empty());

        let treffer = db.asam_eintraege_fuer("DEMO_Motor.rod").unwrap();
        assert_eq!(treffer.len(), 1);
        assert_eq!(treffer[0].0, alte_quelle, "Quelle gleichen Namens behält ihre id");
        assert_eq!(treffer[0].1.datensatz_id, "999999");
    }

    /// Erfundene Beispieldaten: Web-Diagnosenachweise im `[rod_textkatalog]`
    /// (siehe `web_beleg::web_beleg_parsen`).
    const WEB_BEISPIEL: &str = r#"
[quelle]
name = "Web-Testkatalog"
version = "1"

[rod_textkatalog]
"Web/uds-ev-gesamtlisten-nachweise.tsv/000001" = "Öffentliche Scans | Adresse: 13 | SW-Teilenummer: 5Q0907572R | ASAM-Kennung: EV_ACCBOSCHVW416 | ASAM-Version: 003014 | ROD im Webbeleg: EV_ACCBOSCHVW416_003_VW37.rod | Belegart: Steuergerätezuordnung | Beobachtung: Teilenummer, ASAM-Version und ROD-Datei im selben Diagnoseblock. | Quelle: https://forums.ross-tech.com/index.php?threads%2F33976%2F= | Quellenart: Suchauszug"
"Web/obdb-uds-antwortbelege.tsv/000001" = "OBDb-Antwortbeispiele | Modell: Audi-A1 | Antwortquellen: https://a/1 | https://a/2 | Lizenz: CC BY-SA 4.0"
"Web/tab.tsv/bad" = "Öffentliche Scans | Adresse: 01"
"#;

    #[test]
    fn import_speichert_web_belege_strukturiert() {
        let db = Db::im_speicher().unwrap();
        let e = db.textkatalog_importieren(&Textkatalog::aus_text(WEB_BEISPIEL).unwrap()).unwrap();
        assert_eq!(e.katalog_texte, 3, "alle drei Zeilen bleiben als Volltext erhalten");
        assert_eq!(e.katalog_web_uebersprungen, 1, "die Zeile mit nicht-numerischer Zeilennummer wird gemeldet");

        let gesamt: i64 = db.con.query_row("SELECT COUNT(*) FROM web_beleg_eintrag", [], |r| r.get(0)).unwrap();
        assert_eq!(gesamt, 2, "nur die beiden gültigen Web/…-Zeilen landen strukturiert");

        let (teilenummer, asam_version, rod, belegart): (String, String, String, String) = db
            .con
            .query_row(
                "SELECT part_number, asam_version, rod, belegart FROM web_beleg_eintrag WHERE tabelle = 'uds-ev-gesamtlisten-nachweise.tsv'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(teilenummer, "5Q0907572R");
        assert_eq!(asam_version, "003014");
        assert_eq!(rod, "EV_ACCBOSCHVW416_003_VW37.rod");
        assert_eq!(belegart, "Steuergerätezuordnung");

        // OBDb-Quell-URL-Liste bleibt als ein Feld erhalten, nicht an ihrem
        // eigenen " | " aufgetrennt
        let felder_json: String = db.con.query_row("SELECT felder_json FROM web_beleg_eintrag WHERE tabelle = 'obdb-uds-antwortbelege.tsv'", [], |r| r.get(0)).unwrap();
        let felder: Vec<(String, String)> = serde_json::from_str(&felder_json).unwrap();
        assert_eq!(felder.iter().find(|(l, _)| l == "Antwortquellen").unwrap().1, "https://a/1 | https://a/2");

        // nichts davon landet in Export oder Schnittstelle (wie beim ASAM-Katalog)
        let (export, _) = db.paket_exportieren("x", "CC0-1.0").unwrap();
        assert!(export.hersteller.is_empty() && export.fehler.is_empty());
    }

    #[test]
    fn reimport_ersetzt_web_belege_ohne_duplikate() {
        let db = Db::im_speicher().unwrap();
        db.textkatalog_importieren(&Textkatalog::aus_text(WEB_BEISPIEL).unwrap()).unwrap();
        db.textkatalog_importieren(&Textkatalog::aus_text(WEB_BEISPIEL).unwrap()).unwrap();
        let gesamt: i64 = db.con.query_row("SELECT COUNT(*) FROM web_beleg_eintrag", [], |r| r.get(0)).unwrap();
        assert_eq!(gesamt, 2, "Reimport derselben Quelle ersetzt — keine Duplikate");
    }

    #[test]
    fn entfernte_quelle_nimmt_web_belege_mit() {
        let db = Db::im_speicher().unwrap();
        db.textkatalog_importieren(&Textkatalog::aus_text(WEB_BEISPIEL).unwrap()).unwrap();
        let q = db.quellen().unwrap();
        assert!(db.quelle_entfernen(q[0].id).unwrap());
        let gesamt: i64 = db.con.query_row("SELECT COUNT(*) FROM web_beleg_eintrag", [], |r| r.get(0)).unwrap();
        assert_eq!(gesamt, 0);
    }

    /// Abnahme gegen die echte Datei (`logs/uds-ev-webnachweise-ecuwerkbank.toml`,
    /// nicht Teil des Repositories — `logs/` ist in `.gitignore`). Ohne die
    /// Datei wird der Test übersprungen, statt fehlzuschlagen (z. B. in CI).
    #[test]
    fn echte_datei_35110_eintraege_durchsuchbar() {
        let pfad = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/logs/uds-ev-webnachweise-ecuwerkbank.toml"));
        if !pfad.exists() {
            eprintln!("übersprungen: {} fehlt", pfad.display());
            return;
        }
        let db = Db::im_speicher().unwrap();
        let k = Textkatalog::lesen(pfad).unwrap();
        assert_eq!(k.rod_textkatalog.len(), 35110);
        let e = db.textkatalog_importieren(&k).unwrap();
        assert_eq!(e.katalog_texte, 35110);
        let q = db.quellen().unwrap();
        assert_eq!(q[0].zeilen, 35110);

        // Volltextsuche findet OBDb-Zeilen (Modell) und Passat-Zeilen (Kennung)
        assert!(db.katalog_suchen("Audi-A1", Suchfeld::Alles, 10).unwrap().1 > 0);
        assert!(db.katalog_suchen("Passat", Suchfeld::Alles, 10).unwrap().1 > 0);

        // OBDb-Quell-URL-Liste bleibt in einer Stichprobe als ein Feld erhalten
        let felder_json: String = db
            .con
            .query_row("SELECT felder_json FROM web_beleg_eintrag WHERE tabelle = 'obdb-uds-antwortbelege.tsv' LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let felder: Vec<(String, String)> = serde_json::from_str(&felder_json).unwrap();
        let quelle = felder.iter().find(|(l, _)| l == "Antwortquelle" || l == "Definitionsquellen");
        assert!(quelle.is_some(), "{felder:?}");

        // T-Roc: VW26 und VW27 bleiben getrennte Datensätze
        let rods: std::collections::HashSet<String> = db
            .con
            .prepare("SELECT DISTINCT rod FROM web_beleg_eintrag WHERE tabelle = 'uds-ev-websuche-troc-kanalexporte.tsv'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(rods.contains("EV_BCMBOSCH_022_VW26.rod"), "{rods:?}");
        assert!(rods.contains("EV_BCMBOSCH_022_VW27.rod"), "{rods:?}");

        // 5Q0614517GT (VW48-Variante) und 5Q0614517GF (Basisvariante, ohne
        // Suffix) sind eigenständig belegt und werden nicht zusammengeführt —
        // trotz ähnlichen Dateinamens braucht jede Teilenummer ihre eigene
        // Weiterleitung (siehe Abnahmekriterium im Auftrag).
        let rod_gt: String = db.con.query_row("SELECT rod FROM web_beleg_eintrag WHERE part_number = '5Q0614517GT' AND belegart = 'Steuergerätezuordnung'", [], |r| r.get(0)).unwrap();
        let rod_gf: String = db.con.query_row("SELECT rod FROM web_beleg_eintrag WHERE part_number = '5Q0614517GF'", [], |r| r.get(0)).unwrap();
        assert_eq!(rod_gt, "EV_Brake1UDSContiMK100OMG_060_VW48.rod");
        assert_eq!(rod_gf, "EV_Brake1UDSContiMK100OMG_060.rod");
        assert_ne!(rod_gt, rod_gf, "ähnlicher Dateiname ohne Suffix braucht eine eigenständige Weiterleitung");

        // echter widersprüchlicher Fall: dieselbe Teilenummer mit zwei
        // verschiedenen ROD-Dateien aus zwei Belegen — beide bleiben sichtbar,
        // keine stille Wahl.
        let rods_572s: std::collections::HashSet<String> = db
            .con
            .prepare("SELECT DISTINCT rod FROM web_beleg_eintrag WHERE part_number = '5Q0907572S' AND belegart = 'Steuergerätezuordnung'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(rods_572s.len(), 2, "{rods_572s:?}");

        // Reimport liefert dieselbe Gesamtzahl (keine Duplikate)
        db.textkatalog_importieren(&k).unwrap();
        let gesamt: i64 = db.con.query_row("SELECT COUNT(*) FROM web_beleg_eintrag", [], |r| r.get(0)).unwrap();
        let q = db.quellen().unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].zeilen, 35110);
        assert!(gesamt > 0);
    }

    #[test]
    fn erkennung_auch_mit_zitiertem_tabellenkopf() {
        use super::super::import::{toml_art, Art};
        assert_eq!(toml_art(BEISPIEL).unwrap(), Art::Textkatalog);
        // ["quelle"] ist dieselbe Tabelle wie [quelle]
        assert_eq!(toml_art("[\"quelle\"]\n\"name\" = \"P\"\n").unwrap(), Art::Datenpaket);
        assert_eq!(toml_art("[[\"fehler\"]]\ncode = \"P0001\"\ntext = \"x\"\n[\"quelle\"]\nname = \"P\"\n").unwrap(), Art::Datenpaket);
        assert_eq!(toml_art("[\"ecu\"]\naddress = 1\n").unwrap(), Art::Label);
        // „[quelle]“ nur in einem mehrzeiligen Text zählt nicht
        assert!(toml_art("text = '''\n[quelle]\n'''\n").is_err());
        assert!(toml_art("quelle = 1\n").is_err());
        assert!(toml_art("[quelle\n").is_err());
    }
}
