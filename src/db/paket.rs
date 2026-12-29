//! Datenpaket: gemeinsames Austauschformat der Fahrzeug-Datenbank (TOML oder
//! JSON). Dient für Community-Daten im Repo, eigene Sammlungen und den Export.
//!
//! ```toml
//! [quelle]
//! name = "VW Adressliste"
//! version = "1"
//! lizenz = "CC0-1.0"
//! herkunft = "eigene Bezeichnungen"
//!
//! [[hersteller]]
//! name = "Volkswagen"
//! wmi = ["WVW", "WV1"]
//!
//! [[hersteller.steuergeraet]]
//! adresse = 0x09
//! name = "Bordnetz"
//! fehler = [{ code = "B1234", text = "…" }]
//! dids = [{ did = 0x1240, name = "Schalter", texte = [{ wert = 0, text = "aus" }, { wert = 1, text = "ein" }] }]
//!
//! [[fehlerart]]
//! protokoll = "TP20"    # TP20 | UDS | KW1281
//! nr = 14
//! text = "Bauteil defekt"
//! ```
//!
//! Vollständiges Beispiel: `beispiele/datenpaket-alles.toml`.
//!
//! Export nimmt nur Quellen, die [`super::darf_weitergeben`] erlaubt.

use super::diagnosedaten::{self, DiagnoseReferenz, Fehlerkombination};
use super::{Db, ImportErgebnis, QuellArt};
use anyhow::{bail, Context, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Datenpaket {
    pub quelle: PaketQuelle,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hersteller: Vec<PaketHersteller>,
    /// Fehlertexte ohne festes Steuergerät (z. B. genormte P-Codes)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fehler: Vec<PaketFehler>,
    /// Fehlerarten („defekt“, „Kurzschluss nach Plus“ …) je Protokoll
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fehlerart: Vec<PaketFehlerart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fehleralternative: Vec<PaketFehler>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fehlerkombination: Vec<Fehlerkombination>,
}

/// Eine Fehlerart. `protokoll`: TP20 (Nummer 0–15 aus dem Statusbyte),
/// UDS (3. Byte des Fehlers) oder KW1281 (alte K-Line-Steuergeräte).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PaketFehlerart {
    pub protokoll: String,
    pub nr: u16,
    pub text: String,
}

/// Sollwerte und Stellfunktionen eines Steuergeräts schreiben (Import und Editor).
pub(crate) fn zusatz_eintragen(con: &rusqlite::Connection, ecu: i64, s: &PaketSteuergeraet, quelle: i64) -> Result<()> {
    diagnosedaten::ecu_eintragen(con, ecu, &s.diagnosereferenz)?;
    match &s.service {
        Some(c) if !c.werte.is_empty() => {
            con.execute(
                "INSERT INTO ecu_service_config (ecu_id, content) VALUES (?1, ?2)
                 ON CONFLICT (ecu_id) DO UPDATE SET content = excluded.content",
                params![ecu, serde_json::to_string(c)?],
            )?;
        }
        _ => {
            con.execute("DELETE FROM ecu_service_config WHERE ecu_id = ?1", [ecu])?;
        }
    }
    for w in &s.sollwert {
        con.execute(
            "INSERT INTO sollwert (ecu_id, quelle, kennung, feld, min, max, name, source_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![ecu, w.quelle.trim().to_ascii_lowercase(), w.id, w.feld, w.min, w.max, w.name, quelle],
        )?;
    }
    for f in &s.stellfunktion {
        con.execute("INSERT INTO stellfunktion (ecu_id, inhalt, source_id) VALUES (?1, ?2, ?3)", params![ecu, toml::to_string(f)?, quelle])?;
    }
    // Wertetexte: bei gleichem Rohwert gilt der spätere Eintrag
    for d in &s.dids {
        for w in d.texte.iter().filter(|w| !w.text.trim().is_empty()) {
            let Ok(roh) = i64::try_from(w.wert) else {
                bail!(crate::tr!("{s}, Kennung {d}: Rohwert {w} ist zu groß für einen Wertetext", s = &s.name, d = format!("{:04X}", d.did), w = w.wert));
            };
            con.execute(
                "INSERT OR REPLACE INTO did_value_text (ecu_id, did, raw, text, source_id) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![ecu, d.did, roh, w.text.trim(), quelle],
            )?;
        }
    }
    Ok(())
}

