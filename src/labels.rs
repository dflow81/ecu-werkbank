//! Offene, selbst geschriebene Label-Datenbank (TOML).
//!
//! Zweck wie bei Labeldateien anderer Diagnoseprogramme (Klartext für Steuergeräte, DTCs, Messwerte),
//! aber das ist DEIN eigener Inhalt in einem offenen Format. Es wird kein
//! proprietärer Label-Text übernommen — die Beschreibungen schreibst du selbst
//! oder nimmst sie aus offenen, genormten Quellen (ISO 14229 / SAE J1979).
//!
//! Format (eine Datei pro Steuergerät, nur noch zum Austausch — gespeichert wird
//! in der Fahrzeug-Datenbank):
//!
//! ```toml
//! [ecu]
//! address = 0x01
//! name = "Motorsteuergerät"
//!
//! [[dtc]]
//! code = "P0101"
//! description = "Luftmassenmesser: Signal unplausibel"
//!
//! [[measuring]]
//! id = 0xF40C          # UDS-DID oder KWP-Gruppe
//! name = "Motordrehzahl"
//! unit = "1/min"
//! factor = 0.25        # Rohwert * factor + offset
//! offset = 0.0
//! ```

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// Kopf einer Label-Datei.
#[derive(Debug, Deserialize, Clone, Default, Serialize)]
pub struct EcuHeader {
    /// Fehlt, wenn die Adresse (noch) nicht eingetragen ist.
    #[serde(default)]
    pub address: Option<u16>,
    #[serde(default)]
    pub name: String,
    /// Optional: Teilenummer, z. B. "3C0-937-049-23".
    #[serde(default)]
    pub part: Option<String>,
    /// Optional: Request-CAN-ID (tester → ECU) für Auto-Scan/Codierung.
    #[serde(default)]
    pub tx: Option<u16>,
    /// Optional: Response-CAN-ID (ECU → tester).
    #[serde(default)]
    pub rx: Option<u16>,
    /// Optional: DID, unter dem die (Lange) Codierung liegt.
    #[serde(default)]
    pub coding_did: Option<u16>,
}

#[derive(Debug, Deserialize, Clone, Serialize)]
pub struct DtcLabel {
    pub code: String,
    pub description: String,
}

#[derive(Debug, Deserialize, Clone, Serialize)]
#[allow(dead_code)] // Felder werden mit den Messwertblöcken ausgewertet
pub struct Measuring {
    pub id: u16,
    pub name: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default = "one")]
    pub factor: f64,
    #[serde(default)]
    pub offset: f64,
    /// Wertetexte (Rohwert → Text) aus der Fahrzeug-Datenbank; nicht Teil einer
    /// Label-Datei (dort gäbe es keinen Platz zum Speichern)
    #[serde(skip)]
    pub texte: Vec<(u64, String)>,
}

impl Measuring {
    /// Wertetext zu den Rohbytes (big-endian, bis 8 Byte), falls hinterlegt.
    pub fn werttext(&self, data: &[u8]) -> Option<&str> {
        if self.texte.is_empty() || data.is_empty() || data.len() > 8 {
            return None;
        }
        let roh = data.iter().fold(0u64, |v, &b| (v << 8) | u64::from(b));
        self.texte.iter().find(|(w, _)| *w == roh).map(|(_, t)| t.as_str())
    }
}

fn one() -> f64 {
    1.0
}

/// Heuristik: Sieht der Text nach einer fremden Label-Rohdatei aus
/// (Kommentarzeilen mit ';' oder `Zahl,Zahl,Text`)? Dann ist es kein
/// eigenes Label-TOML, sondern Quellmaterial für den Skeleton-Import.
fn sieht_nach_fremdlabel_aus(text: &str) -> bool {
    text.lines().take(40).any(|l| {
        let l = l.trim();
        l.starts_with(';')
            || {
                let mut it = l.split(',');
                matches!(
                    (it.next().map(|s| s.trim().parse::<u32>()), it.next().map(|s| s.trim().parse::<u32>())),
                    (Some(Ok(_)), Some(Ok(_)))
                )
            }
    })
}

#[derive(Debug, Deserialize, Clone, Serialize)]
#[allow(dead_code)] // name wird bei der Anpassung ausgegeben
pub struct Adaptation {
    pub channel: u16,
    pub name: String,
}

#[derive(Debug, Deserialize, Clone, Serialize)]
#[allow(dead_code)] // byte/bit/name werden beim Codieren ausgewertet
pub struct Coding {
    pub byte: u16,
    #[serde(default)]
    pub bit: Option<u8>,
    pub name: String,
    /// Ist dieses Bit an, müssen diese Bits auch an sein ("Byte.Bit", z. B. "1.3")
    #[serde(default)]
    pub benoetigt: Vec<String>,
    /// Ist dieses Bit an, müssen diese Bits aus sein
    #[serde(default)]
    pub schliesst_aus: Vec<String>,
}

/// Sollwert für einen Messwert (Ampel / Warnung).
///
/// ```toml
/// [[sollwert]]
/// quelle = "kwp"   # kwp (Messwertblock) | uds (DID) | obd (PID)
/// id = 1           # Block, DID oder PID
/// feld = 2         # nur KWP: Feld 1–4
/// min = 80.0
/// max = 105.0
/// name = "Kühlmittel warm"
/// ```
#[derive(Debug, Deserialize, Clone, PartialEq, Serialize)]
pub struct Sollwert {
    pub quelle: String,
    pub id: u16,
    #[serde(default)]
    pub feld: Option<u8>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub name: String,
}

