//! Codierungs-Sicherung: Codierung aller Steuergeräte sichern, vergleichen,
//! zurückschreiben.
//!
//! - UDS: Codierung per ReadDataByIdentifier (DID aus dem Label `coding_did`,
//!   sonst 0x0600 = VAG-Codierung). Zurückschreiben per 0x2E mit Kontrolle.
//! - TP 2.0: Die Codierung steckt in der Identifikation (KWP 0x1A 0x9B). Die
//!   Rohdaten werden gesichert; Zurückschreiben ist noch nicht möglich, weil der
//!   Aufbau erst gegen einen Mitschnitt geprüft werden muss.
//!
//! Ablage im Fahrzeugordner: `…/fahrzeuge/<Kennzeichen|VIN>/codierung/<Unix-Zeit>.toml`.


use crate::tr;
use crate::labels::LabelDb;
use crate::transport::Backend;
use crate::uds::Uds;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Standard-DID der VAG-Codierung bei UDS-Steuergeräten.
pub const VAG_CODING_DID: u16 = 0x0600;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CodingEntry {
    pub protocol: String,
    pub address: Option<u16>,
    pub name: String,
    pub tx: u16,
    pub rx: u16,
    /// UDS: DID der Codierung; TP 2.0: keiner
    pub did: Option<u16>,
    pub part: String,
    /// Codierung als Hex (UDS) bzw. Roh-Identifikation (TP 2.0)
    pub data_hex: String,
    #[serde(default)]
    pub note: String,
}

impl CodingEntry {
    pub fn title(&self) -> String {
        let addr = match self.address {
            Some(a) => format!("{a:#04x}"),
            None => format!("ID {:#05x}", self.tx),
        };
        let name = if self.name.is_empty() { self.part.as_str() } else { self.name.as_str() };
        format!("{} {addr} {name}", self.protocol)
    }

    pub fn bytes(&self) -> Vec<u8> {
        parse_hex(&self.data_hex).unwrap_or_default()
    }

    /// Schlüssel für eigene Codiertexte: UDS = Request-CAN-ID, TP 2.0 = 0x200 +
    /// Adresse (die Kanal-IDs von TP 2.0 werden jedes Mal neu ausgehandelt).
    pub fn text_key(&self) -> u16 {
        match (self.protocol.as_str(), self.address) {
            ("TP 2.0", Some(a)) => crate::codiertexte::tp20_key(a as u8),
            _ => self.tx,
        }
    }

    /// Bit-genau anzeigbar: eine echte Codierung (UDS oder TP 2.0 mit 0x0600).
    pub fn hat_codierung(&self) -> bool {
        self.did.is_some() && !self.data_hex.is_empty()
    }

    pub fn can_restore(&self) -> bool {
        self.protocol == "UDS" && self.did.is_some() && !self.data_hex.is_empty()
    }

