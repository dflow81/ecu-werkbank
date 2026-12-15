//! Flash-Ablauf: einen [`FlashPlan`] über UDS in ein Steuergerät schreiben.
//!
//! Alles, was ans Auto geht, läuft unter der Freigabe `Aktion::Flashen` (mit Login am
//! Steuergerät). Ablauf nach dem Entwurf: erweiterte Sitzung, Fehlerspeicher und
//! Kommunikation aus, Programmiersitzung, Freischaltung, Fingerprint, je Block Löschen
//! – Download – Prüfsumme, Abhängigkeiten, Neustart, Kontrolle.
//!
//! Sicherheitsregeln:
//! - Jede negative oder ausbleibende Antwort beendet den Ablauf mit `Err`; es wird nie
//!   weitergeschrieben und nie „ok“ ins Protokoll geschrieben.
//! - Ist der Speicher schon (teilweise) gelöscht, wird der Stand im Fahrzeugordner
//!   gespeichert; das Steuergerät bleibt im Bootloader, es wird nichts „aufgeräumt“.
//! - „Antwort folgt“ (NRC 0x78) wird in [`crate::uds::Uds::request`] abgewartet.
//! - Abbruch auf Wunsch gilt nur zwischen zwei Blöcken ([`abbruch_anfordern`]).
//! - Die Spannung wird einmal vor dem Öffnen der Verbindung geprüft. Zusätzlich wird sie
//!   zwischen den Blöcken geprüft, aber nur dort, wo der Adapter sie selbst über die schon
//!   offene Verbindung liefert ([`Transport::spannung`], ELM327 `ATRV` auf demselben Strom —
//!   nie über eine zweite Verbindung, die den Adapter zurücksetzen würde). Eine OBD-Abfrage
//!   auf dem Bus würde die Übertragung stören, darum gibt es sie während des Laufs nicht.
//!   Andere Transporte (J2534/SocketCAN/DoIP) liefern keine laufende Spannung — dort bleibt
//!   es bei der einen Prüfung vor dem Start.