/// Eine komplette Label-Datei (zum Bearbeiten im Label-Editor).
#[derive(Debug, Deserialize, Clone, Default, Serialize)]
pub struct LabelFile {
    pub ecu: EcuHeader,
    #[serde(default)]
    pub dtc: Vec<DtcLabel>,
    #[serde(default)]
    pub measuring: Vec<Measuring>,
    #[serde(default)]
    pub adaptation: Vec<Adaptation>,
    #[serde(default)]
    pub coding: Vec<Coding>,
    #[serde(default)]
    pub sollwert: Vec<Sollwert>,
    #[serde(default)]
    pub stellfunktion: Vec<crate::control::Stellfunktion>,
}

impl LabelFile {
    pub fn parse(text: &str) -> Result<Self> {
        Ok(toml::from_str(text)?)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| crate::tr!("Label-Datei lesen: {a}", a = path.display()))?;
        Self::parse(&text).with_context(|| crate::tr!("Label-Datei ungültig: {a}", a = path.display()))
    }

    /// Als TOML schreiben (Adressen/IDs hexadezimal, wie von Hand üblich).
    pub fn to_toml(&self) -> String {
        let q = |s: &str| toml::Value::String(s.to_string()).to_string();
        let hex = |v: u16| if v > 0xFF { format!("{v:#06x}") } else { format!("{v:#04x}") };
        let mut o = String::from("# Eigene Label-Datei (mit dem ECUWerkbank-Label-Editor gespeichert)\n\n[ecu]\n");
        if let Some(a) = self.ecu.address {
            o += &format!("address = {}\n", hex(a));
        }
        o += &format!("name = {}\n", q(&self.ecu.name));
        if let Some(p) = &self.ecu.part {
            o += &format!("part = {}\n", q(p));
        }
        if let Some(v) = self.ecu.tx {
            o += &format!("tx = {}\n", hex(v));
        }
        if let Some(v) = self.ecu.rx {
            o += &format!("rx = {}\n", hex(v));
        }
        if let Some(v) = self.ecu.coding_did {
            o += &format!("coding_did = {}\n", hex(v));
        }
        for d in &self.dtc {
            o += &format!("\n[[dtc]]\ncode = {}\ndescription = {}\n", q(&d.code), q(&d.description));
        }
        for m in &self.measuring {
            // KWP-Blöcke (≤ 255) dezimal, UDS-DIDs hexadezimal
            let id = if m.id > 0xFF { format!("{:#06x}", m.id) } else { m.id.to_string() };
            o += &format!(
                "\n[[measuring]]\nid = {id}\nname = {}\nunit = {}\nfactor = {:?}\noffset = {:?}\n",
                q(&m.name),
                q(&m.unit),
                m.factor,
                m.offset
            );
        }
        for a in &self.adaptation {
            o += &format!("\n[[adaptation]]\nchannel = {}\nname = {}\n", a.channel, q(&a.name));
        }
        for w in &self.sollwert {
            o += &format!("\n[[sollwert]]\nquelle = {}\nid = {}\n", q(&w.quelle), w.id);
            if let Some(f) = w.feld {
                o += &format!("feld = {f}\n");
            }
            if let Some(v) = w.min {
                o += &format!("min = {v:?}\n");
            }
            if let Some(v) = w.max {
                o += &format!("max = {v:?}\n");
            }
            if !w.name.is_empty() {
                o += &format!("name = {}\n", q(&w.name));
            }
        }
        for f in &self.stellfunktion {
            let hex = |v: u16| format!("{v:#06x}");
            o += &format!(
                "\n[[stellfunktion]]\nname = {}\nart = {}\ntx = {}\nrx = {}\nid = {}\nbytes = {}\nfaktor = {:?}\noffset = {:?}\nmin = {:?}\nmax = {:?}\nrueckmeldung_pid = {:#04x}\nmax_dauer_s = {}\neinheit = {}\n",
                q(&f.name), q(&f.art), hex(f.tx), hex(f.rx), hex(f.id), f.bytes, f.faktor, f.offset, f.min, f.max, f.rueckmeldung_pid, f.max_dauer_s, q(&f.einheit)
            );
        }
        for c in &self.coding {
            o += &format!("\n[[coding]]\nbyte = {}\n", c.byte);
            if let Some(b) = c.bit {
                o += &format!("bit = {b}\n");
            }
            o += &format!("name = {}\n", q(&c.name));
        }
        o
    }
}

/// Leere Label-Datei aus den eigenen Scan-Daten eines Steuergeräts vorbefüllen
/// (nur Adresse, Name, Teilenummer und CAN-IDs — alles aus dem eigenen Scan).
/// Fehlercodes, Messwerte usw. bleiben leer und werden im Editor ergänzt.
pub fn skelett(address: u16, name: &str, part: Option<&str>, tx: Option<u16>, rx: Option<u16>) -> LabelFile {
    LabelFile {
        ecu: EcuHeader {
            address: Some(address),
            name: name.trim().to_string(),
            part: part.map(|p| p.trim().to_string()).filter(|p| !p.is_empty()),
            tx,
            rx,
            coding_did: None,
        },
        ..Default::default()
    }
}

/// Dateiname-Vorschlag für ein Steuergerät (ohne Endung), z. B. „01-motor“.
pub fn dateiname(address: u16, name: &str) -> String {
    let teile: Vec<String> = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let n = teile.join("-");
    let n: String = n.chars().take(24).collect();
    let n = n.trim_matches('-');
    if n.is_empty() { format!("{address:02x}") } else { format!("{address:02x}-{n}") }
}