    fn key(&self) -> String {
        format!("{} {} {:#05x}", self.protocol, self.address.map(|a| format!("{a:#04x}")).unwrap_or_default(), self.tx)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodingBackup {
    pub created: String,
    pub timestamp: u64,
    pub vin: Option<String>,
    pub transport: String,
    /// Fahrzeugordner (siehe crate::vehicle)
    #[serde(default)]
    pub vehicle: String,
    pub entries: Vec<CodingEntry>,
}

pub fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

pub fn parse_hex(s: &str) -> Option<Vec<u8>> {
    let c: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if !c.len().is_multiple_of(2) {
        return None;
    }
    (0..c.len()).step_by(2).map(|i| u8::from_str_radix(&c[i..i + 2], 16).ok()).collect()
}

pub(crate) fn ascii(d: &[u8]) -> String {
    if !d.is_empty() && d.iter().all(|b| (0x20..=0x7E).contains(b)) {
        String::from_utf8_lossy(d).trim().to_string()
    } else {
        String::new()
    }
}

/// Codierung aller erreichbaren Steuergeräte lesen.
pub fn backup(be: &Backend, db: &LabelDb, with_tp20: bool, mut progress: impl FnMut(&str)) -> Result<CodingBackup> {
    let mut entries = Vec::new();
    let mut vin = None;

    let profil = crate::profil::fuer_scan(be);
    let targets = crate::report::uds_targets_mit(be, db, profil.as_ref().map(|p| &p.1));
    for (addr, tx, rx) in targets {
        progress(&tr!("UDS {tx}…", tx = format!("{:#05x}", tx)));
        let Ok(tp) = be.open(tx, rx) else { continue };
        let uds = Uds::new(&*tp);
        if uds.diagnostic_session(crate::uds::SESSION_DEFAULT).is_err() {
            continue;
        }
        let part = ascii(&uds.read_data_by_id(0xF187).unwrap_or_default());
        if vin.is_none() {
            let v = ascii(&uds.read_data_by_id(0xF190).unwrap_or_default());
            if v.len() == 17 {
                vin = Some(v);
            }
        }
        let did = addr.and_then(|a| db.coding_did(a)).unwrap_or(VAG_CODING_DID);
        let (data_hex, note) = match uds.read_data_by_id(did) {
            Ok(d) => (hex(&d), String::new()),
            Err(e) => (String::new(), tr!("Codierung nicht lesbar: {e}", e = e)),
        };
        entries.push(CodingEntry {
            protocol: "UDS".into(),
            address: addr,
            name: addr.and_then(|a| db.ecu_name(a)).unwrap_or("").to_string(),
            tx,
            rx,
            did: Some(did),
            part,
            data_hex,
            note,
        });
    }

    if with_tp20 && be.supports_tp20() {
        let found = match &profil {
            Some((_, p)) => crate::kwp::sweep_addrs(be, &p.tp20, |a| progress(&tr!("TP 2.0 {a}…", a = format!("{:#04x}", a))))?,
            None => crate::kwp::sweep(be, |a| progress(&tr!("TP 2.0 {a}…", a = format!("{:#04x}", a))))?,
        };
        for f in found {
            use crate::kwp::TpCodierung;
            let (did, data_hex, note) = match &f.codierung {
                Some(TpCodierung::Lang(b)) => (Some(crate::kwp::CODING_DID), hex(b), tr!("Codierung über TP 2.0 (Kennung 0x0600); Zurückschreiben noch nicht möglich")),
                Some(TpCodierung::Kurz { wert, .. }) => (None, hex(&f.ident_raw), tr!("Roh-Identifikation, Kurzcodierung: {a}; Zurückschreiben noch nicht möglich", a = format!("{wert:07}"))),
                None => (None, hex(&f.ident_raw), tr!("Roh-Identifikation (enthält die Codierung); Zurückschreiben noch nicht möglich")),
            };
            entries.push(CodingEntry {
                protocol: "TP 2.0".into(),
                address: Some(u16::from(f.address)),
                name: if f.name.is_empty() { f.ident.get(1).cloned().unwrap_or_default() } else { f.name.clone() },
                tx: f.tx,
                rx: f.rx,
                did,
                part: f.ident.first().cloned().unwrap_or_default(),
                data_hex,
                note,
            });
        }
    }

    Ok(CodingBackup {
        created: crate::report::now_local(),
        timestamp: crate::report::unix_now(),
        vin,
        transport: be.describe(),
        vehicle: String::new(),
        entries,
    })
}

/// Codierungs-Ordner eines Fahrzeugs.
pub fn backup_dir(vehicle_key: &str) -> PathBuf {
    crate::vehicle::dir(vehicle_key).join("codierung")
}

/// Sicherung im Ordner ihres Fahrzeugs speichern (`b.vehicle`, sonst über die VIN).
pub fn save(b: &CodingBackup) -> Result<PathBuf> {
    let key = if b.vehicle.is_empty() {
        crate::vehicle::resolve(b.vin.as_deref(), None)?.key
    } else {
        b.vehicle.clone()
    };
    let dir = backup_dir(&key);
    std::fs::create_dir_all(&dir).with_context(|| tr!("Ordner anlegen: {a}", a = dir.display()))?;
    let wunsch = dir.join(format!("{}.toml", b.timestamp));
    // gleicher Zeitstempel: nie eine andere Sicherung überschreiben
    crate::ablage::neu_anlegen(&wunsch, toml::to_string(b)?).with_context(|| tr!("Schreiben: {a}", a = wunsch.display()))
}

pub fn load(path: &Path) -> Result<CodingBackup> {
    let text = crate::ablage::lesen(path).with_context(|| tr!("Lesen: {a}", a = path.display()))?;
    toml::from_str(&text).with_context(|| tr!("Keine gültige Codierungs-Sicherung: {a}", a = path.display()))
}

/// Alle Sicherungen (über alle Fahrzeuge), neueste zuerst.
pub fn list_all() -> Vec<(PathBuf, CodingBackup)> {
    let mut v = Vec::new();
    for veh in crate::vehicle::list() {
        for p in crate::ablage::liste(&backup_dir(&veh.key)) {
            if p.extension().and_then(|e| e.to_str()) == Some("toml") {
                if let Ok(b) = load(&p) {
                    v.push((p, b));
                }
            }
        }
    }
    // neueste zuerst; bei gleichem Zeitstempel die zuletzt gespeicherte
    v.sort_by_key(|(p, b)| std::cmp::Reverse((b.timestamp, crate::ablage::folge(p))));
    v
}

/// Unterschied eines Steuergeräts zwischen zwei Sicherungen.
#[derive(Debug, Clone, PartialEq)]
pub struct CodingChange {
    pub module: String,
    /// Schlüssel der eigenen Codiertexte (siehe [`CodingEntry::text_key`])
    pub tx: u16,
    pub old_hex: String,
    pub new_hex: String,
    /// (Byte, Bit, alt, neu, Name: eigener Text oder Label)
    pub bits: Vec<(usize, u8, bool, bool, String)>,
}

/// DB-Codierlabels zusätzlich zu den lokalen (`LabelDb::coding`), wenn
/// Teilenummer und Adresse bekannt sind; leer, wenn die Teilenummer fehlt.
/// `vdb`: schon offene Fahrzeug-Datenbank (siehe [`compare`] — die wird dort
/// höchstens einmal pro Aufruf geöffnet, nicht einmal je Eintrag).
fn db_coding_labels(vdb: &crate::db::Db, part: &str, protocol: &str, address: u16) -> Vec<crate::labels::Coding> {
    if part.is_empty() {
        return Vec::new();
    }
    let adresse = if protocol == "TP 2.0" {
        crate::db::anzeigenamen::Geraeteadresse::Tp20(address as u8)
    } else {
        crate::db::anzeigenamen::Geraeteadresse::Diagnose(address)
    };
    vdb.anzeigenamen(part, adresse, &[]).map(|a| a.codier_labels()).unwrap_or_default()
}

/// Geänderte Codierungen von `old` nach `new` (nur Steuergeräte in beiden).
pub fn compare(old: &CodingBackup, new: &CodingBackup, db: &LabelDb) -> Vec<CodingChange> {
    let texte = crate::codiertexte::Texte::laden();
    // Fahrzeug-Datenbank höchstens einmal für den ganzen Aufruf öffnen (nicht
    // einmal je geänderten Eintrag) — sonst öffnet sie bei mehreren Änderungen
    // mehrfach pro Oberflächen-Neuzeichnung (siehe Finding 3 der Review).
    let mut vdb: Option<crate::db::Db> = None;
    let mut vdb_versucht = false;
    let mut out = Vec::new();
    for n in &new.entries {
        let Some(o) = old.entries.iter().find(|o| o.key() == n.key()) else { continue };
        if o.data_hex == n.data_hex {
            continue;
        }
        let (ob, nb) = (o.bytes(), n.bytes());
        // Andere Datenart (z. B. alte Sicherung mit Roh-Identifikation, neue mit
        // Codierung): nur beide Stände zeigen
        if o.did != n.did {
            out.push(CodingChange { module: n.title(), tx: n.text_key(), old_hex: o.data_hex.clone(), new_hex: n.data_hex.clone(), bits: Vec::new() });
            continue;
        }
        // Eine Seite nicht lesbar (z. B. Radio gerade beim Hochfahren): keine
        // Bit-Änderungen erfinden, nur beide Stände zeigen
        if ob.is_empty() || nb.is_empty() {
            out.push(CodingChange { module: n.title(), tx: n.text_key(), old_hex: o.data_hex.clone(), new_hex: n.data_hex.clone(), bits: Vec::new() });
            continue;
        }
        let local = n.address.and_then(|a| db.coding(a)).unwrap_or(&[]);
        let mut labels = local.to_vec();
        if let Some(a) = n.address {
            if !vdb_versucht {
                vdb_versucht = true;
                let p = crate::db::standard_pfad();
                if p.exists() {
                    vdb = crate::db::Db::nur_lesen(&p).ok();
                }
            }
            if let Some(d) = &vdb {
                labels.extend(db_coding_labels(d, &n.part, &n.protocol, a));
            }
        }
        let bits = crate::codiertexte::unterschiede(&ob, &nb)
            .into_iter()
            .map(|(i, bit, a, b)| (i, bit, a, b, texte.name(n.text_key(), &labels, i, Some(bit)).unwrap_or_default()))
            .collect();
        out.push(CodingChange { module: n.title(), tx: n.text_key(), old_hex: o.data_hex.clone(), new_hex: n.data_hex.clone(), bits });
    }
    out
}

/// Codierung eines Steuergeräts zurückschreiben und zur Kontrolle neu lesen.
/// Gibt die vorher gelesene Codierung zurück.
/// Einen Eintrag der Sicherung `b` zurückschreiben. Vorher: VIN des Autos und
/// Teilenummer des Steuergeräts mit der Sicherung abgleichen ([`crate::bindung`]);
/// `ohne_abgleich` erlaubt das Schreiben nur, wenn eine Seite fehlt — nie bei
/// einer Abweichung.
pub fn restore(be: &Backend, b: &CodingBackup, e: &CodingEntry, login: Option<&crate::login::Methode>, ohne_abgleich: bool) -> Result<Vec<u8>> {
    use crate::rechte::{mit_freigabe, Aktion, Ziel};
    let ziel = Ziel::uds(e.tx).mit_teilenummer(Some(e.part.clone())).im_fahrzeug(&b.vehicle);
    mit_freigabe(Aktion::Codieren, ziel, be.ist_simulation(), login.is_some(), |f| {
        let vorher = restore_ohne_freigabe(be, b, e, login, ohne_abgleich)?;
        f.werte(&hex(&vorher), &e.data_hex);
        Ok(vorher)
    })
}

/// Wie [`restore`]; braucht eine aktive Freigabe `Codieren`.
fn restore_ohne_freigabe(be: &Backend, b: &CodingBackup, e: &CodingEntry, login: Option<&crate::login::Methode>, ohne_abgleich: bool) -> Result<Vec<u8>> {
    if !e.can_restore() {
        bail!(tr!("{a}: Zurückschreiben ist für diesen Eintrag nicht möglich", a = e.title()));
    }
    let did = e.did.expect("geprüft");
    crate::km::schreiben_erlaubt(did, e.tx)?;
    let want = e.bytes();
    crate::bindung::vin_pruefen(be, crate::bindung::erwartete_vin(b.vin.as_deref(), &b.vehicle).as_deref(), ohne_abgleich)?;
    let tp = be.open(e.tx, e.rx)?;
    let uds = Uds::new(&*tp);
    uds.diagnostic_session(crate::uds::SESSION_DEFAULT)?;
    let teil = uds.read_data_by_id(0xF187).ok().map(|d| ascii(&d)).filter(|t| !t.is_empty());
    crate::bindung::teil_regel(&e.part, teil.as_deref(), ohne_abgleich)?;
    let before = uds.read_data_by_id(did).context(crate::trs!("aktuelle Codierung lesen"))?;
    if before == want {
        return Ok(before);
    }
    crate::spannung::vor_dem_schreiben(be)?;
    uds.diagnostic_session(crate::uds::SESSION_EXTENDED)
        .context(crate::trs!("erweiterte Diagnosesitzung (0x03) abgelehnt"))?;
    let mut w = uds.write_data_by_id(did, &want);
    // Bei „Zugriff verweigert" (oder 0x24): falls ein Login hinterlegt ist, anmelden und erneut schreiben.
    if let (Err(err), Some(m)) = (&w, login) {
        if crate::login::ist_zugriff_verweigert(&format!("{err:#}")) {
            crate::login::anmelden_uds(&uds, m).context(crate::trs!("Login (SecurityAccess) fehlgeschlagen"))?;
            w = uds.write_data_by_id(did, &want);
        }
    }
    if let Err(e) = w {
        if crate::uds::ist_abgelehnt(&e) {
            return Err(e.context(crate::trs!("Schreiben abgelehnt — evtl. ist eine Zugriffsberechtigung (Login/SecurityAccess) nötig (ecu-werkbank login …)")));
        }
        // gesendet, aber keine gültige Antwort: kann geschrieben sein
        return Err(crate::uds::AusgangUnklar(tr!("⚠ Ausgang unklar — die Codierung wurde gesendet, aber nicht bestätigt ({a}). Bitte die Codierung neu lesen.", a = format!("{e:#}"))).into());
    }
    let after = match uds.read_data_by_id(did) {
        Ok(a) => a,
        Err(e) => return Err(crate::uds::AusgangUnklar(tr!("⚠ Ausgang unklar — die Codierung wurde angenommen, das Kontroll-Lesen schlug fehl ({a}). Bitte neu lesen.", a = format!("{e:#}"))).into()),
    };
    if after != want {
        bail!(tr!("⚠ Angenommen, aber Kontrolle weicht ab: gelesen {a} statt {b}", a = hex(&after), b = hex(&want)));
    }
    Ok(before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_compare_restore_on_demo() {
        let be = Backend::Demo;
        let db = LabelDb::default();
        let a = backup(&be, &db, true, |_| {}).unwrap();
        let motor = a.entries.iter().find(|e| e.tx == 0x7E0).unwrap().clone();
        assert!(motor.can_restore());
        assert!(a.entries.iter().any(|e| e.protocol == "TP 2.0" && !e.data_hex.is_empty()));

        // Codierung im Demo-Fahrzeug ändern, dann vergleichen und zurückschreiben
        let mut changed = motor.clone();
        let mut bytes = changed.bytes();
        bytes[0] ^= 0b0000_0100;
        changed.data_hex = hex(&bytes);
        restore(&be, &a, &changed, None, false).unwrap();
        let b = backup(&be, &db, false, |_| {}).unwrap();
        let diff = compare(&a, &b, &db);
        assert_eq!(diff.len(), 1);
        assert_eq!(diff[0].bits.len(), 1);
        assert_eq!((diff[0].bits[0].0, diff[0].bits[0].1), (0, 2));

        // Original wiederherstellen
        restore(&be, &a, &motor, None, false).unwrap();
        let c = backup(&be, &db, false, |_| {}).unwrap();
        assert!(compare(&a, &c, &db).is_empty());
    }

    #[test]
    fn restore_nur_ans_richtige_auto_und_steuergeraet() {
        let _s = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::sim::reset();
        let be = Backend::Demo;
        let db = LabelDb::default();
        let a = backup(&be, &db, false, |_| {}).unwrap();
        let mut motor = a.entries.iter().find(|e| e.tx == 0x7E0).unwrap().clone();
        assert!(!motor.part.is_empty(), "Simulation liefert eine Teilenummer");
        let mut bytes = motor.bytes();
        bytes[0] ^= 0x04;
        motor.data_hex = hex(&bytes);
        let vorher = crate::sim::schreibanfragen();
        // anderes Auto: Abbruch, auch mit „ohne Abgleich“
        let mut fremd = a.clone();
        fremd.vin = Some("WVWZZZ1KZAW999999".into());
        let e = restore(&be, &fremd, &motor, None, true).unwrap_err();
        assert!(!crate::bindung::ist_nicht_pruefbar(&e), "{e:#}");
        // anderes Steuergerät (Teilenummer): Abbruch
        let mut anders = motor.clone();
        anders.part = "1K0907115XX".into();
        assert!(restore(&be, &a, &anders, None, true).is_err());
        // Sicherung ohne VIN: nur mit ausdrücklicher Bestätigung
        let mut ohne = a.clone();
        ohne.vin = None;
        ohne.vehicle = "kein-vin-ordner".into();
        let e = restore(&be, &ohne, &motor, None, false).unwrap_err();
        assert!(crate::bindung::ist_nicht_pruefbar(&e), "{e:#}");
        assert_eq!(crate::sim::schreibanfragen(), vorher, "abgelehnt heißt: nichts gesendet");
        restore(&be, &ohne, &motor, None, true).unwrap();
        assert_eq!(crate::sim::schreibanfragen(), vorher + 1);
        crate::sim::reset();
    }

    #[test]
    fn compare_ergaenzt_db_namen_wenn_lokale_labels_leer() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("vag-coding-db-namen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::env::set_var("VAG_DATA_DIR", &d);
        let db = crate::db::Db::oeffnen(&crate::db::standard_pfad()).unwrap();
        let p = crate::db::paket::Datenpaket::aus_text(
            "[quelle]\nname = \"Test\"\n[[hersteller]]\nname = \"Volkswagen\"\n\
             [[hersteller.steuergeraet]]\nadresse = 1\nname = \"SG\"\nteilenummer = \"DEMOTEIL1\"\n\
             codierung = [{ byte = 0, bit = 1, name = \"DB-Name\" }]\n",
            false,
        )
        .unwrap();
        db.paket_importieren(&p, crate::db::QuellArt::User).unwrap();
        drop(db);

        let entry = |hex: &str| CodingEntry {
            protocol: "UDS".into(),
            address: Some(1),
            name: String::new(),
            tx: 0x7E0,
            rx: 0x7E8,
            did: Some(0x0600),
            part: "DEMOTEIL1".into(),
            data_hex: hex.into(),
            note: String::new(),
        };
        let backup_eins = |e: CodingEntry| CodingBackup { created: String::new(), timestamp: 0, vin: None, transport: String::new(), vehicle: String::new(), entries: vec![e] };
        let old = backup_eins(entry("00"));
        let new = backup_eins(entry("02"));
        let diff = compare(&old, &new, &LabelDb::default());
        assert_eq!(diff.len(), 1);
        assert_eq!(diff[0].bits.len(), 1);
        assert_eq!(diff[0].bits[0].4, "DB-Name", "{:?}", diff[0].bits);

        // ältere Sicherung ohne Adresse: unverändertes Verhalten (nur lokale
        // Labels, hier leer — Name bleibt leer statt abzustürzen)
        let ohne_adresse = |hex: &str| CodingEntry { address: None, ..entry(hex) };
        let old2 = backup_eins(ohne_adresse("00"));
        let new2 = backup_eins(ohne_adresse("02"));
        let diff2 = compare(&old2, &new2, &LabelDb::default());
        assert_eq!(diff2.len(), 1);
        assert_eq!(diff2[0].bits[0].4, "");

        // lokales Label UND DB-Label für dieselbe Stelle: das lokale gewinnt
        let lf = crate::labels::LabelFile::parse(
            "[ecu]\naddress = 1\nname = \"SG\"\n\
             [[coding]]\nbyte = 0\nbit = 1\nname = \"Lokal-Name\"\n",
        )
        .unwrap();
        let lokal = LabelDb::aus_dateien(vec![lf]);
        let diff3 = compare(&old, &new, &lokal);
        assert_eq!(diff3.len(), 1);
        assert_eq!(diff3[0].bits[0].4, "Lokal-Name", "{:?}", diff3[0].bits);

        std::env::remove_var("VAG_DATA_DIR");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn restore_mit_login_auf_geschuetzter_did() {
        let _s = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::sim::reset();
        let be = Backend::Demo;
        // geschützte Demo-Kennung (nur Simulation): Schreiben erst nach Login
        let e = CodingEntry {
            protocol: "UDS".into(),
            address: None,
            name: String::new(),
            tx: 0x7E0,
            rx: 0x7E8,
            did: Some(crate::sim::DEMO_LOGIN_DID),
            part: String::new(),
            data_hex: "AB CD".into(),
            note: String::new(),
        };
        // ohne Login: abgelehnt
        let b = CodingBackup { created: String::new(), timestamp: 0, vin: None, transport: String::new(), vehicle: String::new(), entries: vec![] };
        assert!(restore(&be, &b, &e, None, true).is_err());
        // mit SA2-Login: klappt
        let m = crate::login::Methode::Sa2 { level: 3, bytecode: hex(&crate::sim::DEMO_SA2) };
        let before = restore(&be, &b, &e, Some(&m), true).unwrap();
        assert_eq!(before, vec![0x00, 0x00]);
        crate::sim::reset();
    }
}