/// Wertetexte eines Steuergeräts: DID → (Rohwert, Text), nach Rohwert sortiert.
pub(crate) fn werttexte_laden(con: &rusqlite::Connection, ecu: i64) -> Result<HashMap<u16, Vec<PaketWerttext>>> {
    let mut st = con.prepare("SELECT did, raw, text FROM did_value_text WHERE ecu_id = ?1 ORDER BY did, raw")?;
    let mut out: HashMap<u16, Vec<PaketWerttext>> = HashMap::new();
    for z in st.query_map(params![ecu], |r| Ok((r.get::<_, u16>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))? {
        let (did, roh, text) = z?;
        // negativ kann nur eine von Hand geänderte Datenbank sein: überspringen
        if let Ok(wert) = u64::try_from(roh) {
            out.entry(did).or_default().push(PaketWerttext { wert, text });
        }
    }
    Ok(out)
}

/// Service-Einstellungen eines Steuergeräts (Kombi), falls hinterlegt.
pub(crate) fn service_laden(con: &rusqlite::Connection, ecu: i64) -> Result<Option<crate::service::Config>> {
    use rusqlite::OptionalExtension;
    let text: Option<String> = con.query_row("SELECT content FROM ecu_service_config WHERE ecu_id = ?1", [ecu], |r| r.get(0)).optional()?;
    Ok(match text {
        Some(t) => Some(serde_json::from_str(&t)?),
        None => None,
    })
}

/// Sollwerte und Stellfunktionen eines Steuergeräts lesen.
pub(crate) fn zusatz_laden(con: &rusqlite::Connection, ecu: i64, s: &mut PaketSteuergeraet) -> Result<()> {
    s.diagnosereferenz = diagnosedaten::ecu_laden(con, ecu)?;
    s.service = service_laden(con, ecu)?;
    let mut st = con.prepare("SELECT quelle, kennung, feld, min, max, name FROM sollwert WHERE ecu_id = ?1 ORDER BY id")?;
    s.sollwert = st
        .query_map(params![ecu], |r| Ok(crate::labels::Sollwert { quelle: r.get(0)?, id: r.get(1)?, feld: r.get(2)?, min: r.get(3)?, max: r.get(4)?, name: r.get(5)? }))?
        .collect::<rusqlite::Result<_>>()?;
    let mut st = con.prepare("SELECT inhalt FROM stellfunktion WHERE ecu_id = ?1 ORDER BY id")?;
    let texte: Vec<String> = st.query_map(params![ecu], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    s.stellfunktion = texte.iter().filter_map(|t| toml::from_str(t).ok()).collect();
    s.codier_kennung = con.query_row("SELECT coding_did FROM ecu WHERE id = ?1", params![ecu], |r| r.get(0))?;
    // Wertetexte an die erste DID mit dieser Nummer
    let mut texte = werttexte_laden(con, ecu)?;
    for d in s.dids.iter_mut() {
        if let Some(w) = texte.remove(&d.did) {
            d.texte = w;
        }
    }
    Ok(())
}

/// Erlaubte Protokolle für Fehlerarten.
pub const FEHLERART_PROTOKOLLE: &[&str] = &["TP20", "UDS", "KW1281"];

fn fehlerart_pruefen(f: &PaketFehlerart) -> Result<String> {
    let p = f.protokoll.trim().to_ascii_uppercase();
    if !FEHLERART_PROTOKOLLE.contains(&p.as_str()) {
        bail!(crate::tr!("Fehlerart {a}: Protokoll „{b}“ unbekannt (erlaubt: TP20, UDS, KW1281)", a = f.nr, b = f.protokoll));
    }
    if p == "TP20" && f.nr > 15 {
        bail!(crate::tr!("Fehlerart {a}: bei TP20 gibt es nur die Nummern 0 bis 15", a = f.nr));
    }
    if p == "UDS" && f.nr > 255 {
        bail!(crate::tr!("Fehlerart {a}: bei UDS gibt es nur die Nummern 0 bis 255", a = f.nr));
    }
    Ok(p)
}

/// Fehlerart in die Datenbank schreiben (prüft Protokoll und Nummer).
pub(crate) fn fehlerart_eintragen(con: &rusqlite::Connection, f: &PaketFehlerart, quelle: i64) -> Result<()> {
    let p = fehlerart_pruefen(f)?;
    con.execute("INSERT INTO fault_type (protocol, nr, text, source_id) VALUES (?1, ?2, ?3, ?4)", params![p, f.nr, f.text.trim(), quelle])?;
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PaketQuelle {
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub lizenz: String,
    #[serde(default)]
    pub herkunft: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nur_lokal: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PaketHersteller {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wmi: Vec<String>,
    #[serde(default, rename = "steuergeraet", skip_serializing_if = "Vec::is_empty")]
    pub steuergeraete: Vec<PaketSteuergeraet>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PaketSteuergeraet {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adresse: Option<u16>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gruppe: String,
    /// UDS | TP20 | KWP1281 | OBD
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub protokoll: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tx: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rx: Option<u16>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub teilenummer: String,
    /// Kennung, unter der die Codierung steht (ohne Angabe 0x0600)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codier_kennung: Option<u16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fehler: Vec<PaketFehler>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dids: Vec<PaketDid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub codierung: Vec<PaketCodierung>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anpassung: Vec<PaketAnpassung>,
    /// Sollwerte für die Ampel bei Messwerten (quelle = kwp | uds | obd)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sollwert: Vec<crate::labels::Sollwert>,
    /// Stellfunktionen (Steuergerät stellt einen Wert selbst ein)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stellfunktion: Vec<crate::control::Stellfunktion>,
    #[serde(default, skip_serializing_if = "DiagnoseReferenz::ist_leer")]
    pub diagnosereferenz: DiagnoseReferenz,
    /// Service-Rückstellung (nur beim Kombi): Kennungen und Rückstellwerte
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<crate::service::Config>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PaketFehler {
    pub code: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PaketDid {
    pub did: u16,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub einheit: String,
    #[serde(default = "eins")]
    pub faktor: f64,
    #[serde(default)]
    pub offset: f64,
    /// Wertetexte: Rohwert → Text („0 = aus“), z. B. aus einer ODX-Texttabelle
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texte: Vec<PaketWerttext>,
}

/// Text zu einem Rohwert einer DID.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PaketWerttext {
    pub wert: u64,
    pub text: String,
}

fn eins() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PaketCodierung {
    pub byte: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit: Option<u8>,
    pub name: String,
    /// "Byte.Bit", die mit an sein müssen
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub benoetigt: Vec<String>,
    /// "Byte.Bit", die nicht gleichzeitig an sein dürfen
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schliesst_aus: Vec<String>,
}

fn liste(s: String) -> Vec<String> {
    s.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PaketAnpassung {
    pub kanal: u16,
    pub name: String,
}

impl Datenpaket {
    /// Aus TOML oder JSON lesen (nach der Dateiendung, sonst nach dem Inhalt).
    pub fn lesen(pfad: &Path) -> Result<Datenpaket> {
        let text = std::fs::read_to_string(pfad).with_context(|| crate::tr!("{a} lesen", a = pfad.display()))?;
        let json = pfad.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) || text.trim_start().starts_with('{');
        Self::aus_text(&text, json).with_context(|| crate::tr!("{a} ist kein gültiges Datenpaket", a = pfad.display()))
    }

    pub fn aus_text(text: &str, json: bool) -> Result<Datenpaket> {
        let p: Datenpaket = if json { serde_json::from_str(text)? } else { toml::from_str(text)? };
        if p.quelle.name.trim().is_empty() {
            bail!(crate::tr!("[quelle] name fehlt"));
        }
        Ok(p)
    }

    /// Als TOML oder JSON schreiben (nach der Endung).
    pub fn schreiben(&self, pfad: &Path) -> Result<()> {
        let text = if pfad.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) { serde_json::to_string_pretty(self)? } else { toml::to_string(self)? };
        std::fs::write(pfad, text).with_context(|| crate::tr!("{a} schreiben", a = pfad.display()))
    }
}

impl Db {
    /// Datenpaket als eigene Quelle übernehmen. Eine frühere Quelle mit
    /// gleichem Namen und gleicher Art wird ersetzt (Update).
    pub fn paket_importieren(&self, p: &Datenpaket, art: QuellArt) -> Result<ImportErgebnis> {
        if matches!(art, QuellArt::Odx | QuellArt::Pdx | QuellArt::Dbc) {
            bail!(crate::tr!("Datenpakete sind COMMUNITY, USER oder MANUAL"));
        }
        self.paket_importieren_lokal(p, art)
    }

    /// Wie [`Db::paket_importieren`], erlaubt auch ODX/PDX (aus [`super::odx::lesen`]).
    pub fn paket_importieren_lokal(&self, p: &Datenpaket, art: QuellArt) -> Result<ImportErgebnis> {
        if art == QuellArt::Dbc {
            bail!(crate::tr!("DBC über db dbc übernehmen"));
        }
        let tx = self.con.unchecked_transaction()?;
        let q = self.quelle_fuer_import(art, super::Importart::Paket, &p.quelle.name, &p.quelle.version, &p.quelle.lizenz, &p.quelle.herkunft)?;
        if p.quelle.nur_lokal {
            tx.execute("UPDATE data_source SET local_only = 1 WHERE id = ?1", [q])?;
        }
        diagnosedaten::fehler_eintragen(&tx, q, &p.fehleralternative, &p.fehlerkombination)?;
        let mut erg = ImportErgebnis {
            quelle_id: q,
            fehleralternativen: p.fehleralternative.len(),
            fehlerkombinationen: p.fehlerkombination.len(),
            ..Default::default()
        };
        for f in &p.fehler {
            tx.execute("INSERT INTO dtc (dtc_code, title, source_id) VALUES (?1, ?2, ?3)", params![norm_code(&f.code), f.text, q])?;
            erg.fehler += 1;
        }
        for f in &p.fehlerart {
            fehlerart_eintragen(&tx, f, q)?;
            erg.fehlerarten += 1;
        }
        for h in &p.hersteller {
            let wmi: Vec<&str> = h.wmi.iter().map(String::as_str).collect();
            let hid = self.hersteller(&h.name, &wmi, Some(q))?;
            for s in &h.steuergeraete {
                tx.execute(
                    "INSERT INTO ecu (manufacturer_id, ecu_name, ecu_family, software_number, protocol, diagnostic_address, can_tx, can_rx, coding_did, source_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![hid, s.name, s.gruppe, s.teilenummer, s.protokoll, s.adresse, s.tx, s.rx, s.codier_kennung, q],
                )?;
                let ecu = tx.last_insert_rowid();
                erg.steuergeraete += 1;
                for f in &s.fehler {
                    tx.execute("INSERT INTO dtc (ecu_id, dtc_code, title, source_id) VALUES (?1, ?2, ?3, ?4)", params![ecu, norm_code(&f.code), f.text, q])?;
                    erg.fehler += 1;
                }
                for d in &s.dids {
                    tx.execute(
                        "INSERT INTO did (ecu_id, did, name, unit, factor, \"offset\", source_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![ecu, d.did, d.name, d.einheit, d.faktor, d.offset, q],
                    )?;
                    erg.messwerte += 1;
                }
                for c in &s.codierung {
                    tx.execute(
                        "INSERT INTO coding_item (ecu_id, byte_index, bit_index, label, requires, excludes, source_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![ecu, c.byte, c.bit, c.name, c.benoetigt.join(","), c.schliesst_aus.join(","), q],
                    )?;
                    erg.codierung += 1;
                }
                // „Kanal 4“ & Co. sagen nichts — nicht übernehmen
                for a in s.anpassung.iter().filter(|a| !super::teile::ist_platzhalter(&a.name)) {
                    tx.execute("INSERT INTO adaptation (ecu_id, channel, name, source_id) VALUES (?1, ?2, ?3, ?4)", params![ecu, a.kanal, a.name, q])?;
                    erg.anpassung += 1;
                }
                zusatz_eintragen(&tx, ecu, s, q)?;
                erg.diagnosereferenzen += s.diagnosereferenz.anzahl();
            }
        }
        tx.commit()?;
        Ok(erg)
    }

    /// CSV mit Fehlertexten (`code;text`) und/oder DIDs (`did;name;einheit;faktor;offset`)
    /// als Quelle „USER“ übernehmen. Trennzeichen `;` oder `,`; Kopfzeilen dürfen
    /// mitten in der Datei stehen und schalten zwischen Fehlern und DIDs um.
    pub fn csv_importieren(&self, pfad: &Path, lizenz: &str) -> Result<ImportErgebnis> {
        let roh = std::fs::read(pfad).with_context(|| crate::tr!("{a} lesen", a = pfad.display()))?;
        // UTF-8, sonst Windows-1252/Latin-1 (so schreiben viele Werkstattprogramme)
        let text = String::from_utf8(roh.clone()).unwrap_or_else(|_| roh.iter().map(|&b| b as char).collect());
        let name = pfad.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.csv_text_importieren(&text, &name, lizenz)
    }

    pub fn csv_text_importieren(&self, text: &str, name: &str, lizenz: &str) -> Result<ImportErgebnis> {
        // Exporte eines Werkstattprogramms erkennen und erklären statt falsch einzulesen
        let kopf = text.lines().map(str::trim).find(|z| !z.is_empty() && !z.starts_with(';') && !z.starts_with('#')).unwrap_or("");
        if kopf.starts_with("Block,") {
            bail!(crate::tr!("Das ist ein Export der Messwertblöcke eines Werkstattprogramms. Daraus lassen sich Texte für Messwerte lernen: ecu-werkbank wertetexte-lernen --blockmap {a} --address <Steuergerät>", a = name));
        }
        if kopf.starts_with("Kanal,") {
            bail!(crate::tr!("Das ist ein Export der Anpassungskanäle eines Werkstattprogramms. Er enthält nur Kanalnummern und die Werte deines Autos, keine Namen — zum Vergleichen, nicht zum Übernehmen."));
        }
        // Trennzeichen nach der ersten echten Zeile (Kommentarzeilen mit ; zählen nicht)
        let trenner = if kopf.contains(';') { ';' } else { ',' };
        let zeilen: Vec<(usize, Vec<String>)> = text
            .lines()
            .enumerate()
            .filter(|(_, z)| !z.trim().is_empty() && !z.trim_start().starts_with('#') && !z.trim_start().starts_with(';'))
            .map(|(n, z)| (n + 1, z.split(trenner).map(|f| f.trim().trim_matches('"').to_string()).collect()))
            .collect();
        if zeilen.is_empty() {
            bail!(crate::tr!("CSV ist leer"));
        }
        // Fehlertexte und Messwerte dürfen gemischt in einer Datei stehen.
        // Eine Kopfzeile (`code;text` bzw. `did;name;…`) legt fest, was danach
        // kommt; ohne Kopfzeile wird jede Zeile einzeln erkannt.
        #[derive(Clone, Copy, PartialEq)]
        enum Abschnitt {
            Offen,
            Fehler,
            Did,
            Fehlerart,
        }
        let mut abschnitt = Abschnitt::Offen;
        let tx = self.con.unchecked_transaction()?;
        let q = self.quelle_anlegen(QuellArt::User, name, "", lizenz, name)?;
        let mut erg = ImportErgebnis { quelle_id: q, ..Default::default() };
        for (nr, z) in &zeilen {
            let feld = |n: usize| z.get(n).map(String::as_str).unwrap_or("");
            match feld(0).to_ascii_lowercase().as_str() {
                "code" | "fehler" => {
                    abschnitt = Abschnitt::Fehler;
                    continue;
                }
                "did" | "messwert" => {
                    abschnitt = Abschnitt::Did;
                    continue;
                }
                "fehlerart" => {
                    abschnitt = Abschnitt::Fehlerart;
                    continue;
                }
                _ => {}
            }
            if abschnitt == Abschnitt::Fehlerart {
                // nr;text;protokoll (Protokoll weggelassen = TP20)
                let art = parse_zahl(feld(0)).with_context(|| crate::tr!("Zeile {a}: Nummer der Fehlerart", a = nr))?;
                let protokoll = if feld(2).is_empty() { "TP20" } else { feld(2) };
                let f = PaketFehlerart { protokoll: protokoll.into(), nr: art, text: feld(1).into() };
                fehlerart_eintragen(&tx, &f, q).with_context(|| crate::tr!("Zeile {a}", a = nr))?;
                erg.fehlerarten += 1;
                continue;
            }
            let ist_did = match abschnitt {
                Abschnitt::Fehler | Abschnitt::Fehlerart => false,
                Abschnitt::Did => true,
                // 0x… ist immer eine DID; eine reine Zahl mit 3 und mehr Spalten auch.
                // Sonst Fehlercode (P0420, 00532 …).
                Abschnitt::Offen => {
                    let f0 = feld(0);
                    f0.to_ascii_lowercase().starts_with("0x") || (z.iter().filter(|f| !f.is_empty()).count() >= 3 && parse_zahl(f0).is_ok())
                }
            };
            if ist_did {
                let did = parse_zahl(feld(0)).with_context(|| crate::tr!("Zeile {a}: DID", a = nr))?;
                let zahl = |n: usize, std: f64| feld(n).replace(',', ".").parse().unwrap_or(std);
                tx.execute(
                    "INSERT INTO did (did, name, unit, factor, \"offset\", source_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![did, feld(1), feld(2), zahl(3, 1.0), zahl(4, 0.0), q],
                )?;
                erg.messwerte += 1;
            } else {
                if feld(0).is_empty() || feld(1).is_empty() {
                    continue;
                }
                tx.execute("INSERT INTO dtc (dtc_code, title, source_id) VALUES (?1, ?2, ?3)", params![norm_code(feld(0)), feld(1), q])?;
                erg.fehler += 1;
            }
        }
        tx.commit()?;
        Ok(erg)
    }

    /// Alle weitergebbaren Daten als Datenpaket (für Beiträge zur Community).
    /// ODX/PDX und Quellen ohne Lizenz bleiben draußen.
    pub fn paket_exportieren(&self, name: &str, lizenz: &str) -> Result<(Datenpaket, Vec<String>)> {
        let mut weggelassen = Vec::new();
        let mut erlaubt = Vec::new();
        for q in self.quellen()? {
            if q.ist_teilbar() {
                erlaubt.push(q.id);
            } else {
                weggelassen.push(format!("{} „{}“", q.art.text(), q.name));
            }
        }
        let mut p = Datenpaket { quelle: PaketQuelle { name: name.into(), version: String::new(), lizenz: lizenz.into(), herkunft: crate::tr!("Export aus ECUWerkbank"), nur_lokal: false }, ..Default::default() };
        let mut hst = self.con.prepare("SELECT id, name, vin_wmi FROM manufacturer ORDER BY name")?;
        let hersteller: Vec<(i64, String, String)> = hst.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut est = self.con.prepare(
            "SELECT id, ecu_name, ecu_family, protocol, diagnostic_address, can_tx, can_rx, software_number, source_id FROM ecu WHERE manufacturer_id = ?1 ORDER BY diagnostic_address, id",
        )?;
        for (hid, hname, wmi) in hersteller {
            let mut h = PaketHersteller { name: hname, wmi: wmi.split(',').filter(|w| !w.is_empty()).map(str::to_string).collect(), steuergeraete: Vec::new() };
            let ecus: Vec<(i64, PaketSteuergeraet, i64)> = est
                .query_map(params![hid], |r| {
                    Ok((
                        r.get(0)?,
                        PaketSteuergeraet { name: r.get(1)?, gruppe: r.get(2)?, protokoll: r.get(3)?, adresse: r.get(4)?, tx: r.get(5)?, rx: r.get(6)?, teilenummer: r.get(7)?, ..Default::default() },
                        r.get(8)?,
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            for (eid, mut s, q) in ecus {
                if !erlaubt.contains(&q) {
                    continue;
                }
                s.fehler = self.kinder(eid, "SELECT dtc_code, title FROM dtc WHERE ecu_id = ?1 ORDER BY id", |r| Ok(PaketFehler { code: r.get(0)?, text: r.get(1)? }))?;
                s.dids = self.kinder(eid, "SELECT did, name, unit, factor, \"offset\" FROM did WHERE ecu_id = ?1 ORDER BY did", |r| {
                    Ok(PaketDid { did: r.get(0)?, name: r.get(1)?, einheit: r.get(2)?, faktor: r.get(3)?, offset: r.get(4)?, texte: Vec::new() })
                })?;
                s.codierung = self.kinder(eid, "SELECT byte_index, bit_index, label, requires, excludes FROM coding_item WHERE ecu_id = ?1 ORDER BY byte_index, bit_index", |r| {
                    Ok(PaketCodierung { byte: r.get(0)?, bit: r.get(1)?, name: r.get(2)?, benoetigt: liste(r.get(3)?), schliesst_aus: liste(r.get(4)?) })
                })?;
                s.anpassung = self.kinder(eid, "SELECT channel, name FROM adaptation WHERE ecu_id = ?1 ORDER BY channel", |r| Ok(PaketAnpassung { kanal: r.get(0)?, name: r.get(1)? }))?;
                zusatz_laden(&self.con, eid, &mut s)?;
                h.steuergeraete.push(s);
            }
            if !h.steuergeraete.is_empty() {
                p.hersteller.push(h);
            }
        }
        let mut fst = self.con.prepare("SELECT dtc_code, title, source_id FROM dtc WHERE ecu_id IS NULL ORDER BY dtc_code")?;
        for r in fst.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))? {
            let (code, text, q) = r?;
            if erlaubt.contains(&q) {
                p.fehler.push(PaketFehler { code, text });
            }
        }
        let mut fa = self.con.prepare("SELECT protocol, nr, text, source_id FROM fault_type ORDER BY protocol, nr, id")?;
        for r in fa.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u16>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?)))? {
            let (protokoll, nr, text, q) = r?;
            if erlaubt.contains(&q) {
                p.fehlerart.push(PaketFehlerart { protokoll, nr, text });
            }
        }
        for quell_id in erlaubt {
            let (mut alternativ, mut kombinationen) = self.diagnose_fehlertabellen(quell_id)?;
            p.fehleralternative.append(&mut alternativ);
            p.fehlerkombination.append(&mut kombinationen);
        }
        p.fehleralternative.sort_by(|a, b| (&a.code, &a.text).cmp(&(&b.code, &b.text)));
        p.fehleralternative.dedup();
        p.fehlerkombination.sort_by_key(|a| (a.code.clone(), a.fehlerart, std::cmp::Reverse(a.gruppen)));
        p.fehlerkombination.dedup_by(|a, b| a.code == b.code && a.fehlerart == b.fehlerart);
        Ok((p, weggelassen))
    }

    fn kinder<T>(&self, ecu: i64, sql: &str, f: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>) -> Result<Vec<T>> {
        let mut st = self.con.prepare(sql)?;
        let v = st.query_map(params![ecu], f)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    /// Mitgelieferte Community-Daten (im Programm eingebaut, aus `daten/community/`)
    /// übernehmen bzw. auf den Stand dieses Programms bringen.
    pub fn community_uebernehmen(&self) -> Result<Vec<(String, ImportErgebnis)>> {
        let mut out = Vec::new();
        for (datei, text) in COMMUNITY {
            let p = Datenpaket::aus_text(text, datei.ends_with(".json")).with_context(|| crate::tr!("Community-Datei {a}", a = datei))?;
            let e = self.paket_importieren(&p, QuellArt::Community)?;
            out.push((p.quelle.name, e));
        }
        Ok(out)
    }
}

/// Community-Daten, die mit dem Programm ausgeliefert werden (offen lizenziert).
pub const COMMUNITY: &[(&str, &str)] = &[
    ("audi/a6-c7.toml", include_str!("../../daten/community/audi/a6-c7.toml")),
    ("vw/adressliste.toml", include_str!("../../daten/community/vw/adressliste.toml")),
    ("vw/kombi-service.toml", include_str!("../../daten/community/vw/kombi-service.toml")),
];

fn norm_code(c: &str) -> String {
    c.trim().to_ascii_uppercase()
}

fn parse_zahl(s: &str) -> Result<u16> {
    let s = s.trim();
    Ok(match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u16::from_str_radix(h, 16)?,
        None => s.parse()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beispiel() -> Datenpaket {
        Datenpaket::aus_text(
            r#"
fehler = [{ code = "p0301", text = "Zylinder 1 Zündaussetzer" }]

[quelle]
name = "Test"
version = "1"
lizenz = "CC0-1.0"

[[hersteller]]
name = "Volkswagen"
wmi = ["WVW"]

[[hersteller.steuergeraet]]
adresse = 0x09
name = "Bordnetz"
protokoll = "TP20"
fehler = [{ code = "01314", text = "Motorsteuergerät" }]
codierung = [{ byte = 0, bit = 1, name = "Tagfahrlicht", schliesst_aus = ["0.2"] }]
anpassung = [{ kanal = 23, name = "Komfortblinken" }]
dids = [{ did = 0xF40C, name = "Drehzahl", einheit = "U/min", faktor = 0.25 }]
"#,
            false,
        )
        .unwrap()
    }

    #[test]
    fn paket_import_ersetzt_gleiche_quelle() {
        let db = Db::im_speicher().unwrap();
        let e = db.paket_importieren(&beispiel(), QuellArt::Community).unwrap();
        assert_eq!((e.steuergeraete, e.fehler, e.codierung, e.anpassung, e.messwerte), (1, 2, 1, 1, 1));
        db.paket_importieren(&beispiel(), QuellArt::Community).unwrap();
        assert_eq!(db.quellen().unwrap().len(), 1, "Update ersetzt die alte Fassung");
        assert_eq!(db.fehlertext("P0301").unwrap().as_deref(), Some("Zylinder 1 Zündaussetzer"));
        let vw = db.hersteller_zur_vin("WVWZZZ1KZAM000017").unwrap().unwrap().0;
        assert_eq!(db.steuergeraet_name(vw, 9).unwrap().as_deref(), Some("Bordnetz"));
        assert!(db.paket_importieren(&beispiel(), QuellArt::Odx).is_err());
    }

    #[test]
    fn wertetexte_rundlauf() {
        let text = r#"
[quelle]
name = "Wertetexte-Probe"
lizenz = "CC0-1.0"
[[hersteller]]
name = "Volkswagen"
wmi = ["WVW"]
[[hersteller.steuergeraet]]
adresse = 0x09
name = "Bordnetz"
teilenummer = "9Z9937087"
dids = [
  { did = 0x1001, name = "Schalter", texte = [{ wert = 0, text = "aus" }, { wert = 1, text = "ein" }, { wert = 1, text = "an" }] },
  { did = 0x1002, name = "Spannung", einheit = "V", faktor = 0.1 },
]
"#;
        let paket = Datenpaket::aus_text(text, false).unwrap();
        let db = Db::im_speicher().unwrap();
        db.paket_importieren(&paket, QuellArt::Community).unwrap();
        // Anzeige: Text statt Zahl, sonst wie bisher; bei gleichem Rohwert gilt der spätere Eintrag
        let mut l = crate::labels::LabelDb::default();
        l.db_dids_setzen(db.alle_dids().unwrap());
        assert_eq!(crate::format_value(&l, 0x1001, &[0x00]), "Schalter (DID 0x1001): aus");
        assert_eq!(crate::format_value(&l, 0x1001, &[0x01]), "Schalter (DID 0x1001): an");
        assert_eq!(crate::format_value(&l, 0x1001, &[0x07]), "Schalter (DID 0x1001): 7.00");
        assert_eq!(crate::format_value(&l, 0x1002, &[0x7B]), "Spannung (DID 0x1002): 12.30 V");
        // Export behält die Texte
        let (p, _) = db.paket_exportieren("Export", "CC0-1.0").unwrap();
        let sg = &p.hersteller[0].steuergeraete[0];
        let w: Vec<(u64, &str)> = sg.dids.iter().find(|d| d.did == 0x1001).unwrap().texte.iter().map(|w| (w.wert, w.text.as_str())).collect();
        assert_eq!(w, [(0, "aus"), (1, "an")]);
        assert!(toml::to_string(&p).unwrap().contains("texte"));
        // Editor: laden und speichern ändert nichts, Entfernen einer DID nimmt ihre Texte mit
        let ecu: i64 = db.con.query_row("SELECT id FROM ecu WHERE diagnostic_address = 9", [], |r| r.get(0)).unwrap();
        let (_, mut s) = db.sg_laden(ecu).unwrap();
        db.sg_speichern(ecu, &s).unwrap();
        assert_eq!(db.sg_laden(ecu).unwrap().1, s);
        s.dids.retain(|d| d.did != 0x1001);
        db.sg_speichern(ecu, &s).unwrap();
        let n: i64 = db.con.query_row("SELECT COUNT(*) FROM did_value_text", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
        // Quelle entfernen räumt die Texte mit ab
        db.paket_importieren(&paket, QuellArt::Community).unwrap();
        let q = db.quellen().unwrap()[0].id;
        db.quelle_entfernen(q).unwrap();
        let n: i64 = db.con.query_row("SELECT COUNT(*) FROM did_value_text", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
        // unbekanntes Feld im Wertetext: abgelehnt
        assert!(Datenpaket::aus_text(&text.replace("text = \"aus\"", "text = \"aus\", farbe = 1"), false).is_err());
    }

    /// Rohwerte außerhalb des Bereichs der Datenbank: beim Import abgelehnt (nicht gekappt),
    /// beim Laden übersprungen (nicht zu 0 gemacht).
    #[test]
    fn wertetexte_ausserhalb_des_bereichs() {
        let paket = |wert: &str| {
            Datenpaket::aus_text(
                &format!("[quelle]\nname = \"W\"\n[[hersteller]]\nname = \"VW\"\n[[hersteller.steuergeraet]]\nadresse = 9\nname = \"B\"\ndids = [{{ did = 1, name = \"S\", texte = [{{ wert = {wert}, text = \"x\" }}] }}]\n"),
                false,
            )
            .unwrap()
        };
        let db = Db::im_speicher().unwrap();
        // TOML kennt keine Zahlen über i64; aus JSON kann so ein Wert kommen
        let mut gross = paket("0");
        gross.hersteller[0].steuergeraete[0].dids[0].texte[0].wert = u64::MAX;
        let e = db.paket_importieren(&gross, QuellArt::User);
        assert!(e.is_err(), "zu großer Rohwert");
        assert!(format!("{:#}", e.unwrap_err()).contains("18446744073709551615"));
        db.paket_importieren(&paket("0"), QuellArt::User).unwrap();
        db.con.execute("UPDATE did_value_text SET raw = -1", []).unwrap();
        let d = db.alle_dids().unwrap();
        assert!(d[0].texte.is_empty(), "negativer Rohwert wird nicht zu 0: {:?}", d[0].texte);
        let ecu: i64 = db.con.query_row("SELECT id FROM ecu", [], |r| r.get(0)).unwrap();
        assert!(werttexte_laden(&db.con, ecu).unwrap().is_empty());
    }

    #[test]
    fn export_laesst_odx_und_lizenzlose_weg_und_rundreise() {
        let db = Db::im_speicher().unwrap();
        db.paket_importieren(&beispiel(), QuellArt::Community).unwrap();
        // gekaufte Daten: dürfen nie im Export landen
        let q = db.quelle_anlegen(QuellArt::Odx, "gekauft.odx", "", "Kaufvertrag", "").unwrap();
        let vw = db.hersteller("Volkswagen", &[], None).unwrap();
        db.con.execute("INSERT INTO ecu (manufacturer_id, ecu_name, diagnostic_address, source_id) VALUES (?1, 'GEHEIM', 1, ?2)", params![vw, q]).unwrap();
        db.con.execute("INSERT INTO dtc (dtc_code, title, source_id) VALUES ('P9999', 'GEHEIM', ?1)", params![q]).unwrap();
        let (p, weg) = db.paket_exportieren("Export", "CC0-1.0").unwrap();
        let text = toml::to_string(&p).unwrap();
        assert!(!text.contains("GEHEIM"), "{text}");
        assert!(weg.iter().any(|w| w.contains("gekauft.odx")));
        // Rundreise: Export wieder einlesen ergibt dieselben Steuergeräte
        let zurueck = Datenpaket::aus_text(&text, false).unwrap();
        assert_eq!(zurueck.hersteller[0].steuergeraete, beispiel().hersteller[0].steuergeraete);
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(Datenpaket::aus_text(&json, true).unwrap(), zurueck);
    }

    #[test]
    fn tippfehler_werden_gemeldet() {
        let e = Datenpaket::aus_text("[quelle]\nname = \"x\"\nfehler = []\n", false).unwrap_err();
        assert!(format!("{e:#}").contains("fehler"), "{e:#}");
        assert!(Datenpaket::aus_text("[quelle]\nname = \"\"\n", false).is_err(), "Name Pflicht");
    }

    #[test]
    fn csv_fehler_und_dids() {
        let db = Db::im_speicher().unwrap();
        let e = db.csv_text_importieren("code;text\nP0420;Katalysator Wirkung zu gering\n\n# Kommentar\nu0100,ohne Trenner\n", "f.csv", "").unwrap();
        assert_eq!(e.fehler, 1, "Zeile ohne ; wird übersprungen");
        assert_eq!(db.fehlertext("p0420").unwrap().as_deref(), Some("Katalysator Wirkung zu gering"));
        let e = db.csv_text_importieren("did,name,einheit,faktor,offset\n0xF40C,Drehzahl,U/min,0.25,0\n61452,Nochmal,,1,0\n", "d.csv", "").unwrap();
        assert_eq!(e.messwerte, 2);
        assert!(db.csv_text_importieren("did,name,einheit\nkaputt,x,y\n", "k.csv", "").is_err());
        // Kommentarzeilen mit ; werden übersprungen
        let e = db.csv_text_importieren(";Kopf\ncode;text\nP0171;System zu mager\n", "s.csv", "").unwrap();
        assert_eq!(e.fehler, 1);
        // Exporte eines Werkstattprogramms werden erkannt, nicht falsch eingelesen
        let f = db.csv_text_importieren(";SW:x\n\nKanal,,Feld 1,\n01,0,n.v.,\n", "adpmap.csv", "").unwrap_err();
        assert!(format!("{f:#}").contains("Anpassungskanäle"));
        let f = db.csv_text_importieren(";SW:x\nBlock,Feld 1,Datentyp,\n1,ein,,\n", "blockmap.csv", "").unwrap_err();
        assert!(format!("{f:#}").contains("wertetexte-lernen"));
    }

    #[test]
    fn beispiel_dateien_lassen_sich_uebernehmen() {
        let db = Db::im_speicher().unwrap();
        let p = Datenpaket::aus_text(include_str!("../../beispiele/datenpaket-alles.toml"), false).unwrap();
        let sg = &p.hersteller[0].steuergeraete;
        assert_eq!((sg[0].sollwert.len(), sg[0].codier_kennung, sg[1].stellfunktion.len()), (1, Some(0x0600), 1));
        let e = db.paket_importieren(&p, QuellArt::User).unwrap();
        assert_eq!((e.steuergeraete, e.fehler, e.messwerte, e.codierung, e.anpassung, e.fehlerarten), (2, 4, 4, 4, 2, 3));
        let n: i64 = db.con.query_row("SELECT COUNT(*) FROM did_value_text", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2, "Wertetexte aus der Vorlage");
        let e = db.csv_text_importieren(include_str!("../../beispiele/gemischt.csv"), "gemischt.csv", "").unwrap();
        assert_eq!((e.fehler, e.messwerte, e.fehlerarten), (3, 3, 2));
        // Export enthält die Fehlerarten wieder
        let (p, _) = db.paket_exportieren("x", "CC0-1.0").unwrap();
        assert!(p.fehlerart.iter().any(|f| f.protokoll == "UDS" && f.nr == 0x13));
    }

    #[test]
    fn fehlerarten_spaetere_quelle_gewinnt_und_falsche_werden_gemeldet() {
        let db = Db::im_speicher().unwrap();
        let p = |t: &str| Datenpaket::aus_text(&format!("[quelle]\nname = \"{t}\"\n[[fehlerart]]\nprotokoll = \"tp20\"\nnr = 14\ntext = \"{t}\"\n"), false).unwrap();
        db.paket_importieren(&p("A"), QuellArt::User).unwrap();
        db.paket_importieren(&p("B"), QuellArt::User).unwrap();
        let alle = db.alle_fehlerarten().unwrap();
        assert_eq!(alle.get(&("TP20".to_string(), 14)).map(String::as_str), Some("B"));
        let falsch = Datenpaket::aus_text("[quelle]\nname = \"X\"\n[[fehlerart]]\nprotokoll = \"TP20\"\nnr = 16\ntext = \"x\"\n", false).unwrap();
        assert!(db.paket_importieren(&falsch, QuellArt::User).is_err());
        let falsch = Datenpaket::aus_text("[quelle]\nname = \"Y\"\n[[fehlerart]]\nprotokoll = \"CAN\"\nnr = 1\ntext = \"x\"\n", false).unwrap();
        assert!(db.paket_importieren(&falsch, QuellArt::User).is_err());
        // CSV ohne Protokoll = TP20
        let e = db.csv_text_importieren("fehlerart;text\n12;Stromkreis\n", "f.csv", "").unwrap();
        assert_eq!(e.fehlerarten, 1);
    }

    #[test]
    fn sollwerte_stellfunktionen_und_codier_kennung() {
        let db = Db::im_speicher().unwrap();
        let p = Datenpaket::aus_text(
            r#"
[quelle]
name = "S"

[[hersteller]]
name = "Volkswagen"

[[hersteller.steuergeraet]]
adresse = 0x01
name = "Motor"
codier_kennung = 0x0601

[[hersteller.steuergeraet.sollwert]]
quelle = "kwp"
id = 2
feld = 3
min = 80.0
max = 105.0
name = "Kühlmittel"

[[hersteller.steuergeraet.stellfunktion]]
name = "Leerlauf"
art = "drehzahl"
tx = 0x7E0
rx = 0x7E8
id = 0x1234
min = 600.0
max = 2000.0
"#,
            false,
        )
        .unwrap();
        db.paket_importieren(&p, QuellArt::User).unwrap();
        let q = db.quellen().unwrap()[0].id;
        let (id, _, s) = db.inhalt(q).unwrap().steuergeraete[0].clone();
        assert_eq!(s.codier_kennung, Some(0x0601));
        assert_eq!(s.sollwert[0].max, Some(105.0));
        assert_eq!(s.stellfunktion[0].name, "Leerlauf");
        // Editor: speichern behält alles, Änderung kommt an
        let mut s2 = s.clone();
        s2.sollwert[0].min = Some(85.0);
        db.sg_speichern(id, &s2).unwrap();
        let (_, s3) = db.sg_laden(id).unwrap();
        assert_eq!(s3.sollwert[0].min, Some(85.0));
        assert_eq!(s3.stellfunktion.len(), 1);
        assert_eq!(s3.codier_kennung, Some(0x0601));
        // gelten auch beim Arbeiten (andere Quelle als „Eigene Labels“)
        let (soll, stell) = db.sollwerte_und_stellfunktionen_fremd().unwrap();
        assert_eq!((soll.len(), stell.len()), (1, 1));
        assert_eq!(soll[0].0, Some(0x01));
        // Rundreise über den Export
        let (e, _) = db.paket_exportieren("x", "CC0-1.0").unwrap();
        let t = toml::to_string(&e).unwrap();
        assert!(Datenpaket::aus_text(&t, false).unwrap().hersteller[0].steuergeraete[0].stellfunktion.len() == 1, "{t}");
        // neues leeres Steuergerät
        let n = db.sg_neu(q).unwrap();
        assert_eq!(db.sg_laden(n).unwrap().0, "Volkswagen");
    }

    #[test]
    fn csv_gemischt() {
        let db = Db::im_speicher().unwrap();
        // ohne Kopfzeile: jede Zeile einzeln erkannt
        let e = db.csv_text_importieren("P0420;Kat\n0xF40C;Drehzahl;U/min;0,25\n00532;Versorgungsspannung\n4660;Spannung;V\n", "m.csv", "").unwrap();
        assert_eq!((e.fehler, e.messwerte), (2, 2));
        assert_eq!(db.fehlertext("00532").unwrap().as_deref(), Some("Versorgungsspannung"));
        // mit Abschnitten; ;-Kommentar vorne verfälscht das Trennzeichen nicht
        let e = db.csv_text_importieren(";Liste\ncode,text\nP0171,zu mager\ndid,name,einheit\n0x1234,Druck,bar\nfehler,text\nP0300,Aussetzer\n", "a.csv", "").unwrap();
        assert_eq!((e.fehler, e.messwerte), (2, 1));
    }

    #[test]
    fn mitgelieferte_community_daten_passen_zum_programm() {
        let db = Db::im_speicher().unwrap();
        let l = db.community_uebernehmen().unwrap();
        assert!(!l.is_empty());
        let vw = db.hersteller_zur_vin("WVWZZZ1KZAM000017").unwrap().unwrap().0;
        // Adressliste im Repo und eingebaute Namen dürfen nicht auseinanderlaufen
        for a in 0..=0xFFu16 {
            let eingebaut = crate::systems::name(a);
            let daten = db.steuergeraet_name(vw, a).unwrap().unwrap_or_default();
            assert_eq!(eingebaut, daten, "Adresse {a:#04x}");
        }
        for q in db.quellen().unwrap() {
            assert!(super::super::darf_weitergeben(q.art, &q.lizenz), "Community-Daten brauchen eine Lizenz: {}", q.name);
        }
    }

    #[test]
    fn kombi_service_aus_eigenen_mitschnitten() {
        use crate::service::Art;
        let db = Db::im_speicher().unwrap();
        db.community_uebernehmen().unwrap();
        // Polo 6R: Antworten aus dem Mitschnitt vom 05.12.2026
        let polo = db.wissen_zur_teilenummer_an("6R0 920 860 J", Some(0x17)).unwrap().unwrap().service.unwrap();
        assert!(!polo.kann_zuruecksetzen(), "nur lesen, bis eine Rückstellung am Auto gelernt ist");
        let wert = |c: &crate::service::Config, art: Art, roh: &[u8]| c.werte.iter().find(|w| w.art == art).and_then(|w| w.aus(roh));
        assert_eq!(wert(&polo, Art::KmBisInspektion, &[0x39, 0xBC]), Some(14780.0));
        assert_eq!(wert(&polo, Art::TageBisInspektion, &[0x01, 0x52]), Some(338.0));
        assert_eq!(wert(&polo, Art::KmSeitService, &[0x00, 0x02]), Some(200.0));
        assert_eq!(wert(&polo, Art::TageSeitService, &[0x00, 0x1B]), Some(27.0));
        assert_eq!(wert(&polo, Art::KmBisInspektion, &[0xFF, 0x38]), Some(-200.0), "überfällig");
        // Golf 6: Mitschnitt vom 14.11.2026, Werkstattgerät zeigte 20 200 km / 496 Tage
        let golf = db.wissen_zur_teilenummer_an("5K0920860F", Some(0x17)).unwrap().unwrap().service.unwrap();
        assert_eq!(wert(&golf, Art::KmSeitOelwechsel, &[0x00, 0xCA]), Some(20200.0));
        assert_eq!(wert(&golf, Art::TageSeitOelwechsel, &[0x01, 0xF0]), Some(496.0));
        assert!(golf.werte.iter().all(|w| w.art != Art::KmBisInspektion));
    }

    #[test]
    fn audi_a6_c7_am_eigenen_auto_geprueft() {
        use crate::service::Art;
        let db = Db::im_speicher().unwrap();
        db.community_uebernehmen().unwrap();
        // Rohwerte ausgedacht, Aufbau wie am Auto
        let kombi = db.wissen_zur_teilenummer_an("4G8 920 934 R", Some(0x17)).unwrap().unwrap().service.unwrap();
        assert!(!kombi.kann_zuruecksetzen(), "nur lesen");
        let wert = |art: Art, roh: &[u8]| kombi.werte.iter().find(|w| w.art == art).and_then(|w| w.aus(roh));
        assert_eq!(wert(Art::KmSeitOelwechsel, &[0x00, 0x05]), Some(500.0));
        assert_eq!(wert(Art::KmBisOelwechsel, &[0x38, 0xA4]), Some(14500.0));
        assert_eq!(wert(Art::KmBisOelwechsel, &[0xFF, 0x9C]), Some(-100.0), "überfällig");
        assert_eq!(wert(Art::TageSeitOelwechsel, &[0x00, 0x0A]), Some(10.0));
        assert_eq!(wert(Art::TageBisOelwechsel, &[0x01, 0x63]), Some(355.0));
        // Batterie: 3 Byte, 0,1 Ah, Nullpunkt bei 10 000 Ah
        let gateway = db.wissen_zur_teilenummer_an("4G8907468K", Some(0x19)).unwrap().unwrap();
        let bilanz = gateway.dids.iter().find(|d| d.did == 0x2A17).unwrap();
        let ah = |roh: &[u8]| crate::raw_to_f64(roh) * bilanz.faktor + bilanz.offset;
        assert!((ah(&[0x01, 0x86, 0xA0])).abs() < 1e-6);
        assert!((ah(&[0x01, 0x86, 0x3C]) + 10.0).abs() < 1e-6, "entladen ist negativ");
        // Heckklappe: Bit 1 Antippen öffnet, Bit 2 Halten schließt, Bit 3 Antippen schließt
        let klappe = db.wissen_zur_teilenummer_an("4G9959107C", Some(0x6D)).unwrap().unwrap();
        let taste = klappe.dids.iter().find(|d| d.did == 0x286B).unwrap();
        assert_eq!(taste.texte.iter().map(|t| t.wert).collect::<Vec<_>>(), [0x06, 0x0A]);
    }
}