/// Eigener Label-Ordner des Nutzers (ohne Projektordner/VAG_LABELS):
/// Windows `%APPDATA%\ecu-werkbank\labels`, sonst `~/.config/ecu-werkbank/labels`.
pub fn nutzer_dir() -> std::path::PathBuf {
    use std::path::PathBuf;
    #[cfg(windows)]
    let base = std::env::var("APPDATA").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
    #[cfg(not(windows))]
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            // Tests nie im echten Konfigurationsordner des Nutzers
            if cfg!(test) {
                return std::env::temp_dir().join(format!("ecuwb-test-{}", std::process::id())).join("config");
            }
            PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config")
        });
    crate::history::programmordner(&base).join("labels")
}

/// Früherer Label-Ordner (nur noch für die einmalige Übernahme in die Datenbank):
/// 1. `$VAG_LABELS`, 2. `./labels` (Projektordner), 3. `~/.config/ecu-werkbank/labels`.
pub fn default_dir() -> std::path::PathBuf {
    use std::path::PathBuf;
    if let Ok(d) = std::env::var("VAG_LABELS") {
        return PathBuf::from(d);
    }
    let local = PathBuf::from("labels");
    if local.is_dir() {
        return local;
    }
    // Seit Weg A liegen alle Labels in der Fahrzeug-Datenbank. Der Ordner wird
    // nicht mehr angelegt; gibt es ihn (ältere Version), wird er einmal übernommen.
    nutzer_dir()
}

/// Alle geladenen Labels, nach ECU-Adresse indexiert.
#[derive(Default)]
pub struct LabelDb {
    ecu_names: HashMap<u16, String>,
    dtcs: HashMap<String, String>,          // code -> description
    /// Fehlertexte aus der Fahrzeug-Datenbank (nach den Labels, vor der eingebauten Liste)
    db_dtcs: HashMap<String, String>,
    /// Messwerte (DIDs) aus der Fahrzeug-Datenbank, alle Quellen (nach den Labels),
    /// je DID alle Einträge mit (Adresse, Anfrage-ID) des Steuergeräts
    db_dids: HashMap<u16, Vec<(Option<u16>, Option<u16>, Measuring)>>,
    measuring: HashMap<(u16, u16), Measuring>, // (ecu, id) -> label
    adaptation: HashMap<(u16, u16), Adaptation>, // (ecu, channel) -> label
    coding: HashMap<u16, Vec<Coding>>,        // ecu -> coding bits
    sollwerte: Vec<(Option<u16>, Sollwert)>,  // (ecu, Sollwert)
    stellfunktionen: Vec<crate::control::Stellfunktion>,
    ecu_can: HashMap<u16, (u16, u16)>,        // ecu -> (tx, rx)
    coding_did: HashMap<u16, u16>,            // ecu -> coding DID
    files: usize,                             // gelesene Label-Dateien
    without_address: usize,                   // davon ohne Adresse (nicht zugeordnet)
}

impl LabelDb {
    /// Prüft, ob ein Text eine gültige Label-Datei ist (für den Import).
    pub fn check_file(text: &str) -> Result<()> {
        toml::from_str::<LabelFile>(text)?;
        Ok(())
    }

    /// Lädt alle `*.toml` UND TOML-ähnliche `*.txt` aus einem Verzeichnis
    /// inklusive Unterordnern.
    /// Fehlt es, ist die DB leer (das Tool funktioniert dann ohne Klartext weiter).
    /// Eine `.txt`, die kein gültiges Label-TOML ist (z. B. fremder Rohtext), wird
    /// übersprungen — es wird nichts daraus übernommen.
    ///
    /// Seit Weg A (19.11.2026): Gelesen wird aus der Fahrzeug-Datenbank; der
    /// Ordner wird beim ersten Mal übernommen (siehe [`crate::db::labels`]).
    /// Ist die Datenbank nicht nutzbar, werden die Dateien direkt gelesen.
    pub fn load_dir(dir: &Path) -> Result<Self> {
        let files = crate::db::labels::laden(dir).unwrap_or_else(|e| {
            eprintln!("{}", crate::tr!("Warnung: Fahrzeug-Datenbank nicht nutzbar ({e}) — lese die Label-Dateien direkt.", e = format!("{e:#}")));
            dateien_lesen(dir)
        });
        let mut db = Self::aus_dateien(files);
        // eigene Fehlertexte gewinnen
        for (code, text) in crate::fehlertexte::alle() {
            db.dtcs.insert(code, text);
        }
        db.db_dtcs = crate::db::fehlertexte_falls_vorhanden().into_iter().collect();
        // Sollwerte und Stellfunktionen auch aus allen anderen Quellen der Datenbank
        if let Ok((soll, stell)) = crate::db::eigen::mit_db(|d| d.sollwerte_und_stellfunktionen_fremd()) {
            db.sollwerte.extend(soll);
            db.stellfunktionen.extend(stell);
        }
        db.db_dids_setzen(crate::db::dids_falls_vorhanden());
        Ok(db)
    }

    /// Eigenen Fehlertext sofort übernehmen (gespeichert wird über
    /// [`crate::fehlertexte::setzen`]).
    pub fn set_dtc_text(&mut self, code: &str, text: &str) {
        let code = crate::fehlertexte::norm(code);
        if text.trim().is_empty() {
            self.dtcs.remove(&code);
        } else {
            self.dtcs.insert(code, text.trim().to_string());
        }
    }