use super::plan::{Block, FlashPlan, Freischaltung, Pruefsumme};
use super::vorpruefung;
use crate::rechte::{self, mit_freigabe, Aktion, Freigabe, Ziel};
use crate::tr;
use crate::transport::{Backend, Transport};
use crate::uds::{self, Uds};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Stand des Ablaufs für die Oberfläche.
#[derive(Debug, Clone, PartialEq)]
pub enum Schritt {
    /// Erweiterte Sitzung, Fehlerspeicher und Kommunikation aus
    Sitzung,
    /// Das Steuergerät steckt vom letzten Abbruch her im Bootloader: Lauf ab der
    /// Freischaltung, die Identitätsprüfung entfällt (die Anwendung fehlt)
    Wiederaufnahme,
    Freischalten,
    Fingerprint,
    Loeschen { block: usize },
    /// `anteil` 0.0 bis 1.0 innerhalb des Blocks
    Senden { block: usize, anteil: f64 },
    Pruefen { block: usize },
    Abhaengigkeiten,
    Neustart,
    Kontrolle,
    Fertig,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Abschluss {
    pub software_vorher: Vec<String>,
    pub software_nachher: Vec<String>,
    pub dauer_s: u64,
    /// Fehler im Fehlerspeicher nach dem Neustart
    pub fehler_danach: usize,
}

/// Abbruch auf Wunsch: wird zwischen zwei Blöcken geprüft.
static ABBRUCH: AtomicBool = AtomicBool::new(false);

/// Bittet den laufenden Ablauf, nach dem aktuellen Block aufzuhören. Das Steuergerät bleibt
/// dann im Bootloader; der Ablauf kann wiederaufgenommen werden.
pub fn abbruch_anfordern() {
    ABBRUCH.store(true, Ordering::SeqCst);
}

/// Was der Ablauf unterwegs über das Steuergerät weiß (für Aufräumen und Abbruchstand).
#[derive(Default)]
struct Zustand {
    software_vorher: Vec<String>,
    /// Fehlerspeicher und Kommunikation sind ausgeschaltet
    kommunikation_aus: bool,
    /// Ab dem ersten Löschen: das Steuergerät hat keine vollständige Software mehr
    speicher_beschaedigt: bool,
    letzter_block: Option<usize>,
    wiederaufnahme: bool,
}

/// Mindestspannung prüfen; ohne Messwert hat die Vorprüfung schon bestätigen lassen.
fn spannung_pruefen(u: Option<f64>) -> Result<()> {
    match u {
        Some(u) if u < vorpruefung::MIN_SPANNUNG => {
            bail!(tr!("Spannung {u} V ist zu niedrig (mindestens 12,5 V) — Ladegerät anschließen.", u = format!("{u:.1}")))
        }
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------- Abbruchstand

#[derive(Serialize, Deserialize)]
struct Stand {
    plan: FlashPlan,
    software_vorher: Vec<String>,
    /// Letzter vollständig geschriebene und geprüfte Block
    letzter_block: Option<usize>,
    fehler: String,
    zeit: u64,
}

fn stand_pfad(key: &str, tx: u16) -> PathBuf {
    let ordner = if key.trim().is_empty() { crate::history::data_dir() } else { crate::vehicle::dir(key) };
    ordner.join(format!("flashstand-{tx:04X}.json"))
}

fn stand_lesen(key: &str, tx: u16) -> Option<Stand> {
    serde_json::from_slice(&std::fs::read(stand_pfad(key, tx)).ok()?).ok()
}

fn stand_speichern(key: &str, st: &Stand) -> Result<()> {
    let pfad = stand_pfad(key, st.plan.ziel.tx);
    if let Some(d) = pfad.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = pfad.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(st)?)?;
    std::fs::rename(&tmp, &pfad)?;
    Ok(())
}

/// Der Plan des letzten abgebrochenen Ablaufs für dieses Fahrzeug und Steuergerät.
pub fn wiederaufnahme_stand(key: &str, tx: u16) -> Option<FlashPlan> {
    stand_lesen(key, tx).map(|s| s.plan)
}

/// Gespeicherten Abbruchstand löschen.
pub fn stand_loeschen(key: &str, tx: u16) {
    let _ = std::fs::remove_file(stand_pfad(key, tx));
}

// ---------------------------------------------------------------- Bausteine

const BLOCK_ZEIT_TESTER_PRESENT: Duration = Duration::from_secs(2);
const WARTEN_NEUSTART: u32 = 40;

fn lesen(uds: &Uds, did: u16) -> Option<String> {
    let d = uds.read_data_by_id(did).ok()?;
    Some(String::from_utf8_lossy(&d).trim_matches(|c: char| c.is_whitespace() || c == '\0').to_string()).filter(|s| !s.is_empty())
}

/// Ergebnis einer Routine: nach der Routinen-ID folgt, falls vorhanden, ein Status (0 = in Ordnung).
fn routine_status(antwort: &[u8], was: &str) -> Result<()> {
    match antwort.get(3) {
        Some(&s) if s != 0 => bail!(tr!("{a}: Steuergerät meldet Status {b}", a = was, b = format!("{s:#04x}"))),
        _ => Ok(()),
    }
}

/// Parameter der Löschroutine: Adresse und Länge (je 4 Byte), wenn der Plan einen Bereich nennt.
fn loesch_daten(b: &Block) -> Vec<u8> {
    match b.loeschen {
        Some((von, bis)) => [von.to_be_bytes(), bis.saturating_sub(von).to_be_bytes()].concat(),
        None => Vec::new(),
    }
}

/// Parameter der Prüfsummen-Routine: die Prüfsumme aus der Datei; ohne Angabe bei
/// unveränderten Blöcken (Format 0) die CRC32 der gesendeten Bytes — so prüft das Gerät,
/// dass genau das angekommen ist, was gesendet wurde. Verschlüsselte/komprimierte Blöcke
/// ohne Angabe: keine Parameter (die Prüfsumme des entpackten Inhalts ist unbekannt).
fn pruef_daten(b: &Block) -> Vec<u8> {
    match &b.pruefsumme {
        Some(Pruefsumme::Crc32(c)) => c.to_be_bytes().to_vec(),
        Some(Pruefsumme::Crc16(c)) => c.to_be_bytes().to_vec(),
        Some(Pruefsumme::Roh(r)) => r.clone(),
        None if b.format == 0 => crate::zip::crc32(&b.daten).to_be_bytes().to_vec(),
        None => Vec::new(),
    }
}

/// Fingerprint: Datum (JJ MM TT, BCD) und Werkstattcode (6 Byte).
fn fingerprint_daten(be: &Backend) -> Result<Vec<u8>> {
    let jetzt = crate::report::now_local();
    let z = |a: usize, b: usize| jetzt.get(a..b).and_then(|t| u8::from_str_radix(t, 16).ok());
    let (Some(tag), Some(monat), Some(jahr)) = (z(0, 2), z(3, 5), z(8, 10)) else { bail!(tr!("Datum für den Fingerprint nicht lesbar")) };
    let code = crate::kwp::werkstattcode_fuer(be)?;
    Ok([&[jahr, monat, tag][..], &code[..]].concat())
}

fn mit_schritt<T>(r: Result<T>, was: String) -> Result<T> {
    r.map_err(|e| e.context(was))
}

// ---------------------------------------------------------------- Ablauf

/// Plan ins Steuergerät schreiben (siehe Modulbeschreibung). `key`: PIN zum Anheben der
/// Stufe (Oberfläche); `None` in der Kommandozeile und der Simulation — dann gilt die
/// aktuelle Sitzung.
pub fn flashen(be: &Backend, plan: &FlashPlan, key: Option<&str>, mut fortschritt: impl FnMut(Schritt)) -> Result<Abschluss> {
    // Vor der ersten Anfrage: ein Plan, den man nicht schreiben darf, wird nie geöffnet.
    plan.ausfuehrbar()?;
    if let Some(pin) = key {
        rechte::anheben(pin)?;
    }
    ABBRUCH.store(false, Ordering::SeqCst);
    let fz = rechte::sitzung::fahrzeug().unwrap_or_default();
    let ziel = Ziel::uds(plan.ziel.tx).im_fahrzeug(&fz).mit_teilenummer(plan.ziel.teilenummer.clone());
    mit_freigabe(Aktion::Flashen, ziel, be.ist_simulation(), true, |fr| ablauf(be, plan, &fz, fr, &mut fortschritt))
}

/// Alles unter der Freigabe: Spannung, Verbindung, Lauf, bei Fehler Abbruchstand bzw. Aufräumen.
fn ablauf(be: &Backend, plan: &FlashPlan, fz: &str, fr: &mut Freigabe, fortschritt: &mut dyn FnMut(Schritt)) -> Result<Abschluss> {
    spannung_pruefen(vorpruefung::spannung(be))?;
    let tp = be.open(plan.ziel.tx, plan.ziel.rx)?;
    let uds = Uds::new(&*tp).mit_tx(plan.ziel.tx);
    let neu = plan.ziel.software_neu.clone().unwrap_or_default();
    let datei = if plan.herkunft.sha256.is_empty() { String::new() } else { format!(" (SHA-256 {})", plan.herkunft.sha256) };
    fr.werte("", &format!("{neu}{datei}"));
    let mut z = Zustand::default();
    let r = lauf_innen(&uds, &*tp, be, plan, fz, &mut z, fortschritt);
    fr.werte(&z.software_vorher.join("/"), &format!("{neu}{datei}"));
    match r {
        Ok(a) => {
            stand_loeschen(fz, plan.ziel.tx);
            Ok(a)
        }
        Err(e) => {
            let text = format!("{e:#}");
            if z.speicher_beschaedigt {
                let st = Stand { plan: plan.clone(), software_vorher: z.software_vorher.clone(), letzter_block: z.letzter_block, fehler: text.clone(), zeit: crate::report::unix_now() };
                if let Err(se) = stand_speichern(fz, &st) {
                    return Err(e.context(tr!("Abbruchstand konnte nicht gespeichert werden: {a}", a = format!("{se:#}"))));
                }
                return Err(e.context(tr!("Steuergerät bleibt im Bootloader — erneut starten, um den Ablauf wiederaufzunehmen")));
            }
            if z.kommunikation_aus {
                // Noch nichts gelöscht: Anwendung ist intakt, Normalbetrieb wiederherstellen (best effort)
                let _ = uds.diagnostic_session(uds::SESSION_DEFAULT);
                let _ = uds.communication_control(0x00, 0x01);
                let _ = uds.dtc_speichern(true);
            }
            Err(e)
        }
    }
}

/// Die Schritte selbst, ohne Freigabe und Aufräumen. Ohne Freigabe im Thread sperrt das
/// Sicherheitsnetz jede schreibende Anfrage.
fn lauf_innen(uds: &Uds, tp: &dyn Transport, be: &Backend, plan: &FlashPlan, fz: &str, z: &mut Zustand, fortschritt: &mut dyn FnMut(Schritt)) -> Result<Abschluss> {
    let start = Instant::now();
    plan.ausfuehrbar()?;
    let tx = plan.ziel.tx;

    // 1+2: erweiterte Sitzung, Fehlerspeicher und Kommunikation aus — oder Wiederaufnahme
    fortschritt(Schritt::Sitzung);
    let sitzung = uds.diagnostic_session(uds::SESSION_EXTENDED);
    // Identität unmittelbar vor allem Schreibenden selbst prüfen — die Vorprüfung kann
    // veraltet sein (andere Verbindung, anderes Fahrzeug). Fehlende Angaben im Plan hat
    // die Vorprüfung bestätigen lassen; ein Widerspruch bricht ab, nichts gesendet.
    let id = sitzung.as_ref().ok().map(|_| vorpruefung::identitaet(uds, plan));
    // Manche Bootloader nehmen 10 03 an, liefern aber keine (oder eine eigene) Kennung. Liegt
    // ein Abbruchstand mit genau diesem Plan vor, ist das die Wiederaufnahme — wie in der
    // Vorprüfung entfällt dann die Identitätsprüfung. Passt die Kennung, gilt der normale Lauf.
    let sitzung = match (sitzung, &id) {
        (Ok(_), Some(b)) if !b.ok && !b.uebergehbar && stand_lesen(fz, tx).is_some_and(|st| st.plan == *plan) => {
            Err(anyhow!(tr!("Kennung im Bootloader nicht lesbar: {a}", a = b.text)))
        }
        (s, _) => s,
    };
    match sitzung {
        Ok(_) => {
            let id = id.unwrap_or_else(|| vorpruefung::identitaet(uds, plan));
            if !id.ok && !id.uebergehbar {
                bail!(tr!("Steuergerät passt nicht zum Plan — nichts geschrieben: {a}", a = id.text));
            }
            z.software_vorher = lesen(uds, 0xF189).into_iter().collect();
            if let Some(id) = plan.routinen.vorbedingungen {
                let r = mit_schritt(uds.routine_control(uds::ROUTINE_START, id, &[]), tr!("Vorbedingungen"))?;
                routine_status(&r, &tr!("Vorbedingungen"))?;
            }
            mit_schritt(uds.dtc_speichern(false), tr!("Fehlerspeicher ausschalten"))?;
            z.kommunikation_aus = true;
            mit_schritt(uds.communication_control(0x03, 0x01), tr!("Kommunikation ausschalten"))?;
        }
        Err(e) => match stand_lesen(fz, tx) {
            Some(st) if st.plan == *plan => {
                z.wiederaufnahme = true;
                z.software_vorher = st.software_vorher;
                z.letzter_block = st.letzter_block;
                z.speicher_beschaedigt = true;
                fortschritt(Schritt::Wiederaufnahme);
            }
            Some(_) => {
                return Err(e.context(tr!("Das Steuergerät steckt von einem früheren Abbruch im Bootloader, aber dieser Plan ist ein anderer — nichts gesendet")));
            }
            None => return Err(e.context(tr!("Steuergerät nimmt die erweiterte Sitzung nicht an"))),
        },
    }

    // 3: Programmiersitzung, Freischaltung
    mit_schritt(uds.diagnostic_session(0x02), tr!("Programmiersitzung"))?;
    fortschritt(Schritt::Freischalten);
    match &plan.freischaltung {
        Freischaltung::Keine => {}
        Freischaltung::Unbekannt => bail!(tr!("Das Freischaltverfahren der Datei ist unbekannt — der Plan kann nicht ausgeführt werden.")),
        Freischaltung::Verfahren { stufe, .. } => {
            let seed = mit_schritt(uds.security_request_seed(*stufe), tr!("Freischaltung (Seed)"))?;
            // Seed nur aus Nullen: Steuergerät ist schon freigeschaltet
            if seed.is_empty() || seed.iter().any(|b| *b != 0) {
                let key = crate::flash::sa2::key_berechnen(&plan.freischaltung, &seed)?;
                mit_schritt(uds.security_send_key(stufe.wrapping_add(1), &key), tr!("Freischaltung (Key)"))?;
            }
        }
    }

    // 4: Fingerprint
    if let Some(did) = plan.routinen.fingerprint {
        fortschritt(Schritt::Fingerprint);
        let d = fingerprint_daten(be)?;
        mit_schritt(uds.write_data_by_id(did, &d), tr!("Fingerprint"))?;
    }

    // 5: Blöcke
    let mut geloescht: Vec<(u32, u32)> = Vec::new();
    // Löschen ohne Bereich heißt bei manchen Geräten „alles löschen“: höchstens einmal je Lauf,
    // sonst verschwinden die schon geschriebenen Blöcke.
    let mut ohne_bereich_geloescht = false;
    let mut zuletzt = Instant::now();
    for (i, b) in plan.bloecke.iter().enumerate() {
        if ABBRUCH.load(Ordering::SeqCst) {
            bail!(tr!("Auf Wunsch abgebrochen (nach Block {n} von {m})", n = i, m = plan.bloecke.len()));
        }
        // Akkuspannung zwischen den Blöcken, nur wenn der Adapter sie über die offene Verbindung
        // selbst misst (ELM327 `ATRV` auf demselben Strom); ohne Messwert nichts tun. Nie
        // `Backend::adapter_spannung`: das öffnete beim ELM327 eine zweite Verbindung.
        if let Some(u) = tp.spannung() {
            spannung_pruefen(Some(u)).context(tr!("Abbruch zwischen den Blöcken"))?;
        }
        // Mehrere Blöcke im selben Löschbereich: nur einmal löschen, sonst verschwindet der vorige
        let schon = match b.loeschen {
            Some((von, bis)) => geloescht.iter().any(|(v, e)| *v <= von && bis <= *e),
            None => ohne_bereich_geloescht,
        };
        if !schon {
            fortschritt(Schritt::Loeschen { block: i });
            // Bis zur Antwort gilt der Speicher als angegriffen; nur eine ausdrückliche Ablehnung
            // (negative Antwort) heißt: nicht gelöscht. Keine Antwort heißt: unklar.
            let vorher = z.speicher_beschaedigt;
            z.speicher_beschaedigt = true;
            let r = uds.routine_control(uds::ROUTINE_START, plan.routinen.loeschen, &loesch_daten(b));
            if r.as_ref().is_err_and(uds::ist_abgelehnt) {
                z.speicher_beschaedigt = vorher;
            }
            let r = mit_schritt(r, tr!("Löschen (Block {n})", n = i + 1))?;
            routine_status(&r, &tr!("Löschen (Block {n})", n = i + 1))?;
            match b.loeschen {
                Some(bereich) => geloescht.push(bereich),
                None => ohne_bereich_geloescht = true,
            }
        }
        let laenge = u32::try_from(b.daten.len()).map_err(|_| anyhow!(tr!("Block {n} ist zu groß", n = i + 1)))?;
        let max = mit_schritt(uds.request_transfer(true, b.adresse, laenge, b.format), tr!("Download anfordern (Block {n})", n = i + 1))?;
        let teil = match max.checked_sub(2) {
            Some(t) if t > 0 => t,
            _ => bail!(tr!("Steuergerät nennt eine unbrauchbare Blocklänge ({a})", a = max)),
        };
        let mut gesendet = 0usize;
        let mut zaehler: u8 = 1;
        for stueck in b.daten.chunks(teil) {
            if zuletzt.elapsed() > BLOCK_ZEIT_TESTER_PRESENT {
                let _ = uds.tester_present();
            }
            mit_schritt(uds.transfer_data(zaehler, stueck), tr!("Senden (Block {n}, ab Byte {a})", n = i + 1, a = gesendet))?;
            zuletzt = Instant::now();
            zaehler = zaehler.wrapping_add(1);
            gesendet += stueck.len();
            fortschritt(Schritt::Senden { block: i, anteil: gesendet as f64 / b.daten.len() as f64 });
        }
        mit_schritt(uds.transfer_exit(), tr!("Download beenden (Block {n})", n = i + 1))?;
        if let Some(id) = plan.routinen.pruefen {
            fortschritt(Schritt::Pruefen { block: i });
            let r = uds.routine_control(uds::ROUTINE_START, id, &pruef_daten(b));
            let was = tr!("Prüfsumme (Block {n})", n = i + 1);
            let r = mit_schritt(r, was.clone())?;
            // Letzte Integritätsprüfung vor dem Neustart: ohne ausdrücklich „in Ordnung“ (Status 0)
            // gilt sie als nicht bestanden — ein fehlendes Status-Byte ist kein Erfolg.
            if r.get(3) != Some(&0) {
                bail!(tr!("Prüfsumme (Block {n}) stimmt nicht — das Steuergerät bleibt im Bootloader", n = i + 1));
            }
        }
        z.letzter_block = Some(i);
    }

    // 6: Abhängigkeiten, Neustart
    if let Some(id) = plan.routinen.abhaengigkeiten {
        fortschritt(Schritt::Abhaengigkeiten);
        let r = mit_schritt(uds.routine_control(uds::ROUTINE_START, id, &[]), tr!("Abhängigkeiten prüfen"))?;
        routine_status(&r, &tr!("Abhängigkeiten prüfen"))?;
    }
    fortschritt(Schritt::Neustart);
    mit_schritt(uds.ecu_reset(uds::RESET_HARD), tr!("Neustart"))?;

    // 7: Kontrolle
    fortschritt(Schritt::Kontrolle);
    let mut nachher = None;
    for versuch in 0..WARTEN_NEUSTART {
        if let Some(s) = lesen(uds, 0xF189) {
            nachher = Some(s);
            break;
        }
        if versuch + 1 < WARTEN_NEUSTART {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    let Some(nachher) = nachher else { bail!(tr!("Steuergerät meldet sich nach dem Neustart nicht zurück")) };
    if let Err(e) = uds.diagnostic_session(uds::SESSION_DEFAULT) {
        return Err(e.context(tr!("Steuergerät bleibt nach dem Neustart im Bootloader")));
    }
    z.speicher_beschaedigt = false;
    z.kommunikation_aus = false;
    mit_schritt(uds.communication_control(0x00, 0x01), tr!("Kommunikation einschalten"))?;
    mit_schritt(uds.dtc_speichern(true), tr!("Fehlerspeicher einschalten"))?;
    if let Some(soll) = plan.ziel.software_neu.as_deref().filter(|s| !s.is_empty()) {
        if soll != nachher {
            bail!(tr!("Nach dem Flashen meldet das Steuergerät Software {a} statt {b}", a = nachher, b = soll));
        }
    }
    let fehler_danach = uds.read_dtcs(uds::WERKSTATT_MASKE).map(|v| v.len()).unwrap_or(0);
    fortschritt(Schritt::Fertig);
    Ok(Abschluss { software_vorher: z.software_vorher.clone(), software_nachher: vec![nachher], dauer_s: start.elapsed().as_secs(), fehler_danach })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flash::plan::{Block, DateiFormat, FlashPlan, Freischaltung, Herkunft, Quelle, Routinen, VerfahrenArt};
    use crate::flash::plan::Ziel as PlanZiel;
    use crate::rechte::{Aktion as Akt, Stufe};
    use crate::sim_flash::{self, Fehler};
    use std::path::PathBuf;

    const BLOCK_ADR: u32 = 0x1000;

    fn daten(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + 3) as u8).collect()
    }

    /// Plan mit einem Block aus drei Teilen (die Simulation nimmt je 0x400 Byte).
    fn plan_mit(frei: Freischaltung, bloecke: Vec<Vec<u8>>) -> FlashPlan {
        let mut adr = BLOCK_ADR;
        let bloecke = bloecke
            .into_iter()
            .map(|d| {
                let b = Block { adresse: adr, daten: d, format: 0, loeschen: None, pruefsumme: None };
                adr += 0x10000;
                b
            })
            .collect();
        FlashPlan {
            ziel: PlanZiel {
                tx: sim_flash::TX,
                rx: sim_flash::RX,
                teilenummer: Some("5Q0000000T".into()),
                hardware: Some("H01".into()),
                software_vorher: vec!["0001".into()],
                software_neu: Some("0002".into()),
            },
            bloecke,
            freischaltung: frei,
            routinen: Routinen { vorbedingungen: None, loeschen: 0xFF00, pruefen: Some(0x0202), abhaengigkeiten: Some(0xFF01), fingerprint: Some(0xF15A) },
            herkunft: Herkunft { datei: PathBuf::from("test.bin"), format: DateiFormat::Bin, sha256: "ab12".into(), quelle: Quelle::Frei },
        }
    }

    fn sa2() -> Freischaltung {
        Freischaltung::Verfahren { stufe: 0x11, art: VerfahrenArt::Sa2, daten: sim_flash::TEST_PROGRAMM.to_vec() }
    }

    fn plan() -> FlashPlan {
        plan_mit(sa2(), vec![daten(0x400 * 2 + 100)])
    }

    const TEILE: usize = 3;

    struct Umgebung {
        _a: std::sync::MutexGuard<'static, ()>,
        _b: std::sync::MutexGuard<'static, ()>,
        _w: Option<crate::rechte::sitzung::TestWache>,
    }

    fn umgebung(mit_sitzung: bool) -> Umgebung {
        let a = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let b = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("vag-flash-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("VAG_DATA_DIR", &dir);
        sim_flash::zuruecksetzen();
        ABBRUCH.store(false, std::sync::atomic::Ordering::SeqCst);
        let w = mit_sitzung.then(|| {
            let w = crate::rechte::sitzung::test_sitzung("F", Stufe::Flashen);
            crate::rechte::fahrzeug_setzen(Some("TESTFZ".into()));
            w
        });
        Umgebung { _a: a, _b: b, _w: w }
    }

    fn sim_vorbereiten(p: &FlashPlan) {
        let alle: Vec<u8> = p.bloecke.iter().flat_map(|b| b.daten.clone()).collect();
        sim_flash::setze_erwartete_crc(Some(crate::zip::crc32(&alle)));
        sim_flash::setze_neue_software("0002");
    }

    fn lauf(p: &FlashPlan) -> (Result<Abschluss>, Vec<Schritt>) {
        let mut s = Vec::new();
        let r = flashen(&Backend::Demo, p, None, |x| s.push(x));
        (r, s)
    }

    #[test]
    fn flash_normal_durch() {
        let _u = umgebung(true);
        let p = plan();
        sim_vorbereiten(&p);
        let (r, schritte) = lauf(&p);
        let a = r.unwrap();
        assert_eq!(a.software_vorher, vec!["0001".to_string()]);
        assert!(a.software_nachher.contains(&"0002".to_string()), "{a:?}");
        let z = sim_flash::zustand();
        assert_eq!(z.software, "0002");
        assert_eq!(z.bloecke_empfangen, TEILE);
        assert_eq!(z.speicher_crc, crate::zip::crc32(&p.bloecke[0].daten));
        assert!(!z.im_bootloader);
        assert_eq!(schritte.first(), Some(&Schritt::Sitzung));
        assert_eq!(schritte.last(), Some(&Schritt::Fertig));
        for s in [Schritt::Freischalten, Schritt::Fingerprint, Schritt::Loeschen { block: 0 }, Schritt::Pruefen { block: 0 }, Schritt::Abhaengigkeiten, Schritt::Neustart, Schritt::Kontrolle] {
            assert!(schritte.contains(&s), "{s:?} fehlt in {schritte:?}");
        }
        assert!(schritte.contains(&Schritt::Senden { block: 0, anteil: 1.0 }), "{schritte:?}");
        assert!(!schritte.contains(&Schritt::Wiederaufnahme));
        assert!(wiederaufnahme_stand("TESTFZ", sim_flash::TX).is_none());
    }

    #[test]
    fn flash_abbruch_speichert_stand() {
        let _u = umgebung(true);
        let p = plan();
        sim_vorbereiten(&p);
        sim_flash::setze_fehler(Fehler::parse("abbruch:1").unwrap());
        let (r, _) = lauf(&p);
        let e = r.unwrap_err();
        assert!(format!("{e:#}").contains("Senden"), "{e:#}");
        assert_eq!(wiederaufnahme_stand("TESTFZ", sim_flash::TX), Some(p.clone()));
        let z = sim_flash::zustand();
        assert!(z.im_bootloader);
        assert_ne!(z.software, "0002");
        // das Protokoll bekommt den Fehlertext, nie „ok“ (mit_freigabe trägt ihn aus dem Err ein)
        assert!(!format!("{e:#}").trim().eq_ignore_ascii_case("ok"));
        stand_loeschen("TESTFZ", sim_flash::TX);
        assert!(wiederaufnahme_stand("TESTFZ", sim_flash::TX).is_none());
    }

    #[test]
    fn wiederaufnahme_schreibt_vollstaendig() {
        let _u = umgebung(true);
        let p = plan();
        sim_vorbereiten(&p);
        sim_flash::setze_fehler(Fehler::parse("abbruch:1").unwrap());
        assert!(lauf(&p).0.is_err());
        let stand = wiederaufnahme_stand("TESTFZ", sim_flash::TX).expect("Stand");
        let (r, schritte) = lauf(&stand);
        let a = r.unwrap();
        assert_eq!(a.software_vorher, vec!["0001".to_string()], "aus dem gespeicherten Stand");
        assert!(a.software_nachher.contains(&"0002".to_string()));
        assert!(schritte.contains(&Schritt::Wiederaufnahme), "{schritte:?}");
        let z = sim_flash::zustand();
        assert_eq!(z.bloecke_empfangen, TEILE, "alle Teile erneut gesendet");
        assert_eq!(z.speicher_crc, crate::zip::crc32(&p.bloecke[0].daten));
        assert_eq!(z.software, "0002");
        assert!(wiederaufnahme_stand("TESTFZ", sim_flash::TX).is_none());
    }

    #[test]
    fn crc_fehler_ist_fehler() {
        let _u = umgebung(true);
        let p = plan();
        sim_vorbereiten(&p);
        sim_flash::setze_fehler(Fehler::parse("crc").unwrap());
        let (r, schritte) = lauf(&p);
        let e = format!("{:#}", r.unwrap_err());
        assert!(e.contains("Prüfsumme"), "{e}");
        let z = sim_flash::zustand();
        assert_eq!(z.software, "0001", "kein Neustart nach falscher Prüfsumme");
        assert_eq!(z.sitzung, 2, "bleibt in der Programmiersitzung (Bootloader)");
        assert!(!schritte.contains(&Schritt::Neustart) && !schritte.contains(&Schritt::Fertig));
        assert!(wiederaufnahme_stand("TESTFZ", sim_flash::TX).is_some());
    }

    #[test]
    fn responsepending_wird_abgewartet() {
        let _u = umgebung(true);
        let p = plan();
        sim_vorbereiten(&p);
        sim_flash::setze_fehler(Fehler::parse("pending").unwrap());
        let (r, _) = lauf(&p);
        r.unwrap();
        assert_eq!(sim_flash::zustand().software, "0002");
        assert_eq!(sim_flash::nachgereicht(), None, "nichts übrig");
    }

    #[test]
    fn ohne_freigabe_kein_byte() {
        let _u = umgebung(false);
        let p = plan();
        sim_vorbereiten(&p);
        // Ohne Freigabe im Thread sperrt das Sicherheitsnetz alles Schreibende — auch hier,
        // wo der innere Ablauf unmittelbar aufgerufen wird.
        let mut z = Zustand::default();
        let tp = Backend::Demo.open(p.ziel.tx, p.ziel.rx).unwrap();
        let uds = Uds::new(&*tp).mit_tx(p.ziel.tx);
        let r = lauf_innen(&uds, &*tp, &Backend::Demo, &p, "TESTFZ", &mut z, &mut |_| {});
        assert!(r.is_err());
        assert!(crate::rechte::ist_gesperrt(&r.unwrap_err()));
        let s = sim_flash::zustand();
        assert_eq!((s.bloecke_empfangen, s.entsperrt), (0, false));
        assert_ne!(s.sitzung, 2, "nie in die Programmiersitzung");
        assert!(!z.speicher_beschaedigt);
    }

    #[test]
    fn falsche_pin_kein_byte() {
        let _u = umgebung(true);
        let p = plan();
        let r = flashen(&Backend::Demo, &p, Some("0000"), |_| {});
        assert!(r.is_err());
        let s = sim_flash::zustand();
        assert_eq!((s.bloecke_empfangen, s.entsperrt, s.sitzung), (0, false, 1));
    }

    #[test]
    fn keine_freischaltung_aber_geraet_verlangt_sie_bricht_sicher_ab() {
        let _u = umgebung(true);
        let p = plan_mit(Freischaltung::Keine, vec![daten(0x400 * 2 + 100)]);
        sim_vorbereiten(&p);
        let (r, schritte) = lauf(&p);
        let e = r.unwrap_err();
        assert!(crate::uds::ist_abgelehnt(&e), "{e:#}");
        assert!(format!("{e:#}").contains("0x33"), "{e:#}");
        let s = sim_flash::zustand();
        assert_eq!((s.bloecke_empfangen, s.entsperrt), (0, false));
        assert!(!schritte.contains(&Schritt::Neustart));
        // Speicher noch nicht gelöscht: kein Wiederaufnahme-Stand nötig
        assert!(wiederaufnahme_stand("TESTFZ", sim_flash::TX).is_none());
        assert_eq!(sim_flash::zustand().software, "0001");
    }

    #[test]
    fn unbekannte_freischaltung_sendet_nichts() {
        let _u = umgebung(true);
        let p = plan_mit(Freischaltung::Unbekannt, vec![daten(10)]);
        let (r, schritte) = lauf(&p);
        assert!(r.is_err());
        assert!(schritte.is_empty());
        assert_eq!(sim_flash::zustand().sitzung, 1);
    }

    #[test]
    fn abbruch_wunsch_nur_zwischen_bloecken() {
        let _u = umgebung(true);
        let p = plan_mit(sa2(), vec![daten(0x400 + 5), daten(50)]);
        sim_flash::setze_neue_software("0002");
        let mut s = Vec::new();
        let r = flashen(&Backend::Demo, &p, None, |x| {
            if x == (Schritt::Pruefen { block: 0 }) {
                abbruch_anfordern();
            }
            s.push(x);
        });
        let e = format!("{:#}", r.unwrap_err());
        assert!(e.contains("abgebrochen"), "{e}");
        // Block 0 wurde vollständig geprüft, Block 1 nie begonnen
        assert!(!s.contains(&Schritt::Loeschen { block: 1 }), "{s:?}");
        assert!(s.contains(&Schritt::Pruefen { block: 0 }));
        assert!(wiederaufnahme_stand("TESTFZ", sim_flash::TX).is_some());
    }

    #[test]
    fn spannung_faellt_waehrend_der_uebertragung() {
        let _u = umgebung(true);
        let p = plan_mit(sa2(), vec![daten(0x400 + 5), daten(50)]);
        sim_flash::setze_neue_software("0002");
        // Vorab über das Backend (noch keine Verbindung offen). Ein zweiter Backend-Wert (9,0 V)
        // würde den Lauf abbrechen, falls der Ablauf zwischen den Blöcken wieder das Backend
        // fragte — das öffnet beim ELM327 eine zweite Verbindung und ist verboten.
        crate::transport::test_adapter_spannung(&[13.2, 9.0]);
        // Zwischen den Blöcken über die offene Verbindung: vor Block 1 ok, vor Block 2 zu niedrig
        crate::transport::test_verbindung_spannung(&[13.1, 11.8]);
        let mut s = Vec::new();
        let r = flashen(&Backend::Demo, &p, None, |x| s.push(x));
        let rest_backend = crate::transport::test_adapter_spannung_rest();
        crate::transport::test_adapter_spannung(&[]);
        crate::transport::test_verbindung_spannung(&[]);
        let e = format!("{:#}", r.unwrap_err());
        assert!(e.contains("zu niedrig"), "{e}");
        assert!(e.contains("11.8") || e.contains("11,8"), "Wert von der offenen Verbindung: {e}");
        assert_eq!(rest_backend, 1, "zwischen den Blöcken nie über das Backend (zweite Verbindung) gemessen");
        assert!(s.contains(&Schritt::Pruefen { block: 0 }) && !s.contains(&Schritt::Loeschen { block: 1 }), "{s:?}");
        assert!(wiederaufnahme_stand("TESTFZ", sim_flash::TX).is_some());
        assert!(!s.contains(&Schritt::Neustart));
    }

    /// Zwei Blöcke ohne Löschbereich: gelöscht wird nur einmal, sonst wäre Block 1 weg.
    #[test]
    fn flash_zwei_bloecke_durch() {
        let _u = umgebung(true);
        let p = plan_mit(sa2(), vec![daten(0x400 + 5), daten(50)]);
        sim_flash::setze_neue_software("0002");
        let (r, schritte) = lauf(&p);
        let a = r.unwrap();
        assert!(a.software_nachher.contains(&"0002".to_string()));
        assert!(schritte.contains(&Schritt::Loeschen { block: 0 }));
        assert!(!schritte.contains(&Schritt::Loeschen { block: 1 }), "ohne Bereich nur einmal löschen: {schritte:?}");
        let z = sim_flash::zustand();
        let alle: Vec<u8> = p.bloecke.iter().flat_map(|b| b.daten.clone()).collect();
        assert_eq!(z.speicher_crc, crate::zip::crc32(&alle), "beide Blöcke stehen im Speicher");
        assert_eq!(z.software, "0002");
    }

    /// Zwei Blöcke mit je eigenem Löschbereich: jeder Bereich wird gelöscht, keiner verliert Daten.
    #[test]
    fn flash_zwei_bloecke_eigene_bereiche() {
        let _u = umgebung(true);
        let mut p = plan_mit(sa2(), vec![daten(0x400 + 5), daten(50)]);
        for b in &mut p.bloecke {
            b.loeschen = Some((b.adresse, b.adresse + 0x1000));
        }
        sim_flash::setze_neue_software("0002");
        let (r, schritte) = lauf(&p);
        r.unwrap();
        assert!(schritte.contains(&Schritt::Loeschen { block: 0 }) && schritte.contains(&Schritt::Loeschen { block: 1 }), "{schritte:?}");
        let alle: Vec<u8> = p.bloecke.iter().flat_map(|b| b.daten.clone()).collect();
        assert_eq!(sim_flash::zustand().speicher_crc, crate::zip::crc32(&alle));
    }

    /// Die Prüfsummen-Routine prüft im Gerät die übertragenen Bytes: ein Fehler auf dem Weg
    /// (hier: Plan behauptet eine andere Prüfsumme) fällt auf, auch ohne Test-Vorgabe.
    #[test]
    fn falsche_pruefsumme_im_plan_faellt_auf() {
        let _u = umgebung(true);
        let mut p = plan();
        p.bloecke[0].pruefsumme = Some(Pruefsumme::Crc32(crate::zip::crc32(&p.bloecke[0].daten) ^ 1));
        sim_flash::setze_neue_software("0002");
        let (r, schritte) = lauf(&p);
        assert!(format!("{:#}", r.unwrap_err()).contains("Prüfsumme"));
        assert!(!schritte.contains(&Schritt::Neustart));
    }

    /// Der Ablauf prüft die Identität selbst — auch wenn die Vorprüfung übersprungen oder
    /// veraltet ist (anderes Gerät, andere Verbindung): kein Byte an ein falsches Gerät.
    #[test]
    fn falsches_geraet_ohne_vorpruefung_kein_byte() {
        let _u = umgebung(true);
        let mut p = plan();
        p.ziel.teilenummer = Some("1K0000000X".into());
        sim_vorbereiten(&p);
        let (r, schritte) = lauf(&p);
        let e = format!("{:#}", r.unwrap_err());
        assert!(e.contains("Teilenummer"), "{e}");
        let z = sim_flash::zustand();
        assert_eq!((z.bloecke_empfangen, z.entsperrt), (0, false));
        assert_ne!(z.sitzung, 2, "nie in die Programmiersitzung");
        assert!(!schritte.contains(&Schritt::Freischalten), "{schritte:?}");
        assert!(wiederaufnahme_stand("TESTFZ", sim_flash::TX).is_none(), "nichts gelöscht");
        // falscher Softwarestand genauso
        let mut q = plan();
        q.ziel.software_vorher = vec!["0099".into()];
        assert!(format!("{:#}", lauf(&q).0.unwrap_err()).contains("Software"));
        assert_eq!(sim_flash::zustand().bloecke_empfangen, 0);
    }

    /// Wiederaufnahme am Bootloader: die Identität ist dort nicht lesbar. Die Vorprüfung meldet
    /// das als bestätigbaren Befund (statt „antwortet nicht“), danach läuft der Plan durch.
    #[test]
    fn wiederaufnahme_besteht_vorpruefung() {
        let _u = umgebung(true);
        let p = plan();
        sim_vorbereiten(&p);
        vorpruefung::sicherung_anlegen(&Backend::Demo, "TESTFZ", sim_flash::TX, sim_flash::RX).unwrap();
        sim_flash::setze_fehler(Fehler::parse("abbruch:1").unwrap());
        assert!(lauf(&p).0.is_err());
        let stand = wiederaufnahme_stand("TESTFZ", sim_flash::TX).expect("Stand");
        assert!(sim_flash::zustand().im_bootloader);
        let mut befunde = vorpruefung::pruefen(&Backend::Demo, &stand);
        let sg = befunde.iter().find(|b| b.punkt == vorpruefung::Punkt::Steuergeraet).unwrap().clone();
        assert!(!sg.ok && sg.uebergehbar, "{sg:?}");
        assert!(sg.text.contains("Wiederaufnahme"), "{sg:?}");
        // bestätigt (wie in Oberfläche/Kommandozeile): bereit
        for b in befunde.iter_mut().filter(|b| b.uebergehbar) {
            b.ok = true;
        }
        assert!(vorpruefung::bereit(&befunde), "{befunde:?}");
        let (r, schritte) = lauf(&stand);
        r.unwrap();
        assert!(schritte.contains(&Schritt::Wiederaufnahme));
        assert_eq!(sim_flash::zustand().software, "0002");
    }

    /// Bootloader, der die erweiterte Sitzung annimmt, aber keine Kennung liefert: mit
    /// gespeichertem Stand desselben Plans geht es als Wiederaufnahme weiter (wie in der
    /// Vorprüfung), statt an der Identitätsprüfung hängenzubleiben.
    #[test]
    fn wiederaufnahme_wenn_bootloader_erweiterte_sitzung_annimmt() {
        let _u = umgebung(true);
        let p = plan();
        sim_vorbereiten(&p);
        sim_flash::setze_fehler(Fehler::parse("abbruch:1,erweitert").unwrap());
        assert!(lauf(&p).0.is_err());
        let stand = wiederaufnahme_stand("TESTFZ", sim_flash::TX).expect("Stand");
        assert!(sim_flash::zustand().im_bootloader);
        let (r, schritte) = lauf(&stand);
        let a = r.unwrap();
        assert!(schritte.contains(&Schritt::Wiederaufnahme), "{schritte:?}");
        assert_eq!(a.software_vorher, vec!["0001".to_string()], "aus dem gespeicherten Stand");
        assert_eq!(sim_flash::zustand().software, "0002");
        assert!(wiederaufnahme_stand("TESTFZ", sim_flash::TX).is_none());
    }

    /// Ohne gespeicherten Stand bleibt es dabei: keine Kennung, kein Schreiben.
    #[test]
    fn bootloader_ohne_stand_schreibt_nichts() {
        let _u = umgebung(true);
        let p = plan();
        sim_vorbereiten(&p);
        sim_flash::setze_fehler(Fehler::parse("abbruch:1,erweitert").unwrap());
        assert!(lauf(&p).0.is_err());
        stand_loeschen("TESTFZ", sim_flash::TX);
        let (r, schritte) = lauf(&p);
        assert!(format!("{:#}", r.unwrap_err()).contains("nichts geschrieben"));
        assert!(!schritte.contains(&Schritt::Freischalten), "{schritte:?}");
    }

    #[test]
    fn pruefsumme_ohne_status_ist_fehler() {
        let _u = umgebung(true);
        let p = plan();
        sim_vorbereiten(&p);
        sim_flash::setze_fehler(Fehler::parse("ohnestatus").unwrap());
        let (r, schritte) = lauf(&p);
        let e = format!("{:#}", r.unwrap_err());
        assert!(e.contains("Prüfsumme"), "{e}");
        assert!(!schritte.contains(&Schritt::Neustart) && !schritte.contains(&Schritt::Fertig));
        assert_eq!(sim_flash::zustand().software, "0001");
        assert!(wiederaufnahme_stand("TESTFZ", sim_flash::TX).is_some());
    }

    #[test]
    fn spannung_zu_niedrig_bricht_ab() {
        assert!(spannung_pruefen(Some(11.9)).is_err());
        assert!(spannung_pruefen(Some(12.6)).is_ok());
        assert!(spannung_pruefen(None).is_ok(), "ohne Messwert hat die Vorprüfung schon bestätigen lassen");
    }

    #[test]
    fn mehrfaches_antwort_folgt_wird_abgewartet() {
        let _u = umgebung(true);
        sim_flash::setze_fehler(Fehler::parse("pending").unwrap());
        let tp = Backend::Demo.open(sim_flash::TX, sim_flash::RX).unwrap();
        let uds = Uds::new(&*tp).mit_tx(sim_flash::TX);
        let mut fr = crate::rechte::Freigabe::test(Akt::Flashen);
        fr.mit_login();
        uds.diagnostic_session(2).unwrap();
        let seed = uds.security_request_seed(0x11).unwrap();
        let key = crate::flash::sa2::key_berechnen(&sa2(), &seed).unwrap();
        uds.security_send_key(0x12, &key).unwrap();
        let r = uds.routine_control(1, 0xFF00, &[]).unwrap();
        assert_eq!(r, vec![0x01, 0xFF, 0x00]);
        drop(fr);
    }
}
