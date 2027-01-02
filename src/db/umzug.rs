//! Einzelne Diagnosequellen aus einer anderen Datenbank übernehmen — für den
//! privaten Umzug auf einen neuen Rechner (Sicherungsbrowser,
//! [`crate::datensicherung::quelle_zurueckspielen`]).
//!
//! Die andere Datenbank (Kopie aus der Sicherung, auf den aktuellen Stand
//! gebracht) wird angehängt; kopiert werden alle Zeilen der gewählten Quelle in
//! jeder Tabelle mit `source_id`, dazu die Zeilen, die an ihren Steuergeräten
//! (`ecu_id`) bzw. CAN-Botschaften (`can_message_id`) hängen — mit neuen
//! Nummern hier. Hersteller werden über den Namen zugeordnet (fehlende angelegt).
//! Fahrzeugmodelle, Varianten und eigene Texte gehören keiner Quelle und bleiben
//! außen vor. Herkunft, Lizenz, Version, Importzeitpunkt und „nur lokal“ bleiben
//! erhalten; damit gelten die Weitergabe- und Schnittstellenregeln unverändert.
//!
//! Gleiche Quelle hier = gleiche Art, gleicher Name und gleiche Importart (wie beim
//! Neuimport, [`super::Importart::ersetzt`]); gleichnamige Quellen anderer
//! Importart bestehen nebeneinander. Eine gleiche Quelle wird nur auf ausdrücklichen
//! Wunsch ersetzt und behält dabei ihre Nummer. Alles in einer Transaktion.

use super::{Db, Importart, Quelle};
use anyhow::{bail, Context, Result};
use rusqlite::params;
use std::path::Path;

/// Eine Quelle der anderen Datenbank, verglichen mit dem Bestand hier.
#[derive(Debug, Clone, PartialEq)]
pub struct FremdeQuelle {
    /// so, wie sie in der anderen Datenbank steht (`id` dort)
    pub quelle: Quelle,
    pub stand: QuellStand,
}

#[derive(Debug, Clone, PartialEq)]
pub enum QuellStand {
    /// keine gleiche Quelle hier
    Neu,
    /// gleiche Quelle hier, gleiche Version, gleicher Importzeitpunkt und Umfang
    Gleich(i64),
    /// gleiche Quelle hier, aber anders (wird nur auf Wunsch ersetzt)
    Konflikt(Quelle),
}

impl FremdeQuelle {
    pub fn text(&self) -> String {
        let q = &self.quelle;
        let mut t = format!("{} ({}", q.name, q.art.text());
        if !q.version.is_empty() {
            t.push_str(&format!(", {}", q.version));
        }
        t.push_str(&format!(", {})", crate::tr!("{a} Einträge", a = q.zeilen)));
        if q.nur_lokal {
            t.push_str(&crate::tr!(" — nur lokal, nicht weitergeben"));
        } else if !q.ist_teilbar() {
            t.push_str(&crate::tr!(" — Lizenz erlaubt keine Weitergabe"));
        }
        t
    }

    pub fn zustand(&self) -> String {
        match &self.stand {
            QuellStand::Neu => crate::tr!("neu — gibt es hier noch nicht"),
            QuellStand::Gleich(_) => crate::tr!("hier schon vorhanden, gleich"),
            QuellStand::Konflikt(h) => crate::tr!(
                "Konflikt: hier {a}, {b} Einträge, übernommen {c} — bleibt, außer „ersetzen“",
                a = if h.version.is_empty() { "–".to_string() } else { h.version.clone() },
                b = h.zeilen,
                c = &h.importiert
            ),
        }
    }
}

/// Ergebnis von [`Db::quelle_uebernehmen_aus`].
#[derive(Debug, Clone, PartialEq)]
pub struct Uebernommen {
    /// Nummer hier
    pub id: i64,
    pub name: String,
    pub eintraege: u64,
    /// ersetzte Quelle hier (Name, Einträge vorher)
    pub ersetzt: Option<(String, u64)>,
}