    /// Einträge zusammenführen (aus Dateien oder aus der Datenbank).
    pub fn aus_dateien(files: Vec<LabelFile>) -> Self {
        let mut db = LabelDb::default();
        for lf in files {
            db.files += 1;
            let Some(addr) = lf.ecu.address else {
                db.without_address += 1;
                continue;
            };
            // Zusammenführen ohne Verlust: Ein leerer Eintrag (z. B. aus einer
            // frisch angelegten Datei) überschreibt nie einen bereits ausgefüllten.
            let name_slot = db.ecu_names.entry(addr).or_default();
            if name_slot.is_empty() {
                *name_slot = lf.ecu.name.clone();
            }
            if let (Some(tx), Some(rx)) = (lf.ecu.tx, lf.ecu.rx) {
                db.ecu_can.entry(addr).or_insert((tx, rx));
            }
            if let Some(cd) = lf.ecu.coding_did {
                db.coding_did.entry(addr).or_insert(cd);
            }
            for d in lf.dtc {
                let slot = db.dtcs.entry(d.code.to_uppercase()).or_default();
                if slot.is_empty() {
                    *slot = d.description;
                }
            }
            for m in lf.measuring {
                match db.measuring.get(&(addr, m.id)) {
                    Some(old) if !old.name.is_empty() => {}
                    _ => {
                        db.measuring.insert((addr, m.id), m);
                    }
                }
            }
            for a in lf.adaptation {
                match db.adaptation.get(&(addr, a.channel)) {
                    Some(old) if !old.name.is_empty() => {}
                    _ => {
                        db.adaptation.insert((addr, a.channel), a);
                    }
                }
            }
            db.stellfunktionen.extend(lf.stellfunktion.iter().cloned());
            for sw in lf.sollwert.iter().cloned() {
                db.sollwerte.push((Some(addr), sw));
            }
            if !lf.coding.is_empty() {
                db.coding.entry(addr).or_insert(lf.coding);
            }
        }
        db
    }

    #[allow(dead_code)] // wird mit Messwertblöcken / scan genutzt
    pub fn ecu_name(&self, address: u16) -> Option<&str> {
        self.ecu_names.get(&address).map(|s| s.as_str()).filter(|s| !s.is_empty())
    }

    /// Klartext zu einem Fehlercode: zuerst deine Labels, sonst der
    /// eingebaute Grundtext für genormte Codes (siehe [`crate::dtc_db`]).
    pub fn dtc_description(&self, code: &str) -> Option<&str> {
        self.dtcs
            .get(&code.to_uppercase())
            .map(|s| s.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| self.db_dtcs.get(&code.to_uppercase()).map(|s| s.as_str()))
            .or_else(|| crate::dtc_db::lookup(code))
    }

    /// Klartext mit Wissen zum Steuergerät (Fahrzeug-Datenbank, genau diese
    /// Teilenummer): eigene Texte zuerst; bei herstellerspezifischen Codes dann
    /// der Text des Steuergeräts, bei genormten zuerst der allgemeine.
    pub fn dtc_description_geraet<'a>(&'a self, code: &str, geraet: Option<&'a crate::db::teile::SgWissen>) -> Option<&'a str> {
        let gross = code.to_uppercase();
        let eigen = self.dtcs.get(&gross).map(String::as_str).filter(|s| !s.is_empty());
        let sg = geraet.and_then(|w| w.fehler.iter().find(|f| f.code.eq_ignore_ascii_case(code))).map(|f| f.text.as_str()).filter(|s| !s.is_empty());
        let allgemein = || self.db_dtcs.get(&gross).map(String::as_str).or_else(|| crate::dtc_db::lookup(code));
        eigen.or_else(|| if crate::dtc_db::herstellerspezifisch(code) { sg.or_else(allgemein) } else { allgemein().or(sg) })
    }

    /// Klartext zu einem TP-2.0-/KWP-Fehler: zuerst der Text zur VAG-Nummer,
    /// nur ohne ihn der zum zugehörigen P-Code.
    pub fn kwp_dtc_text<'a>(&'a self, vag: &str, obd: Option<&str>, geraet: Option<&'a crate::db::teile::SgWissen>) -> Option<&'a str> {
        self.dtc_description_geraet(vag, geraet).or_else(|| obd.and_then(|c| self.dtc_description_geraet(c, geraet)))
    }

    /// Sollwert-Bereich: Label (passendes Steuergerät, sonst beliebiges), bei
    /// OBD sonst eingebauter Grundwert.
    pub fn sollwert(&self, quelle: &str, ecu: Option<u16>, id: u16, feld: Option<u8>) -> Option<crate::limits::Range> {
        let matches = |s: &Sollwert| s.quelle.eq_ignore_ascii_case(quelle) && s.id == id && (s.feld.is_none() || s.feld == feld);
        let hit = self
            .sollwerte
            .iter()
            .find(|(e, s)| ecu.is_some() && *e == ecu && matches(s))
            .or_else(|| self.sollwerte.iter().find(|(_, s)| matches(s)))
            .map(|(_, s)| crate::limits::Range { min: s.min, max: s.max });
        hit.or_else(|| if quelle.eq_ignore_ascii_case("obd") { crate::limits::obd_default(id as u8) } else { None })
    }

    /// Stellfunktionen aus allen Label-Dateien.
    pub fn stellfunktionen(&self) -> &[crate::control::Stellfunktion] {
        &self.stellfunktionen
    }