/// Tabellen, die keiner Quelle gehören (Stammdaten) oder eigens behandelt werden.
/// Dieselbe Quelle? Art und Name gleich, Importart gleich oder eine davon ein vor
/// Schema 9 übernommenes Datenpaket (Importart unbekannt) — in beide Richtungen,
/// weil die Sicherung älter oder neuer sein kann als der Bestand hier.
fn gleiche_quelle(a: &Quelle, b: &Quelle) -> bool {
    // Die Sammlung der Auto-Scan-Protokolle gibt es nur einmal, auch unter ihrem
    // Namen aus älteren Programmständen.
    if a.art == super::QuellArt::User && b.art == a.art && a.import == super::Importart::Protokoll && b.import == a.import {
        return true;
    }
    a.art == b.art && a.name == b.name && (a.import.ersetzt(b.import) || b.import.ersetzt(a.import))
}

const NICHT_KOPIEREN: &[&str] = &["data_source", "ecu", "can_message", "manufacturer", "vehicle_model", "vehicle_variant", "vehicle_ecu"];

impl Db {
    /// Quellen hier, die eine Quelle mit (Art, Name, Importart) ersetzen würde.
    pub(super) fn gleiche_quellen(&self, q: &Quelle) -> Result<Vec<Quelle>> {
        Ok(self.quellen()?.into_iter().filter(|h| gleiche_quelle(h, q)).collect())
    }

    /// Quellen der anderen Datenbank mit ihrem Stand hier.
    pub fn fremde_quellen(&self, andere: &Db) -> Result<Vec<FremdeQuelle>> {
        let hier = self.quellen()?;
        Ok(andere
            .quellen()?
            .into_iter()
            .map(|q| {
                let gleich: Vec<&Quelle> = hier.iter().filter(|h| gleiche_quelle(h, &q)).collect();
                let stand = match gleich.first() {
                    None => QuellStand::Neu,
                    Some(h) if gleich.len() == 1 && h.version == q.version && h.importiert == q.importiert && h.zeilen == q.zeilen && h.nur_lokal == q.nur_lokal => QuellStand::Gleich(h.id),
                    Some(h) => QuellStand::Konflikt((*h).clone()),
                };
                FremdeQuelle { quelle: q, stand }
            })
            .collect())
    }

    /// Quelle `id` aus der Datenbank-Datei `pfad` (auf aktuellem Schema) übernehmen.
    /// Gibt es hier eine gleiche Quelle, nur mit `ersetzen` (sonst Fehler, nichts geändert).
    pub fn quelle_uebernehmen_aus(&self, pfad: &Path, id: i64, ersetzen: bool) -> Result<Uebernommen> {
        self.con.execute("ATTACH DATABASE ?1 AS umzug", params![pfad.to_string_lossy()]).with_context(|| crate::tr!("{a} öffnen", a = pfad.display()))?;
        let r = (|| {
            let v: u32 = self.con.query_row("PRAGMA umzug.user_version", [], |r| r.get(0))?;
            if v != super::SCHEMA_VERSION {
                bail!(crate::tr!("Datenbank hat Schema-Version {a}, erwartet {b} — einmal „ecu-werkbank db“ ausführen.", a = v, b = super::SCHEMA_VERSION));
            }
            self.con.execute_batch("BEGIN IMMEDIATE")?;
            let r = self.quelle_kopieren(id, ersetzen);
            match &r {
                Ok(_) => self.con.execute_batch("COMMIT")?,
                Err(_) => {
                    let _ = self.con.execute_batch("ROLLBACK");
                }
            }
            r
        })();
        let _ = self.con.execute_batch("DETACH DATABASE umzug");
        if r.is_ok() {
            self.protokoll_quelle_benennen()?;
        }
        r
    }