    /// Nur deine eigenen Labels (ohne eingebaute Grundtexte).
    pub fn own_dtc_description(&self, code: &str) -> Option<&str> {
        self.dtcs.get(&code.to_uppercase()).map(|s| s.as_str())
    }

    #[allow(dead_code)] // wird mit Messwertblöcken genutzt
    pub fn measuring(&self, ecu: u16, id: u16) -> Option<&Measuring> {
        self.measuring.get(&(ecu, id))
    }

    /// Messwert-Label anhand der ID, ohne bekanntes Steuergerät. Nur wenn alle
    /// Einträge (Labels und Fahrzeug-Datenbank) gleich umrechnen — dieselbe
    /// DID kann in zwei Steuergeräten verschieden skaliert sein.
    pub fn measuring_any(&self, id: u16) -> Option<&Measuring> {
        self.measuring_fuer(None, None, id)
    }

    /// Alle Messwerte (DIDs), die für das Steuergerät mit Anfrage-ID `tx`
    /// bekannt sind: deine Labels dieses Geräts und Datenbank-Einträge dieses
    /// Geräts (über Adresse oder CAN-ID). Für Auswahllisten; (DID, Name, Einheit).
    pub fn bekannte_dids(&self, tx: u16) -> Vec<(u16, String, String)> {
        let ecu = self.adresse_zu_tx(tx);
        let mut v: BTreeMap<u16, (String, String)> = BTreeMap::new();
        for d in self.db_dids.values().flatten() {
            if (ecu.is_some() && d.0 == ecu) || d.1 == Some(tx) {
                v.insert(d.2.id, (d.2.name.clone(), d.2.unit.clone()));
            }
        }
        if let Some(e) = ecu {
            for ((a, id), m) in &self.measuring {
                if *a == e && !m.name.is_empty() {
                    v.insert(*id, (m.name.clone(), m.unit.clone()));
                }
            }
        }
        v.into_iter().map(|(id, (n, u))| (id, n, u)).collect()
    }

    /// Datenbank-Messwerte übernehmen (spätere Quellen zuletzt).
    pub fn db_dids_setzen(&mut self, liste: Vec<crate::db::DbDid>) {
        self.db_dids.clear();
        for d in liste {
            self.db_dids.entry(d.did).or_default().push((d.adresse, d.tx, Measuring { id: d.did, name: d.name, unit: d.einheit, factor: d.faktor, offset: d.offset, texte: d.texte }));
        }
    }

    /// Messwert-Label für eine DID an einem bestimmten Steuergerät (Adresse
    /// und/oder Anfrage-ID, soweit bekannt). Reihenfolge: deine Labels für
    /// dieses Gerät → Datenbank-Einträge dieses Geräts (neueste Quelle) →
    /// sonst nur, wenn alle bekannten Einträge gleich umrechnen.
    pub fn measuring_fuer(&self, ecu: Option<u16>, tx: Option<u16>, id: u16) -> Option<&Measuring> {
        self.messwert_suchen(ecu, tx, id).map(|(m, _)| m)
    }

    /// Wie [`Self::measuring_fuer`]; dazu, ob der Eintrag zu diesem Gerät gehört (true)
    /// oder nur gilt, weil alle bekannten Einträge gleich umrechnen (false).
    fn messwert_suchen(&self, ecu: Option<u16>, tx: Option<u16>, id: u16) -> Option<(&Measuring, bool)> {
        let ecu = ecu.or_else(|| tx.and_then(|t| self.adresse_zu_tx(t)));
        if let Some(m) = ecu.and_then(|e| self.measuring.get(&(e, id))) {
            return Some((m, true));
        }
        let db = self.db_dids.get(&id).map(Vec::as_slice).unwrap_or(&[]);
        let passend = |(a, t, _): &&(Option<u16>, Option<u16>, Measuring)| (ecu.is_some() && *a == ecu) || (tx.is_some() && *t == tx);
        if ecu.is_some() || tx.is_some() {
            if let Some((_, _, m)) = db.iter().rev().find(passend) {
                return Some((m, true));
            }
        }
        let alle = || self.measuring.iter().filter(|((_, i), _)| *i == id).map(|(_, m)| m).chain(db.iter().map(|(_, _, m)| m));
        let erste = alle().next()?;
        let gleich = |m: &Measuring| m.factor == erste.factor && m.offset == erste.offset && m.unit == erste.unit;
        alle().all(gleich).then_some((erste, false))
    }

    /// Wertetext zu den Rohbytes einer DID an einem Steuergerät (soweit bekannt).
    /// Ein Text ist eine Deutung: Er gilt nur vom Eintrag dieses Geräts, oder ohne
    /// Gerätebezug nur, wenn alle bekannten Einträge der DID dieselben Texte haben —
    /// sonst nie der Text eines fremden Geräts (dann bleibt es bei der Zahl).
    pub fn werttext_fuer(&self, ecu: Option<u16>, tx: Option<u16>, id: u16, data: &[u8]) -> Option<&str> {
        let (m, geraet) = self.messwert_suchen(ecu, tx, id)?;
        if !geraet {
            let db = self.db_dids.get(&id).map(Vec::as_slice).unwrap_or(&[]);
            let mut alle = self.measuring.iter().filter(|((_, i), _)| *i == id).map(|(_, m)| m).chain(db.iter().map(|(_, _, m)| m));
            if !alle.all(|x| x.texte == m.texte) {
                return None;
            }
        }
        m.werttext(data)
    }