    fn quelle_kopieren(&self, alt: i64, ersetzen: bool) -> Result<Uebernommen> {
        let q: Quelle = {
            let mut st = self.con.prepare("SELECT source_type, source_name, version, license, origin, imported_at, local_only, import_kind FROM umzug.data_source WHERE id = ?1")?;
            let mut r = st.query(params![alt])?;
            let Some(r) = r.next()? else { bail!(crate::tr!("Quelle {a} ist nicht in der Sicherung.", a = alt)) };
            Quelle {
                id: alt,
                art: super::QuellArt::aus_text(&r.get::<_, String>(0)?).unwrap_or(super::QuellArt::Manual),
                name: r.get(1)?,
                version: r.get(2)?,
                lizenz: r.get(3)?,
                herkunft: r.get(4)?,
                importiert: r.get(5)?,
                zeilen: 0,
                nur_lokal: r.get(6)?,
                import: Importart::aus_sql(&r.get::<_, String>(7)?),
            }
        };
        let gleich = self.gleiche_quellen(&q)?;
        if !gleich.is_empty() && !ersetzen {
            bail!(crate::tr!("„{a}“ gibt es hier schon — nichts übernommen (zum Ersetzen ausdrücklich „ersetzen“ wählen, in der Kommandozeile --ueberschreiben).", a = &q.name));
        }
        let ersetzt = gleich.first().map(|h| (h.name.clone(), h.zeilen));
        // ersetzen: gleiche Quellen hier entfernen, die erste Nummer bleibt
        for h in &gleich {
            self.con.execute("DELETE FROM main.data_source WHERE id = ?1", params![h.id])?;
        }
        self.con.execute(
            "INSERT INTO main.data_source (id, source_type, source_name, version, license, origin, imported_at, local_only, import_kind) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![gleich.first().map(|h| h.id), q.art.text(), q.name, q.version, q.lizenz, q.herkunft, q.importiert, q.nur_lokal, q.import.sql()],
        )?;
        let neu = self.con.last_insert_rowid();

        // Hersteller über den Namen
        let mut hersteller: std::collections::HashMap<i64, i64> = Default::default();
        let mut hersteller_hier = |alt_id: Option<i64>| -> Result<Option<i64>> {
            let Some(a) = alt_id else { return Ok(None) };
            if let Some(n) = hersteller.get(&a) {
                return Ok(Some(*n));
            }
            let name: String = self.con.query_row("SELECT name FROM umzug.manufacturer WHERE id = ?1", params![a], |r| r.get(0))?;
            let n = match self.con.query_row("SELECT id FROM main.manufacturer WHERE name = ?1", params![name], |r| r.get(0)) {
                Ok(n) => n,
                Err(rusqlite::Error::QueryReturnedNoRows) => {
                    self.con.execute(
                        "INSERT INTO main.manufacturer (name, country, brand_group, logo, supported_protocols, vin_wmi, created_at, updated_at)
                         SELECT name, country, brand_group, logo, supported_protocols, vin_wmi, created_at, updated_at FROM umzug.manufacturer WHERE id = ?1",
                        params![a],
                    )?;
                    self.con.last_insert_rowid()
                }
                Err(e) => return Err(e.into()),
            };
            hersteller.insert(a, n);
            Ok(Some(n))
        };

        // Steuergeräte und CAN-Botschaften mit neuen Nummern; Zuordnung in Hilfstabellen
        self.con.execute_batch(
            "DROP TABLE IF EXISTS temp.umzug_ecu; CREATE TEMP TABLE umzug_ecu (alt INTEGER PRIMARY KEY, neu INTEGER NOT NULL);
             DROP TABLE IF EXISTS temp.umzug_can; CREATE TEMP TABLE umzug_can (alt INTEGER PRIMARY KEY, neu INTEGER NOT NULL);",
        )?;
        for (tabelle, zuordnung) in [("ecu", "umzug_ecu"), ("can_message", "umzug_can")] {
            let spalten: Vec<String> = self.spalten("main", tabelle)?.into_iter().filter(|s| s != "id").collect();
            let ids: Vec<(i64, Option<i64>)> = {
                let mut st = self.con.prepare(&format!("SELECT id, manufacturer_id FROM umzug.{tabelle} WHERE source_id = ?1 ORDER BY id"))?;
                let v = st.query_map(params![alt], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
                v
            };
            let werte: Vec<String> = spalten
                .iter()
                .map(|s| match s.as_str() {
                    "source_id" => "?2".to_string(),
                    "manufacturer_id" => "?3".to_string(),
                    s => format!("\"{s}\""),
                })
                .collect();
            let sql = format!("INSERT INTO main.{tabelle} ({}) SELECT {} FROM umzug.{tabelle} WHERE id = ?1", spalten.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(", "), werte.join(", "));
            for (a, m) in ids {
                let m = hersteller_hier(m)?;
                self.con.execute(&sql, params![a, neu, m])?;
                let n = self.con.last_insert_rowid();
                self.con.execute(&format!("INSERT INTO temp.{zuordnung} (alt, neu) VALUES (?1, ?2)"), params![a, n])?;
            }
        }

        // alle übrigen Tabellen: Zeilen der Quelle bzw. ihrer Steuergeräte/Botschaften
        let tabellen: Vec<String> = {
            let mut st = self.con.prepare("SELECT name FROM main.sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")?;
            let v = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            v
        };
        for t in tabellen.iter().filter(|t| !NICHT_KOPIEREN.contains(&t.as_str())) {
            let info = self.tabelleninfo("main", t)?;
            let hat = |s: &str| info.iter().any(|(n, _)| n == s);
            let bedingung = if hat("source_id") {
                "source_id = ?1"
            } else if hat("ecu_id") {
                "ecu_id IN (SELECT alt FROM temp.umzug_ecu)"
            } else if hat("can_message_id") {
                "can_message_id IN (SELECT alt FROM temp.umzug_can)"
            } else {
                continue;
            };
            // eine eigene Ganzzahl-Nummer wird hier neu vergeben
            let spalten: Vec<&String> = info.iter().filter(|(n, rowid)| !(*rowid && n == "id")).map(|(n, _)| n).collect();
            let werte: Vec<String> = spalten
                .iter()
                .map(|s| match s.as_str() {
                    "source_id" => "?2".to_string(),
                    "ecu_id" => "(SELECT neu FROM temp.umzug_ecu WHERE alt = q.ecu_id)".to_string(),
                    "can_message_id" => "(SELECT neu FROM temp.umzug_can WHERE alt = q.can_message_id)".to_string(),
                    s => format!("q.\"{s}\""),
                })
                .collect();
            // Belege anderer Quellen hier bleiben (gleicher Schlüssel)
            let oder = if t == "label_beleg" { "OR IGNORE " } else { "" };
            let sql = format!(
                "INSERT {oder}INTO main.\"{t}\" ({}) SELECT {} FROM umzug.\"{t}\" q WHERE {bedingung}",
                spalten.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(", "),
                werte.join(", ")
            );
            // ?1/?2 kommen nur bei Tabellen mit eigener Quellspalte vor
            let n = if hat("source_id") { self.con.execute(&sql, params![alt, neu]) } else { self.con.execute(&sql, []) };
            n.with_context(|| crate::tr!("Übernehmen: {a}", a = t))?;
        }
        self.con.execute_batch("DROP TABLE temp.umzug_ecu; DROP TABLE temp.umzug_can;")?;
        let eintraege = self.quellen()?.into_iter().find(|x| x.id == neu).map(|x| x.zeilen).unwrap_or(0);
        Ok(Uebernommen { id: neu, name: q.name, eintraege, ersetzt })
    }

    fn spalten(&self, schema: &str, tabelle: &str) -> Result<Vec<String>> {
        Ok(self.tabelleninfo(schema, tabelle)?.into_iter().map(|(n, _)| n).collect())
    }

    /// (Spalte, ist die Zeilennummer = INTEGER PRIMARY KEY)
    fn tabelleninfo(&self, schema: &str, tabelle: &str) -> Result<Vec<(String, bool)>> {
        let mut st = self.con.prepare(&format!("PRAGMA {schema}.table_info(\"{tabelle}\")"))?;
        let v = st
            .query_map([], |r| {
                let typ: String = r.get(2)?;
                let pk: i64 = r.get(5)?;
                Ok((r.get(1)?, pk == 1 && typ.eq_ignore_ascii_case("INTEGER")))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::QuellArt;

    fn fehler(db: &Db, teil: &str) -> Option<String> {
        db.wissen_zur_teilenummer_an(teil, Some(0x01)).unwrap().and_then(|w| w.fehler.into_iter().find(|f| f.code == "P0101").map(|f| f.text))
    }

    fn db_in(dir: &Path, name: &str) -> Db {
        Db::oeffnen(&dir.join(name)).unwrap()
    }

    fn katalog(name: &str, zeile: &str, nur_lokal: bool) -> crate::db::textkatalog::Textkatalog {
        crate::db::textkatalog::Textkatalog::aus_text(&format!(
            "[quelle]\nname = \"{name}\"\nversion = \"7\"\nherkunft = \"privat\"\nlizenz = \"proprietär\"\nnur_lokal = {nur_lokal}\n[[quelle_datei]]\ndatei = \"Labels/9Z9-937-081.clb\"\nzeilen = [\"{zeile}\"]\n"
        ))
        .unwrap()
    }

    /// Zwei gleichnamige Quellen (Textkatalog und Datenpaket) in der Sicherung,
    /// hier schon ein Bestand mit einem gleichnamigen Datenpaket anderen Inhalts.
    #[test]
    fn gleichnamige_quellen_gezielt_uebernehmen() {
        let dir = std::env::temp_dir().join(format!("ecuwb-umzug-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let alt = db_in(&dir, "alt.sqlite");
        alt.textkatalog_importieren(&katalog("Werkstatt", "001,1,Feld alt", true)).unwrap();
        let paket = |teil: &str, text: &str| {
            crate::db::paket::Datenpaket::aus_text(
                &format!(
                    "[quelle]\nname = \"Werkstatt\"\nversion = \"2\"\nlizenz = \"CC0-1.0\"\nherkunft = \"eigene Messung\"\n[[hersteller]]\nname = \"Volkswagen\"\n\
                     [[hersteller.steuergeraet]]\nadresse = 0x01\nname = \"Motor\"\nteilenummer = \"{teil}\"\nfehler = [{{ code = \"P0101\", text = \"{text}\" }}]\nanpassung = [{{ kanal = 5, name = \"Leerlauf\" }}]\n"
                ),
                false,
            )
            .unwrap()
        };
        alt.paket_importieren(&paket("9Z9906021A", "Luftmasse Sicherung"), QuellArt::User).unwrap();
        alt.con.execute("UPDATE data_source SET local_only = 1 WHERE import_kind = 'PAKET'", []).unwrap();
        let quellen_alt = alt.quellen().unwrap();
        drop(alt);

        let hier = db_in(&dir, "hier.sqlite");
        hier.paket_importieren(&paket("9Z9906021B", "Luftmasse hier"), QuellArt::User).unwrap();
        let vorher = hier.quellen().unwrap();
        let alt = Db::oeffnen(&dir.join("alt.sqlite")).unwrap();
        let f = hier.fremde_quellen(&alt).unwrap();
        drop(alt);
        let stand = |name_import: Importart| f.iter().find(|x| x.quelle.name == "Werkstatt" && x.quelle.import == name_import).unwrap().clone();
        assert_eq!(stand(Importart::Textkatalog).stand, QuellStand::Neu, "Textkatalog gibt es hier nicht (andere Importart)");
        assert!(matches!(stand(Importart::Paket).stand, QuellStand::Konflikt(ref h) if h.id == vorher.iter().find(|q| q.name == "Werkstatt").unwrap().id));
        assert!(stand(Importart::Textkatalog).text().contains("nur lokal") && stand(Importart::Paket).zustand().contains("Konflikt"));

        // nur den Textkatalog: neu, Herkunft/Lizenz/nur lokal bleiben; das Paket hier bleibt unberührt
        let pfad = dir.join("alt.sqlite");
        let u = hier.quelle_uebernehmen_aus(&pfad, stand(Importart::Textkatalog).quelle.id, false).unwrap();
        assert_eq!((u.name.as_str(), u.eintraege, u.ersetzt.is_none()), ("Werkstatt", 1, true));
        let q = hier.quellen().unwrap();
        let k = q.iter().find(|x| x.id == u.id).unwrap();
        let k_alt = quellen_alt.iter().find(|x| x.import == Importart::Textkatalog).unwrap();
        assert_eq!((k.import, k.nur_lokal, &k.herkunft, &k.lizenz, &k.version, &k.importiert), (Importart::Textkatalog, true, &k_alt.herkunft, &k_alt.lizenz, &k_alt.version, &k_alt.importiert));
        assert!(!k.ist_teilbar(), "Weitergaberegeln gelten weiter");
        assert_eq!(q.len(), vorher.len() + 1);
        assert_eq!(fehler(&hier, "9Z9906021B").as_deref(), Some("Luftmasse hier"));
        // die Labelzeilen sind da und werden gefunden
        assert!(matches!(hier.rohlabels("9Z9937081", &[0x09], None).unwrap(), crate::db::rohlabels::Rohtreffer::Eindeutig { .. }));

        // gleiche Quelle ohne „ersetzen“: Fehler, nichts geändert
        let id_paket = stand(Importart::Paket).quelle.id;
        assert!(hier.quelle_uebernehmen_aus(&pfad, id_paket, false).is_err());
        assert_eq!(hier.quellen().unwrap().len(), vorher.len() + 1);
        assert_eq!(fehler(&hier, "9Z9906021B").as_deref(), Some("Luftmasse hier"));
        // mit „ersetzen“: gleiche Nummer, Inhalt aus der Sicherung, Steuergerät mit neuer Nummer
        let id_hier = vorher.iter().find(|q| q.name == "Werkstatt").unwrap().id;
        let u = hier.quelle_uebernehmen_aus(&pfad, id_paket, true).unwrap();
        assert_eq!((u.id, u.ersetzt.as_ref().map(|e| e.0.as_str())), (id_hier, Some("Werkstatt")));
        assert_eq!(fehler(&hier, "9Z9906021A").as_deref(), Some("Luftmasse Sicherung"));
        let n: i64 = hier.con.query_row("SELECT count(*) FROM ecu WHERE replace(software_number, ' ', '') = '9Z9906021B'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "das ersetzte Steuergerät ist weg");
        let a = hier.anzeigenamen("9Z9906021A", crate::db::anzeigenamen::Geraeteadresse::Diagnose(0x01), &[]).unwrap();
        assert_eq!(a.kanal(5), Some("Leerlauf"));
        assert!(hier.quellen().unwrap().iter().find(|q| q.id == id_hier).unwrap().nur_lokal);
        // danach ist alles „gleich“
        let alt = Db::oeffnen(&pfad).unwrap();
        assert!(hier.fremde_quellen(&alt).unwrap().iter().all(|x| matches!(x.stand, QuellStand::Gleich(_))), "{:?}", hier.fremde_quellen(&alt).unwrap());
        drop(alt);
        let v: i64 = hier.con.query_row("PRAGMA foreign_key_check", [], |_| Ok(1)).unwrap_or(0);
        assert_eq!(v, 0, "keine verwaisten Verweise");
        drop(hier);
        let _ = std::fs::remove_dir_all(dir);
    }

    // --------------------------------------- Task 9: Abnahme gegen die echte Sicherung
    //
    // Läuft nur mit `VAG_WERKBANK_TESTDATEN=<Ordner>` gesetzt; sonst Skip statt
    // Fehlschlag.
    fn testdaten_ordner() -> Option<std::path::PathBuf> {
        let p = std::path::PathBuf::from(std::env::var("VAG_WERKBANK_TESTDATEN").ok()?);
        p.exists().then_some(p)
    }
    // Nimmt den Bindungsnamen als Makroparameter entgegen (statt ihn fest
    // „ordner“ zu nennen): ein in der Vorlage selbst gebundener Bezeichner
    // wäre wegen Makro-Hygiene im Aufrufer nicht sichtbar.
    macro_rules! braucht_testdaten {
        ($ordner:ident) => {
            let Some($ordner) = testdaten_ordner() else {
                eprintln!("VAG_WERKBANK_TESTDATEN nicht gesetzt oder Ordner fehlt — Test übersprungen.");
                return Ok(());
            };
        };
    }

    /// Task 9, Step 3 (Datenbank-Teil): die echte, 1,3 GB große Sicherungs-ZIP
    /// enthält laut `Importprotokoll.csv` im ZIP u. a. „ECUWerkbank
    /// Komplettdaten VAG“ Version 4 (137 Steuergeräte) und „Converter –
    /// Testdaten-Belege und Nachträge“ (ein lokaler Textkatalog mit den
    /// `Katalogbezug/…`-Belegen aus dem RF/FFMUX-Beispiel oben). Beide werden
    /// hier — ohne GUI, direkt über [`Db::fremde_quellen`]/
    /// [`Db::quelle_uebernehmen_aus`] — in eine frische
    /// [`Db::im_speicher`]-Testdatenbank übernommen; danach müssen ein Gerät aus
    /// Version 4 und der zum RF/FFMUX/12-Beispiel passende Beleg aus dem
    /// Converter-Textkatalog sichtbar sein.
    ///
    /// Echter Befund (siehe Task-9-Report): dieselbe Sicherung enthält auch
    /// Version 3 desselben Pakets — aber unter einem beim ursprünglichen Import
    /// automatisch disambiguierten, ABWEICHENDEN Namen („… [ecuwerkbank-komplett]“),
    /// weil Version 4 zuerst unter dem unveränderten Namen importiert wurde.
    /// Version 3 lässt sich trotzdem unabhängig, in eine eigene zweite
    /// Testdatenbank, übernehmen (zweiter Teil dieses Tests). Der eigentlich
    /// von Task 7s `aktuelle_version_vorauswahl` gemeinte Vergleichsfall (zwei
    /// Versionen UNTER DEMSELBEN Namen) wird — weil diese Funktion zur
    /// GUI-Binary gehört und damit für `cargo test --lib` nicht erreichbar ist —
    /// separat in `src/bin/gui/fahrzeuge.rs` mit denselben echten
    /// Versionsangaben ("3"/"4") nachgebildet.
    #[test]
    fn echte_sicherung_v4_und_converter_liefern_sichtbares_geraet_und_beleg() -> anyhow::Result<()> {
        braucht_testdaten!(ordner);
        let zip = ordner.join("ecu-werkbank-sicherung-diagnosequellen.zip");

        let tmp = std::env::temp_dir().join(format!("ecuwb-task9-sicherung-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp)?;
        crate::zip::unzip_to(&zip, &tmp, true)?;
        let kopie = tmp.join("ecu-werkbank-datenbank").join("fahrzeugdaten.sqlite");
        assert!(kopie.is_file(), "Sicherung enthält keine Datenbank-Kopie");

        // ältere Sicherung (echter Befund: Schema-Version 13) auf den aktuellen
        // Stand bringen — wie `datensicherung::quelle_zurueckspielen` es vor dem
        // Übernehmen tut.
        drop(Db::oeffnen(&kopie)?);

        let backup = Db::nur_lesen(&kopie)?;
        let ziel = Db::im_speicher()?;
        let quellen = ziel.fremde_quellen(&backup)?;

        let v4 = quellen.iter().find(|f| f.quelle.name == "ECUWerkbank Komplettdaten VAG" && f.quelle.version == "4").expect("Version 4 nicht in der echten Sicherung gefunden").clone();
        let converter = quellen.iter().find(|f| f.quelle.name.starts_with("Converter")).expect("Converter-Quelle nicht in der echten Sicherung gefunden").clone();
        let v3 = quellen.iter().find(|f| f.quelle.version == "3" && f.quelle.name.contains("ECUWerkbank Komplettdaten VAG")).expect("Version 3 nicht in der echten Sicherung gefunden").clone();
        assert_ne!(v3.quelle.name, v4.quelle.name, "echter Befund: abweichender Name durch Disambiguierung beim ursprünglichen Import (siehe Doc-Kommentar oben)");

        drop(backup); // eigene Verbindung vor dem ATTACH in quelle_uebernehmen_aus schließen

        let u_v4 = ziel.quelle_uebernehmen_aus(&kopie, v4.quelle.id, false)?;
        let u_conv = ziel.quelle_uebernehmen_aus(&kopie, converter.quelle.id, false)?;

        // ein Gerät aus Version 4 (echte Softwarenummer aus der Sicherung)
        let geraete: i64 = ziel.con.query_row("SELECT COUNT(*) FROM ecu WHERE software_number = '04E906027HF' AND source_id = ?1", params![u_v4.id], |r| r.get(0))?;
        assert_eq!(geraete, 1, "Motorsteuergerät 04E906027HF aus Version 4 fehlt nach der Übernahme");

        // ein Beleg aus dem Converter-Textkatalog — derselbe Katalogbezug wie im
        // RF/FFMUX/5-Beispiel (siehe asam_katalog::tests::echte_katalogdatei_rf_ffmux_5_und_ttext_beispiele)
        let (treffer, _) = ziel.katalog_suchen("Katalogbezug/RF/FFMUX/12", crate::db::textkatalog::Suchfeld::Kennung, 5)?;
        assert_eq!(treffer.len(), 1, "{treffer:?}");
        assert!(treffer[0].text.contains("TTText-DRV") && treffer[0].text.contains("20813 von 20813"), "{}", treffer[0].text);
        assert_eq!(treffer[0].quelle, converter.quelle.name);
        let _ = u_conv;

        // Version 3 separat, unabhängig von Version 4, in eine frische zweite
        // Testdatenbank übernehmen.
        let ziel2 = Db::im_speicher()?;
        let u_v3 = ziel2.quelle_uebernehmen_aus(&kopie, v3.quelle.id, false)?;
        assert_eq!(u_v3.name, v3.quelle.name);
        let v3_version: String = ziel2.con.query_row("SELECT version FROM data_source WHERE id = ?1", params![u_v3.id], |r| r.get(0))?;
        assert_eq!(v3_version, "3");

        let _ = std::fs::remove_dir_all(&tmp);
        Ok(())
    }
}