    #[allow(dead_code)] // wird beim Anpassungs-Befehl genutzt
    pub fn adaptation(&self, ecu: u16, channel: u16) -> Option<&Adaptation> {
        self.adaptation.get(&(ecu, channel))
    }

    pub fn coding(&self, ecu: u16) -> Option<&[Coding]> {
        self.coding.get(&ecu).map(|v| v.as_slice())
    }

    /// Hinterlegte CAN-IDs (tx, rx) eines Steuergeräts, falls im Label gesetzt.
    pub fn ecu_can(&self, ecu: u16) -> Option<(u16, u16)> {
        self.ecu_can.get(&ecu).copied()
    }

    /// Diagnoseadresse zu einer UDS-Anfrage-ID (aus den hinterlegten CAN-IDs),
    /// nur wenn eindeutig.
    pub fn adresse_zu_tx(&self, tx: u16) -> Option<u16> {
        let mut a = self.ecu_can.iter().filter(|(_, (t, _))| *t == tx).map(|(a, _)| *a);
        let erste = a.next()?;
        a.all(|x| x == erste).then_some(erste)
    }

    /// DID, unter dem die Codierung liegt, falls im Label gesetzt.
    pub fn coding_did(&self, ecu: u16) -> Option<u16> {
        self.coding_did.get(&ecu).copied()
    }

    /// Alle Steuergeräte mit hinterlegten CAN-IDs (für Auto-Scan).
    pub fn ecus_with_can(&self) -> Vec<(u16, u16, u16)> {
        let mut v: Vec<_> = self
            .ecu_can
            .iter()
            .map(|(a, (tx, rx))| (*a, *tx, *rx))
            .collect();
        v.sort_by_key(|(a, _, _)| *a);
        v
    }

    /// Alle bekannten Steuergeräte (Adresse, Name), sortiert.
    pub fn ecus(&self) -> Vec<(u16, String)> {
        let mut v: Vec<_> = self.ecu_names.iter().map(|(a, n)| (*a, n.clone())).collect();
        v.sort_by_key(|(a, _)| *a);
        v
    }

    /// Alle bekannten Messwerte (ECU, ID, Label), sortiert.
    pub fn measurements(&self) -> Vec<(u16, u16, Measuring)> {
        let mut v: Vec<_> = self
            .measuring
            .iter()
            .map(|((e, i), m)| (*e, *i, m.clone()))
            .collect();
        v.sort_by_key(|(e, i, _)| (*e, *i));
        v
    }

    /// (gelesene Dateien, davon ohne Adresse)
    pub fn file_counts(&self) -> (usize, usize) {
        (self.files, self.without_address)
    }

    pub fn len(&self) -> (usize, usize, usize, usize) {
        (
            self.ecu_names.len(),
            self.dtcs.len(),
            self.measuring.len(),
            self.adaptation.len() + self.coding.values().map(|v| v.len()).sum::<usize>(),
        )
    }
}

/// Label-Dateien eines Ordners (mit Unterordnern) lesen; kaputte werden mit
/// Warnung übersprungen. Nur noch für die einmalige Übernahme in die
/// Datenbank und für Prüfungen.
pub fn dateien_lesen(dir: &Path) -> Vec<LabelFile> {
    dateien_lesen_mit_pfad(dir).into_iter().map(|(_, l)| l).collect()
}

/// Wie [`dateien_lesen`], mit dem Pfad jeder Datei.
pub fn dateien_lesen_mit_pfad(dir: &Path) -> Vec<(std::path::PathBuf, LabelFile)> {
    let mut out = Vec::new();
    if !dir.is_dir() {
        return out; // kein Label-Ordner
    }
        let mut paths = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    paths.push(p);
                }
            }
        }
        // Feste Reihenfolge: eigene Dateien (oberste Ebene) vor Importen,
        // damit bei gleichen Einträgen dein Text gewinnt.
        paths.sort_by_key(|p| (p.components().count(), p.clone()));
        for path in paths {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase());
            if !matches!(ext.as_deref(), Some("toml") | Some("txt")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                eprintln!("{}", crate::tr!("Warnung: Label-Datei nicht lesbar: {a}", a = path.display()));
                continue;
            };
            // Kaputte/leere/kein-TOML Dateien überspringen, nicht das Tool crashen.
            let lf: LabelFile = match toml::from_str(&text) {
                Ok(lf) => lf,
                Err(e) => {
                    let hint = if sieht_nach_fremdlabel_aus(&text) {
                        crate::trs!("  (sieht nach einer fremden Labeldatei aus — ECUWerkbank liest nur eigene Label-Dateien im eigenen Format, siehe beispiel.toml)")
                    } else {
                        ""
                    };
                    eprintln!("{}", crate::tr!("Warnung: überspringe {a} ({e}){hint}", a = path.display(), e = e, hint = hint));
                    continue;
                }
            };
            out.push((path, lf));
        }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gleiche_did_verschieden_skaliert_nur_eindeutig() {
        let d = |did, name: &str, faktor, adresse, tx| crate::db::DbDid { did, name: name.into(), einheit: "°C".into(), faktor, offset: 0.0, adresse, tx, texte: Vec::new() };
        let mut db = LabelDb::default();
        db.db_dids_setzen(vec![d(0x2000, "Temp Motor", 0.1, Some(0x01), Some(0x7E0)), d(0x2000, "Temp Klima", 1.0, Some(0x08), None), d(0x2001, "Gleich", 0.5, Some(0x01), None), d(0x2001, "Gleich", 0.5, Some(0x08), None)]);
        assert!(db.measuring_any(0x2000).is_none(), "zwei Umrechnungen: ohne Steuergerät keine");
        assert_eq!(db.measuring_fuer(Some(0x08), None, 0x2000).unwrap().factor, 1.0);
        assert_eq!(db.measuring_fuer(None, Some(0x7E0), 0x2000).unwrap().name, "Temp Motor");
        assert!(db.measuring_fuer(Some(0x17), None, 0x2000).is_none(), "fremdes Gerät, mehrdeutig");
        assert_eq!(db.measuring_any(0x2001).unwrap().factor, 0.5, "überall gleich: eindeutig");
        // eigenes Label des Geräts gewinnt
        db.measuring.insert((0x08, 0x2000), Measuring { id: 0x2000, name: "eigen".into(), unit: "°C".into(), factor: 2.0, offset: 0.0, texte: Vec::new() });
        assert_eq!(db.measuring_fuer(Some(0x08), None, 0x2000).unwrap().name, "eigen");
        db.ecu_can.insert(0x08, (0x746, 0x7B0));
        assert_eq!(db.measuring_fuer(None, Some(0x746), 0x2000).unwrap().name, "eigen");
        assert_eq!(db.bekannte_dids(0x746), [(0x2000, "eigen".to_string(), "°C".to_string()), (0x2001, "Gleich".to_string(), "°C".to_string())]);
        assert_eq!(db.bekannte_dids(0x7E0).iter().map(|d| d.1.as_str()).collect::<Vec<_>>(), ["Temp Motor"]);
    }

    /// Zwei Geräte, dieselbe DID ohne Umrechnung, verschiedene Wertetexte: ohne Gerätebezug
    /// darf kein Text eines fremden Geräts erscheinen — nur die Zahl.
    #[test]
    fn wertetext_nur_vom_eigenen_geraet_oder_wenn_ueberall_gleich() {
        let d = |adresse, tx, texte: &[(u64, &str)]| crate::db::DbDid {
            did: 0x3000,
            name: "Schalter".into(),
            einheit: String::new(),
            faktor: 1.0,
            offset: 0.0,
            adresse,
            tx,
            texte: texte.iter().map(|(w, t)| (*w, t.to_string())).collect(),
        };
        let mut db = LabelDb::default();
        db.db_dids_setzen(vec![d(Some(0x09), None, &[(1, "ein")]), d(Some(0x46), Some(0x74A), &[(1, "verriegelt")])]);
        assert_eq!(crate::format_value(&db, 0x3000, &[0x01]), "Schalter (DID 0x3000): 1.00", "Texte widersprechen sich: nur die Zahl");
        assert_eq!(db.werttext_fuer(Some(0x09), None, 0x3000, &[0x01]), Some("ein"), "eigenes Gerät über die Adresse");
        assert_eq!(db.werttext_fuer(None, Some(0x74A), 0x3000, &[0x01]), Some("verriegelt"), "eigenes Gerät über die Anfrage-ID");
        assert_eq!(db.werttext_fuer(Some(0x17), None, 0x3000, &[0x01]), None, "fremdes Gerät");
        // Anzeige mit bekanntem Gerät (rdid, Bericht): Text dieses Geräts
        assert_eq!(crate::format_value_fuer(&db, Some(0x74A), 0x3000, &[0x01]), "Schalter (DID 0x3000): verriegelt");
        assert_eq!(crate::format_value_fuer(&db, Some(0x7E0), 0x3000, &[0x01]), "Schalter (DID 0x3000): 1.00", "anderes Gerät");
        // überall dieselben Texte: auch ohne Gerätebezug eindeutig
        db.db_dids_setzen(vec![d(Some(0x09), None, &[(1, "ein")]), d(Some(0x46), None, &[(1, "ein")])]);
        assert_eq!(crate::format_value(&db, 0x3000, &[0x01]), "Schalter (DID 0x3000): ein");
        // ein Gerät mit, eines ohne Texte: nicht eindeutig
        db.db_dids_setzen(vec![d(Some(0x09), None, &[(1, "ein")]), d(Some(0x46), None, &[])]);
        assert_eq!(crate::format_value(&db, 0x3000, &[0x01]), "Schalter (DID 0x3000): 1.00");
    }

    const BEISPIEL: &str = r#"# Eigene Label-Datei — Vorlage. Alle Texte hier sind selbst formuliert.
# Die P-/C-/B-/U-Codes selbst sind genormt (SAE J2012 / ISO 15031-6);
# die Beschreibungstexte schreibst du in deinen eigenen Worten.

[ecu]
address = 0x01            # Logikadresse (0x01 = Motor, 0x03 = ABS, 0x17 = Kombi …)
name = "Motorsteuergerät"

# --- Fehlercodes: eigene Klartext-Beschreibungen ---
[[dtc]]
code = "P0101"
description = "Luftmassen-/Luftmengenmesser: Signal unplausibel"

[[dtc]]
code = "P0171"
description = "Gemisch zu mager (Bank 1)"

[[dtc]]
code = "P0300"
description = "Verbrennungsaussetzer erkannt (mehrere Zylinder)"

# --- Messwerte: UDS-DID bzw. KWP-Gruppe mit Skalierung ---
# Anzeigewert = Rohwert * factor + offset
[[measuring]]
id = 0xF40C               # Beispiel-DID
name = "Motordrehzahl"
unit = "1/min"
factor = 0.25
offset = 0.0

[[measuring]]
id = 0xF405
name = "Kühlmitteltemperatur"
unit = "°C"
factor = 1.0
offset = -40.0

# --- Codier-Bits mit Abhängigkeiten (Beispiel, erfundene Stellen) ---
# benoetigt:     diese Bits müssen mit an sein ("Byte.Bit")
# schliesst_aus: diese Bits dürfen nicht gleichzeitig an sein
# Der Codier-Helfer warnt, wenn eine Regel verletzt ist.
[[coding]]
byte = 0
bit = 0
name = "Funktion A"

[[coding]]
byte = 0
bit = 1
name = "Zusatz zu A"
benoetigt = ["0.0"]

[[coding]]
byte = 0
bit = 2
name = "Funktion B (nicht zusammen mit A)"
schliesst_aus = ["0.0"]
"#;

    #[test]
    fn label_file_roundtrip_keeps_content() {
        // frühere Beispiel-Datei labels/beispiel.toml (Label-Dateien gibt es nur noch zum Austausch)
        let a = LabelFile::parse(BEISPIEL).unwrap();
        let written = a.to_toml();
        assert!(written.contains("address = 0x01"));
        assert!(written.contains("id = 0xf40c"));
        let b = LabelFile::parse(&written).unwrap();
        assert_eq!(a.ecu.address, b.ecu.address);
        assert_eq!(a.ecu.name, b.ecu.name);
        assert_eq!(a.dtc.len(), b.dtc.len());
        assert_eq!(a.measuring.len(), b.measuring.len());
        for (x, y) in a.measuring.iter().zip(&b.measuring) {
            assert_eq!((x.id, &x.name, &x.unit, x.factor, x.offset), (y.id, &y.name, &y.unit, y.factor, y.offset));
        }
        // Sonderzeichen in Texten werden korrekt maskiert
        let mut c = b.clone();
        c.dtc[0].description = "Text mit \"Anführungszeichen\" und \\ Backslash".into();
        let d = LabelFile::parse(&c.to_toml()).unwrap();
        assert_eq!(d.dtc[0].description, c.dtc[0].description);
    }

    #[test]
    fn skelett_aus_scan() {
        // Aus eigenen Scan-Daten vorbefüllt; nichts erfunden.
        let lf = skelett(0x01, " Motor ", Some(" 03L906022 "), Some(0x7E0), Some(0x7E8));
        assert_eq!(lf.ecu.address, Some(0x01));
        assert_eq!(lf.ecu.name, "Motor");
        assert_eq!(lf.ecu.part.as_deref(), Some("03L906022"));
        assert_eq!((lf.ecu.tx, lf.ecu.rx), (Some(0x7E0), Some(0x7E8)));
        assert!(lf.dtc.is_empty() && lf.measuring.is_empty());
        // leere Teilenummer fällt weg, als TOML wieder einlesbar
        let leer = skelett(0x09, "Bordnetz", Some("  "), None, None);
        assert_eq!(leer.ecu.part, None);
        let wieder = LabelFile::parse(&leer.to_toml()).unwrap();
        assert_eq!(wieder.ecu.address, Some(0x09));

        // Dateinamen
        assert_eq!(dateiname(0x01, "Motor Elektronik"), "01-motor-elektronik");
        assert_eq!(dateiname(0x09, "Zentralelektrik (BCM)"), "09-zentralelektrik-bcm");
        assert_eq!(dateiname(0x17, ""), "17");
    }

    #[test]
    fn fehlertext_mit_steuergeraet() {
        use crate::db::paket::PaketFehler;
        let mut db = LabelDb::default();
        db.db_dtcs.insert("P0304".into(), "Zylinder 4: Verbrennungsaussetzer erkannt".into());
        db.db_dtcs.insert("P1602".into(), "Spannungsversorgung Klemme 30: Spannung zu klein".into());
        let w = crate::db::teile::SgWissen {
            fehler: vec![PaketFehler { code: "P0304".into(), text: "Zylinder 4".into() }, PaketFehler { code: "P1602".into(), text: "Klemme 30 (Motor)".into() }],
            ..Default::default()
        };
        // genormt: allgemeiner Text; herstellerspezifisch: der des Steuergeräts
        assert_eq!(db.dtc_description_geraet("P0304", Some(&w)), Some("Zylinder 4: Verbrennungsaussetzer erkannt"));
        assert_eq!(db.dtc_description_geraet("P1602", Some(&w)), Some("Klemme 30 (Motor)"));
        assert_eq!(db.dtc_description_geraet("P1602", None), Some("Spannungsversorgung Klemme 30: Spannung zu klein"));
        // TP 2.0: Text zur VAG-Nummer vor dem P-Code, sonst der des P-Codes
        db.db_dtcs.insert("00772".into(), "Zylinder 4: Verbrennungsaussetzer (VAG-Nummer)".into());
        assert_eq!(db.kwp_dtc_text("00772", Some("P0304"), None), Some("Zylinder 4: Verbrennungsaussetzer (VAG-Nummer)"));
        assert_eq!(db.kwp_dtc_text("00773", Some("P0304"), None), Some("Zylinder 4: Verbrennungsaussetzer erkannt"));
        assert_eq!(db.kwp_dtc_text("00773", None, None), None);
        // eigener Text gewinnt immer
        db.set_dtc_text("P1602", "mein Text");
        assert_eq!(db.dtc_description_geraet("P1602", Some(&w)), Some("mein Text"));
    }
}
