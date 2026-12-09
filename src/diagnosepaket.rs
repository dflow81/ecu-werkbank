//! Diagnose-Paket: am Auto ohne Internet alles einsammeln, was man später zum
//! Auswerten und zum Verbessern von ECUWerkbank braucht — **nur lesen**.
//!
//! Ein Ordner (und daneben dieselben Dateien als ZIP) mit:
//! - `LIESMICH.md` — Übersicht: wann, welches Auto, welche Schritte, was fehlte
//! - `protokoll.txt` — jeder Schritt mit Uhrzeit (auch Unix-Zeit, passend zum
//!   Mitschnitt), Dauer und vollständiger Fehlermeldung
//! - `mitschnitt.log` — der ganze CAN-Verkehr während des Pakets (candump -L,
//!   nur SocketCAN) und `mitschnitt-klartext.txt`
//! - Scan (Text, TOML, PDF), Verbauliste, OBD, Softwarestände, Codierung
//! - gründlich: je UDS-Steuergerät alle lesbaren Kennungen (Standard- und
//!   erweiterte Sitzung) mit den Ablehnungsgründen der übrigen, Fehlerspeicher
//!   roh; je TP-2.0-Steuergerät Identifikation roh, alle Messwertblöcke und die
//!   Kennungen über 0x22
//! - Auftrag (`auftrag.toml`): gezielte Abfragen, die vorher jemand
//!   aufgeschrieben hat — nur lesende Dienste, alles andere wird abgelehnt,
//!   bevor überhaupt etwas gesendet wird.
//!
//! Das Paket schreibt nichts in die Fahrzeugdaten (keine Historie, keine
//! Sicherungen) — es ist ein eigenständiger Stand. Die Dateien im Paket sind
//! absichtlich fest auf Deutsch (gleiches Format für die Auswertung, egal
//! welche Sprache eingestellt ist); Meldungen an den Nutzer werden übersetzt.

use crate::labels::LabelDb;
use crate::transport::Backend;
use crate::tr;
use crate::uds::{Abgelehnt, Uds};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Kennungsbereiche für den Suchlauf je UDS-Steuergerät (Standardsitzung):
/// Codierung/Anpassung (VAG 0x0100–0x0FFF), Anpassungen/Verbauliste
/// (0x2000–0x2FFF), Identifikation (0xF100–0xF1FF), OBD-Kennungen (0xF400–0xF4FF).
pub const UDS_BEREICHE: &[(u16, u16)] = &[(0x0100, 0x0FFF), (0x2000, 0x2FFF), (0xF100, 0xF1FF), (0xF400, 0xF4FF)];
/// In der erweiterten Sitzung (0x03) noch einmal — nur die Kennungen, die in der
/// Standardsitzung nicht lesbar waren.
pub const UDS_BEREICHE_ERWEITERT: &[(u16, u16)] = &[(0x0100, 0x0FFF), (0x2000, 0x2FFF)];
/// So viele Anfragen hintereinander ohne jede Antwort: Steuergerät gilt als weg.
const MAX_STUMM: u32 = 8;
/// Höchstdauer des Suchlaufs je Steuergerät und Sitzung.
const MAX_SUCHLAUF: Duration = Duration::from_secs(8 * 60);

/// Was gesammelt werden soll.
#[derive(Debug, Clone, Default)]
pub struct Optionen {
    /// Was ist los mit dem Auto? (Freitext, kommt in `notiz.txt`)
    pub notiz: String,
    /// Tachostand
    pub km: Option<u32>,
    /// Kennungs-Suchlauf, Messwertblöcke, TP-2.0-Kennungen (dauert länger)
    pub gruendlich: bool,
    /// Gezielte Abfragen
    pub auftrag: Option<Auftrag>,
    /// Ordner, in dem der Paketordner angelegt wird
    pub ziel: PathBuf,
    /// CAN-Schnittstelle für den Mitschnitt (bei SocketCAN)
    pub iface: Option<String>,
}

/// Fertiges Paket.
#[derive(Debug, Clone)]
pub struct Paket {
    pub ordner: PathBuf,
    pub zip: Option<PathBuf>,
    /// (Schritt, ok, Kurztext)
    pub schritte: Vec<(String, bool, String)>,
    pub abgebrochen: bool,
}

impl Paket {
    pub fn zusammenfassung(&self) -> String {
        let ok = self.schritte.iter().filter(|s| s.1).count();
        let mut t = tr!("{a} von {b} Schritten ohne Fehler.", a = ok, b = self.schritte.len());
        if self.abgebrochen {
            t += &tr!(" Abgebrochen — das Paket enthält, was bis dahin gelesen war.");
        }
        t
    }
}

/// Standardordner für Pakete: `<Datenordner>/diagnosepakete`.
pub fn standard_ziel() -> PathBuf {
    crate::history::data_dir().join("diagnosepakete")
}

// ---------------------------------------------------------------------------
// Auftrag
// ---------------------------------------------------------------------------

/// Gezielte Abfragen aus einer TOML-Datei.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Auftrag {
    #[serde(default)]
    pub titel: String,
    #[serde(default, rename = "schritt")]
    pub schritte: Vec<AuftragSchritt>,
}

/// Ein Schritt des Auftrags. Zahlen dürfen als `"0x714"` oder `"714"` (hex) stehen.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "art", rename_all = "kebab-case", deny_unknown_fields)]
pub enum AuftragSchritt {
    /// UDS-Kennungen lesen: einzelne und/oder ein Bereich
    UdsKennungen {
        tx: String,
        rx: String,
        #[serde(default)]
        kennungen: Vec<String>,
        von: Option<String>,
        bis: Option<String>,
        /// "0x01" (Standard) oder "0x03" (erweitert)
        sitzung: Option<String>,
        #[serde(default)]
        notiz: String,
    },
    /// Eine rohe UDS-Anfrage (nur lesende Dienste), z. B. "19 02 FF"
    UdsAnfrage {
        tx: String,
        rx: String,
        anfrage: String,
        sitzung: Option<String>,
        #[serde(default)]
        notiz: String,
    },
    /// Speicher lesen (UDS ReadMemoryByAddress 0x23, nur lesen) — Abbild als .bin im Paket
    UdsSpeicher {
        tx: String,
        rx: String,
        /// Startadresse (hex, bis 32 Bit)
        von: String,
        /// Länge in Byte (höchstens 1 MiB)
        laenge: u32,
        /// Bytes je Anfrage (Standard 128)
        block: Option<u16>,
        sitzung: Option<String>,
        #[serde(default)]
        notiz: String,
    },
    /// Rohe KWP2000-Anfragen über TP 2.0 im selben Kanal, z. B. ["1A 9B", "22 06 00"]
    Tp20Anfrage {
        adresse: String,
        anfragen: Vec<String>,
        #[serde(default)]
        notiz: String,
    },
    /// Messwertblöcke eines TP-2.0-Steuergeräts, mehrmals hintereinander
    Tp20Bloecke {
        adresse: String,
        bloecke: Vec<u8>,
        #[serde(default = "eins")]
        wiederholen: u32,
        #[serde(default)]
        abstand_ms: u64,
        #[serde(default)]
        notiz: String,
    },
    /// OBD-II-Werte (Mode 01) eine Zeit lang aufzeichnen
    ObdLive {
        pids: Vec<String>,
        sekunden: u64,
        #[serde(default)]
        notiz: String,
    },
    /// Anweisung an den Menschen (z. B. „Motor starten“ oder „jetzt mit dem
    /// Werkstattgerät die Codierung öffnen“). Das Programm wartet und bleibt
    /// solange vom Bus — der Mitschnitt läuft weiter.
    Hinweis {
        text: String,
        #[serde(default = "fuenf_minuten")]
        sekunden: u64,
    },
}

fn eins() -> u32 {
    1
}
fn fuenf_minuten() -> u64 {
    300
}

/// Hex-Zahl: "0x714", "714", "0714".
pub fn hex_zahl(s: &str) -> Result<u16> {
    let t = s.trim();
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    u16::from_str_radix(t, 16).map_err(|_| anyhow::anyhow!(tr!("keine Hex-Zahl: „{a}“", a = s)))
}

/// Hex-Zahl bis 32 Bit (Speicheradressen).
pub fn hex_zahl32(s: &str) -> Result<u32> {
    let t = s.trim();
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    u32::from_str_radix(t, 16).map_err(|_| anyhow::anyhow!(tr!("keine Hex-Zahl: „{a}“", a = s)))
}

/// Hex-Bytes: "19 02 FF", "1902FF".
pub fn hex_bytes(s: &str) -> Result<Vec<u8>> {
    let t: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if t.is_empty() || !t.len().is_multiple_of(2) {
        bail!(tr!("keine Hex-Bytes: „{a}“", a = s));
    }
    (0..t.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&t[i..i + 2], 16).map_err(|_| anyhow::anyhow!(tr!("keine Hex-Bytes: „{a}“", a = s))))
        .collect()
}

/// Ist diese UDS-Anfrage nur lesend? Erlaubt: Sitzung 0x01/0x03, Fehlerspeicher
/// lesen (0x19), Kennung lesen (0x22), Tester Present (0x3E).
pub fn uds_nur_lesen(req: &[u8]) -> bool {
    match req {
        [0x10, 0x01 | 0x03] => true,
        [0x19, ..] if req.len() >= 2 => true,
        [0x22, rest @ ..] => !rest.is_empty() && rest.len().is_multiple_of(2),
        [0x3E, 0x00] => true,
        _ => false,
    }
}

/// Ist diese KWP2000-Anfrage (TP 2.0) nur lesend? Erlaubt: Sitzung 0x89,
/// Identifikation (0x1A), Messwertblock (0x21), Kennung (0x22), Fehlerspeicher
/// und Umgebungsbedingungen (0x12, 0x17, 0x18), Tester Present (0x3E).
pub fn kwp_nur_lesen(req: &[u8]) -> bool {
    match req {
        [0x10, 0x89] => true,
        [0x1A, _] | [0x21, _] | [0x22, _, _] => true,
        [0x12, ..] | [0x17, ..] | [0x18, ..] => req.len() >= 2,
        [0x3E, ..] => true,
        _ => false,
    }
}

impl Auftrag {
    pub fn laden(p: &Path) -> Result<Self> {
        let t = std::fs::read_to_string(p).with_context(|| tr!("{a} lesen", a = p.display()))?;
        let a: Auftrag = toml::from_str(&t).with_context(|| tr!("Auftrag {a} ist kein gültiges TOML", a = p.display()))?;
        a.pruefen()?;
        Ok(a)
    }

    /// Alles vorher prüfen: unbekannte Werte oder schreibende Dienste → nichts wird gesendet.
    pub fn pruefen(&self) -> Result<()> {
        for (i, s) in self.schritte.iter().enumerate() {
            let n = i + 1;
            let r: Result<()> = (|| {
                match s {
                    AuftragSchritt::UdsKennungen { tx, rx, kennungen, von, bis, sitzung, .. } => {
                        hex_zahl(tx)?;
                        hex_zahl(rx)?;
                        for k in kennungen {
                            hex_zahl(k)?;
                        }
                        match (von, bis) {
                            (Some(a), Some(b)) => {
                                if hex_zahl(b)? < hex_zahl(a)? {
                                    bail!(tr!("„bis“ ist kleiner als „von“"));
                                }
                            }
                            (None, None) if kennungen.is_empty() => bail!(tr!("weder Kennungen noch Bereich")),
                            (None, None) => {}
                            _ => bail!(tr!("„von“ und „bis“ nur zusammen")),
                        }
                        sitzung_pruefen(sitzung.as_deref())?;
                    }
                    AuftragSchritt::UdsAnfrage { tx, rx, anfrage, sitzung, .. } => {
                        hex_zahl(tx)?;
                        hex_zahl(rx)?;
                        if !uds_nur_lesen(&hex_bytes(anfrage)?) {
                            bail!(tr!("„{a}“ ist kein nur lesender UDS-Dienst", a = anfrage));
                        }
                        sitzung_pruefen(sitzung.as_deref())?;
                    }
                    AuftragSchritt::UdsSpeicher { tx, rx, von, laenge, block, sitzung, .. } => {
                        hex_zahl(tx)?;
                        hex_zahl(rx)?;
                        hex_zahl32(von)?;
                        if *laenge == 0 || *laenge > 1 << 20 || block.is_some_and(|b| b == 0 || b > 4095) {
                            bail!(tr!("Länge außerhalb 1 Byte–1 MiB oder Block außerhalb 1–4095"));
                        }
                        sitzung_pruefen(sitzung.as_deref())?;
                    }
                    AuftragSchritt::Tp20Anfrage { adresse, anfragen, .. } => {
                        tp20_adresse(adresse)?;
                        for a in anfragen {
                            if !kwp_nur_lesen(&hex_bytes(a)?) {
                                bail!(tr!("„{a}“ ist kein nur lesender KWP-Dienst", a = a));
                            }
                        }
                    }
                    AuftragSchritt::Tp20Bloecke { adresse, bloecke, wiederholen, .. } => {
                        tp20_adresse(adresse)?;
                        if bloecke.is_empty() || *wiederholen == 0 || *wiederholen > 10_000 {
                            bail!(tr!("Blöcke fehlen oder Wiederholungen außerhalb 1–10000"));
                        }
                    }
                    AuftragSchritt::ObdLive { pids, sekunden, .. } => {
                        for p in pids {
                            obd_pid(p)?;
                        }
                        if pids.is_empty() || *sekunden == 0 || *sekunden > 3600 {
                            bail!(tr!("PIDs fehlen oder Dauer außerhalb 1–3600 s"));
                        }
                    }
                    AuftragSchritt::Hinweis { text, sekunden } => {
                        if text.trim().is_empty() || *sekunden == 0 || *sekunden > 3600 {
                            bail!(tr!("Text fehlt oder Dauer außerhalb 1–3600 s"));
                        }
                    }
                }
                Ok(())
            })();
            r.with_context(|| tr!("Auftrag, Schritt {n}", n = n))?;
        }
        Ok(())
    }
}

fn sitzung_pruefen(s: Option<&str>) -> Result<u8> {
    match s.map(hex_zahl).transpose()? {
        None | Some(0x01) => Ok(0x01),
        Some(0x03) => Ok(0x03),
        Some(x) => bail!(tr!("Sitzung {a} nicht erlaubt (nur 0x01 oder 0x03)", a = format!("{x:#04x}"))),
    }
}

fn tp20_adresse(s: &str) -> Result<u8> {
    let a = hex_zahl(s)?;
    if !(0x01..=0x7F).contains(&a) {
        bail!(tr!("TP-2.0-Adresse {a} außerhalb 0x01–0x7F", a = s));
    }
    Ok(a as u8)
}

fn obd_pid(s: &str) -> Result<u8> {
    let p = hex_zahl(s)?;
    u8::try_from(p).map_err(|_| anyhow::anyhow!(tr!("PID {a} zu groß", a = s)))
}

// ---------------------------------------------------------------------------
// Protokoll und Mitschnitt
// ---------------------------------------------------------------------------

struct Protokoll {
    datei: std::fs::File,
    t0: Instant,
}

impl Protokoll {
    fn zeile(&mut self, text: &str) {
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
        for (i, z) in text.lines().enumerate() {
            let _ = if i == 0 {
                writeln!(self.datei, "[{:>8.1} s | {unix:.3}] {z}", self.t0.elapsed().as_secs_f64())
            } else {
                writeln!(self.datei, "{:>27}{z}", "")
            };
        }
        let _ = self.datei.flush();
    }
}

/// Roh-Mitschnitt im eigenen Thread (eigener CAN-Socket; sieht auch die
/// eigenen Anfragen, weil SocketCAN sie an andere Sockets zurückspiegelt).
struct Mitschnitt {
    stopp: Arc<AtomicBool>,
    faden: std::thread::JoinHandle<Result<usize>>,
}

impl Mitschnitt {
    fn starten(iface: &str, datei: &Path) -> Result<Self> {
        use crate::can::{CanSocket, EmbeddedFrame, Id, Socket};
        let sock = CanSocket::open(iface).with_context(|| tr!("CAN-Interface '{iface}' öffnen", iface = iface))?;
        sock.set_read_timeout(Duration::from_millis(200))?;
        let mut w = std::io::BufWriter::new(std::fs::File::create(datei)?);
        let stopp = Arc::new(AtomicBool::new(false));
        let s2 = stopp.clone();
        let iface = iface.to_string();
        let faden = std::thread::spawn(move || -> Result<usize> {
            let mut n = 0usize;
            let mut geschrieben = Instant::now();
            while !s2.load(Ordering::Relaxed) {
                if geschrieben.elapsed() >= Duration::from_secs(1) {
                    w.flush()?;
                    geschrieben = Instant::now();
                }
                let f = match sock.read_frame() {
                    Ok(f) => f,
                    Err(e) if crate::canlog::nur_pause(&e) => continue,
                    // Adapter weg: beenden statt ins Leere lesen
                    Err(_) => break,
                };
                let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
                let id = match f.id() {
                    Id::Standard(s) => u32::from(s.as_raw()),
                    Id::Extended(e) => e.as_raw(),
                };
                writeln!(w, "{}", crate::canlog::format_line(t, &iface, id, f.data()))?;
                n += 1;
            }
            w.flush()?;
            Ok(n)
        });
        Ok(Self { stopp, faden })
    }

    fn beenden(self) -> Result<usize> {
        self.stopp.store(true, Ordering::Relaxed);
        self.faden.join().map_err(|_| anyhow::anyhow!("Mitschnitt-Thread abgestürzt"))?
    }
}

// ---------------------------------------------------------------------------
// Ablauf
// ---------------------------------------------------------------------------

/// Rückmeldungen an die Oberfläche.
pub trait Begleiter {
    /// Kurzer Fortschrittstext
    fn fortschritt(&mut self, text: &str);
    /// Anweisung an den Menschen; blockiert, bis bestätigt oder `max` vorbei.
    /// `true` = bestätigt, `false` = Zeit abgelaufen.
    fn hinweis(&mut self, text: &str, max: Duration) -> bool;
}

struct Lauf<'a> {
    ordner: PathBuf,
    log: Protokoll,
    schritte: Vec<(String, bool, String)>,
    abbruch: &'a AtomicBool,
}

impl Lauf<'_> {
    fn datei(&self, name: &str, inhalt: impl AsRef<[u8]>) -> Result<()> {
        let p = self.ordner.join(name);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&p, inhalt).with_context(|| tr!("Schreiben: {a}", a = p.display()))
    }

    fn abgebrochen(&self) -> bool {
        self.abbruch.load(Ordering::Relaxed)
    }

    /// Einen Schritt ausführen, Ergebnis und Dauer protokollieren. Fehler brechen das Paket nicht ab.
    fn schritt<T>(&mut self, name: &str, b: &mut dyn Begleiter, f: impl FnOnce(&mut Self, &mut dyn Begleiter) -> Result<(T, String)>) -> Option<T> {
        if self.abgebrochen() {
            return None;
        }
        b.fortschritt(name);
        self.log.zeile(&format!("=== {name}"));
        let t = Instant::now();
        let r = f(self, b);
        let dauer = t.elapsed().as_secs_f64();
        match r {
            Ok((v, kurz)) => {
                self.log.zeile(&format!("    ok nach {dauer:.1} s: {kurz}"));
                self.schritte.push((name.to_string(), true, kurz));
                Some(v)
            }
            Err(e) => {
                let t = format!("{e:#}");
                self.log.zeile(&format!("    FEHLER nach {dauer:.1} s: {t}"));
                self.schritte.push((name.to_string(), false, t));
                None
            }
        }
    }
}

fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

fn ascii(d: &[u8]) -> String {
    d.iter().map(|&b| if (0x20..0x7F).contains(&b) { b as char } else { '.' }).collect()
}

/// Dateiname aus einem Gerätenamen — nur ASCII (Umlaute im ZIP machen unter Windows Ärger).
fn sauber(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| match c {
            'ä' => "ae".to_string(),
            'ö' => "oe".to_string(),
            'ü' => "ue".to_string(),
            'Ä' => "Ae".to_string(),
            'Ö' => "Oe".to_string(),
            'Ü' => "Ue".to_string(),
            'ß' => "ss".to_string(),
            c if c.is_ascii_alphanumeric() => c.to_string(),
            _ => "-".to_string(),
        })
        .collect::<String>()
        .split('-')
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    t.chars().take(40).collect()
}

/// Gehört das Auto laut Fahrgestellnummer sicher zu einer anderen Marke als
/// dem VW-Konzern? Unbekannte oder nicht lesbare Nummer: nein (wie bisher).
fn fremd_marke(vin: Option<&str>) -> bool {
    vin.and_then(crate::marken::aus_vin).is_some_and(|m| !crate::marken::ist_vw_konzern(m))
}

/// Das Paket erstellen. `abbruch` beendet nach dem laufenden Teilschritt;
/// alles bis dahin Gelesene bleibt im Paket.
pub fn erstellen(be: &Backend, db: &LabelDb, opt: &Optionen, b: &mut dyn Begleiter, abbruch: &AtomicBool) -> Result<Paket> {
    if let Some(a) = &opt.auftrag {
        a.pruefen()?;
    }
    b.fortschritt(&tr!("Fahrgestellnummer …"));
    let vin = crate::profil::quick_vin(be);
    let name = crate::vehicle::stamped(&format!("diagnosepaket-{}", vin.as_deref().map(sauber).unwrap_or_else(|| "unbekannt".into())), "zip");
    let ordner = opt.ziel.join(name.trim_end_matches(".zip"));
    std::fs::create_dir_all(&ordner).with_context(|| tr!("Ordner anlegen: {a}", a = ordner.display()))?;
    let log = Protokoll { datei: std::fs::File::create(ordner.join("protokoll.txt"))?, t0: Instant::now() };
    let mut l = Lauf { ordner: ordner.clone(), log, schritte: Vec::new(), abbruch };
    l.log.zeile(&format!("Diagnose-Paket ECUWerkbank {} — {}", env!("CARGO_PKG_VERSION"), crate::report::now_local()));
    l.log.zeile(&format!("Verbindung: {}", be.describe()));
    l.log.zeile(&format!("Fahrgestellnummer: {}", vin.as_deref().unwrap_or("nicht lesbar")));
    // Andere Marke (Ford, Opel …): keine VW-Suchläufe. TP 2.0 sendet auf 0x200 ff.,
    // was auf einem fremden Bus eine echte Botschaft eines anderen Steuergeräts sein
    // kann. Stattdessen die vorsichtige Suche (erst zuhören, freie IDs fragen).
    let marke = vin.as_deref().and_then(crate::marken::aus_vin);
    let fremd = fremd_marke(vin.as_deref());
    if let Some(m) = marke {
        l.log.zeile(&format!("Marke: {m}{}", if fremd { " — andere Marke: vorsichtige Suche, kein TP 2.0, keine VW-Codierung" } else { "" }));
    }
    let _ = l.datei("notiz.txt", format!("{}\nTachostand: {}\n", opt.notiz.trim(), opt.km.map(|k| format!("{k} km")).unwrap_or_else(|| "—".into())));
    if let Some(a) = &opt.auftrag {
        l.log.zeile(&format!("Auftrag: {} ({} Schritte)", a.titel, a.schritte.len()));
    }

    // Mitschnitt über das ganze Paket
    // bei SocketCAN dieselbe Schnittstelle; sonst nur, wenn ausdrücklich eine genannt ist
    // (z. B. ELM327 für die Diagnose und ein CAN-Adapter am Y-Kabel zum Mitschneiden)
    let mit_iface = match be {
        Backend::SocketCan { iface } => Some(iface.as_str()),
        Backend::Demo => None,
        _ => opt.iface.as_deref(),
    };
    let mitschnitt = match mit_iface {
        Some(iface) if crate::can::VERFUEGBAR => {
            match Mitschnitt::starten(iface, &ordner.join("mitschnitt.log")) {
                Ok(m) => {
                    l.log.zeile(&format!("Mitschnitt läuft auf {iface}"));
                    Some(m)
                }
                Err(e) => {
                    l.log.zeile(&format!("Mitschnitt nicht möglich: {e:#}"));
                    None
                }
            }
        }
        _ => {
            l.log.zeile("Kein Mitschnitt (nur mit CAN-Adapter)");
            None
        }
    };

    l.schritt(&tr!("Umgebung"), b, |l, _| {
        let mut t = String::new();
        let _ = writeln!(t, "ECUWerkbank {}  ({} {})", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);
        let _ = writeln!(t, "Zeit: {}  (Unix {})", crate::report::now_local(), crate::report::unix_now());
        let _ = writeln!(t, "Verbindung: {}", be.describe());
        let _ = writeln!(t, "Labels: {} Steuergeräte", db.ecus().len());
        for (s, z) in crate::connect::check(be) {
            let _ = writeln!(t, "[{s:?}] {z}");
        }
        for (name, oben, rate) in crate::connect::can_interfaces() {
            let _ = writeln!(t, "CAN {name}: {}  {}", if oben { "an" } else { "aus" }, rate.map(|r| format!("{r} bit/s")).unwrap_or_default());
        }
        l.datei("umgebung.txt", &t)?;
        Ok(((), String::from("umgebung.txt")))
    });

    // Scan: Grundlage für alles Weitere
    let scan = l.schritt(&tr!("Fehlerspeicher aller Steuergeräte (voller Suchlauf)"), b, |l, b| {
        let mut r = if fremd {
            let (r, s) = crate::fremd::scan(be, db, |p| b.fortschritt(&tr!("Suchlauf: {a}", a = p)))?;
            let mut t = format!("Andere Marke: {}\nIDs mit Verkehr (nicht gefragt): {}\nNur OBD-Adressen gefragt: {}\n\n", marke.unwrap_or("?"), s.verkehr, if s.nur_obd { "ja" } else { "nein" });
            for (tx, rx) in &s.geraete {
                let _ = writeln!(t, "{}/{}", crate::fremd::id_text(*tx), crate::fremd::id_text(*rx));
            }
            l.datei("fremd-suche.txt", t)?;
            r
        } else {
            crate::report::scan_voll(be, db, true, |p| b.fortschritt(&tr!("Suchlauf: {a}", a = p)))?
        };
        r.note = opt.notiz.clone();
        if r.km.is_none() {
            r.km = opt.km;
        }
        l.datei("scan.txt", r.to_text())?;
        l.datei("scan.toml", toml::to_string_pretty(&r)?)?;
        l.datei("fehlerspeicher.pdf", r.to_pdf())?;
        let kurz = format!("{} Steuergeräte, {} Fehler, {}", r.modules.len(), r.total_dtcs(), r.abdeckung_kurz());
        Ok((r, kurz))
    });

    if let Some(r) = scan.as_ref().filter(|_| !fremd) {
        l.schritt(&tr!("Verbauliste"), b, |l, _| {
            let g = crate::verbauliste::aus_scan(r);
            l.datei("verbauliste.txt", crate::verbauliste::text(&g))?;
            Ok(((), String::from("verbauliste.txt")))
        });
    }
    if be.supports_tp20() && !fremd {
        l.schritt(&tr!("Verbauliste aus dem Gateway (TP 2.0)"), b, |l, _| {
            let e = crate::kwp::gateway_verbauliste(be)?;
            let aeste = crate::verbauliste::baum(&e, scan.as_ref());
            let mut t = crate::verbauliste::baum_text(&aeste, scan.is_some());
            t += "\nRoh:\n";
            for x in &e {
                let _ = writeln!(t, "{x:?}");
            }
            l.datei("gateway-verbauliste.txt", t)?;
            Ok(((), format!("{} Einträge", e.len())))
        });
    }

    l.schritt(&tr!("OBD-II"), b, |l, _| {
        let t = obd_text(be)?;
        l.datei("obd.txt", &t)?;
        Ok(((), String::from("obd.txt")))
    });

    // Softwarestände und Codierung fragen VW-Adressen ab; bei anderen Marken
    // stehen die Kennungen (F1xx) schon im Scan
    if !fremd {
        l.schritt(&tr!("Softwarestände"), b, |l, b| {
            let s = crate::swinfo::read(be, db, true, |p| b.fortschritt(&tr!("Softwarestände: {a}", a = p)))?;
            l.datei("software.toml", toml::to_string_pretty(&s)?)?;
            Ok(((), format!("{} Steuergeräte", s.module.len())))
        });

        l.schritt(&tr!("Codierung"), b, |l, b| {
            let c = crate::backup::backup(be, db, true, |p| b.fortschritt(&tr!("Codierung: {a}", a = p)))?;
            l.datei("codierung.toml", toml::to_string_pretty(&c)?)?;
            Ok(((), format!("{} Steuergeräte", c.entries.len())))
        });
    }

    if opt.gruendlich {
        if let Some(r) = &scan {
            let uds: Vec<(u16, u16, String)> = r
                .modules
                .iter()
                .filter(|m| m.protocol == "UDS")
                .filter_map(|m| crate::profil::parse_can(&m.can).map(|(tx, rx)| (tx, rx, m.name.clone())))
                .collect();
            for (i, (tx, rx, name)) in uds.iter().enumerate() {
                let titel = tr!("UDS {i}/{n}: {a} {b} — Kennungen", i = i + 1, n = uds.len(), a = format!("{tx:#05x}"), b = name);
                l.schritt(&titel, b, |l, b| {
                    let (t, kurz) = uds_tief(be, *tx, *rx, name, &titel, b, l.abbruch)?;
                    l.datei(&format!("uds/{tx:03X}-{}.txt", sauber(name)), t)?;
                    Ok(((), kurz))
                });
            }
            let tp: Vec<(u8, String)> =
                r.modules.iter().filter(|m| m.protocol == "TP 2.0").filter_map(|m| m.address.and_then(|a| u8::try_from(a).ok()).map(|a| (a, m.name.clone()))).collect();
            for (i, (adr, name)) in tp.iter().enumerate() {
                let titel = tr!("TP 2.0 {i}/{n}: {a} {b} — Ident, Blöcke, Kennungen", i = i + 1, n = tp.len(), a = format!("{adr:02X}"), b = name);
                l.schritt(&titel, b, |l, b| {
                    let (t, kurz) = tp20_tief(be, *adr, name, &titel, b, l.abbruch)?;
                    l.datei(&format!("tp20/{adr:02X}-{}.txt", sauber(name)), t)?;
                    Ok(((), kurz))
                });
            }
        }
    }

    if let Some(a) = &opt.auftrag {
        for (i, s) in a.schritte.iter().enumerate() {
            let titel = tr!("Auftrag {i}/{n}", i = i + 1, n = a.schritte.len());
            l.schritt(&titel, b, |l, b| {
                // auch bei einem Fehler eine Datei: was gefragt war und was schiefging
                let r = if fremd && matches!(s, AuftragSchritt::Tp20Anfrage { .. } | AuftragSchritt::Tp20Bloecke { .. }) {
                    Err(anyhow::anyhow!("TP 2.0 nur beim VW-Konzern — bei dieser Marke nicht gesendet"))
                } else {
                    auftrag_schritt(be, s, l, b)
                };
                let inhalt = match &r {
                    Ok((t, _)) => t.clone(),
                    Err(e) => format!("{s:?}\n\nFEHLER: {e:#}\n"),
                };
                l.datei(&format!("auftrag/{:02}.txt", i + 1), inhalt)?;
                r.map(|(_, kurz)| ((), kurz))
            });
        }
    }

    let abgebrochen = abbruch.load(Ordering::Relaxed);
    if abgebrochen {
        l.log.zeile("ABGEBROCHEN durch den Nutzer");
    }
    if let Some(m) = mitschnitt {
        b.fortschritt(&tr!("Mitschnitt auswerten …"));
        match m.beenden() {
            Ok(n) => {
                l.log.zeile(&format!("Mitschnitt: {n} Frames"));
                if let Ok(text) = std::fs::read_to_string(ordner.join("mitschnitt.log")) {
                    let d = crate::canlog::Decoder::decode_text(&text);
                    let mut k = d.lines().join("\n");
                    k += "\n\n";
                    k += &d.pruefbericht();
                    let _ = l.datei("mitschnitt-klartext.txt", k);
                }
            }
            Err(e) => l.log.zeile(&format!("Mitschnitt-Fehler: {e:#}")),
        }
    }

    let liesmich = liesmich(opt, vin.as_deref(), be, &l.schritte, abgebrochen, &ordner);
    l.datei("LIESMICH.md", liesmich)?;
    l.log.zeile("Fertig.");
    b.fortschritt(&tr!("ZIP packen …"));
    let zip = ordner.with_extension("zip");
    let zip = match crate::zip::zip_dir(&ordner, &zip, name.trim_end_matches(".zip")) {
        Ok(_) => Some(zip),
        Err(e) => {
            l.log.zeile(&format!("ZIP nicht möglich: {e:#}"));
            None
        }
    };
    Ok(Paket { ordner, zip, schritte: l.schritte, abgebrochen })
}

fn liesmich(opt: &Optionen, vin: Option<&str>, be: &Backend, schritte: &[(String, bool, String)], abgebrochen: bool, ordner: &Path) -> String {
    let mut t = String::new();
    let _ = writeln!(t, "# Diagnose-Paket\n");
    let _ = writeln!(t, "- Erstellt: {} mit ECUWerkbank {}", crate::report::now_local(), env!("CARGO_PKG_VERSION"));
    let _ = writeln!(t, "- Fahrgestellnummer: {}", vin.unwrap_or("nicht lesbar"));
    let _ = writeln!(t, "- Tachostand: {}", opt.km.map(|k| format!("{k} km")).unwrap_or_else(|| "—".into()));
    let _ = writeln!(t, "- Verbindung: {}", be.describe());
    let _ = writeln!(t, "- Umfang: {}{}", if opt.gruendlich { "gründlich" } else { "schnell" }, opt.auftrag.as_ref().map(|a| format!(", Auftrag „{}“", a.titel)).unwrap_or_default());
    if abgebrochen {
        let _ = writeln!(t, "- **Abgebrochen** — nicht alle Schritte gelaufen");
    }
    if !opt.notiz.trim().is_empty() {
        let _ = writeln!(t, "\n## Notiz\n\n{}", opt.notiz.trim());
    }
    let _ = writeln!(t, "\n## Schritte\n");
    for (n, ok, k) in schritte {
        let _ = writeln!(t, "- {} {n}: {k}", if *ok { "✅" } else { "❌" });
    }
    let _ = writeln!(t, "\n## Dateien\n");
    let mut dateien = Vec::new();
    let mut stapel = vec![ordner.to_path_buf()];
    while let Some(d) = stapel.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stapel.push(p);
            } else if let Ok(r) = p.strip_prefix(ordner) {
                dateien.push((r.display().to_string(), e.metadata().map(|m| m.len()).unwrap_or(0)));
            }
        }
    }
    dateien.sort();
    for (d, n) in dateien {
        let _ = writeln!(t, "- `{d}` ({} kB)", n.div_ceil(1024));
    }
    let _ = writeln!(t, "- `LIESMICH.md`");
    let _ = writeln!(t, "\nZeitangaben im Protokoll: Sekunden seit Start | Unix-Zeit (gleiche Uhr wie `mitschnitt.log`).");
    t
}

/// OBD-II: VIN, Readiness, Fehler (gespeichert/sporadisch/permanent), Freeze-Frame,
/// Prüfergebnisse (Mode 06), alle unterstützten Messwerte einmal.
fn obd_text(be: &Backend) -> Result<String> {
    use crate::obd::{self, Obd};
    let tp = be.open(0x7E0, 0x7E8)?;
    let o = Obd::new(&*tp);
    let mut t = String::new();
    let _ = writeln!(t, "VIN: {}", o.vin().map_err(|e| format!("{e:#}")).unwrap_or_else(|e| format!("nicht lesbar ({e})")));
    let sup = o.supported_pids()?;
    let _ = writeln!(t, "Unterstützte PIDs: {}", sup.iter().map(|p| format!("{p:02X}")).collect::<Vec<_>>().join(" "));
    match o.readiness() {
        Ok(r) => {
            let _ = writeln!(t, "MIL: {}  Fehler: {}  Diesel: {}", r.mil, r.dtc_count, r.compression);
            for m in r.monitors.iter().filter(|m| m.available) {
                let _ = writeln!(t, "  Readiness {:<24} {}", m.name, if m.complete { "fertig" } else { "NICHT fertig" });
            }
        }
        Err(e) => {
            let _ = writeln!(t, "Readiness: {e:#}");
        }
    }
    for (svc, name) in [(0x03u8, "gespeichert (03)"), (0x07, "sporadisch (07)"), (0x0A, "permanent (0A)")] {
        let _ = writeln!(t, "Fehler {name}: {}", o.read_dtcs(svc).map(|v| v.join(" ")).unwrap_or_else(|e| format!("{e:#}")));
    }
    match o.freeze_frame() {
        Ok(Some(f)) => {
            let _ = writeln!(t, "Freeze-Frame zu {}:", f.code);
            for (k, v) in f.values {
                let _ = writeln!(t, "  {k}: {v}");
            }
        }
        Ok(None) => {
            let _ = writeln!(t, "Freeze-Frame: keiner");
        }
        Err(e) => {
            let _ = writeln!(t, "Freeze-Frame: {e:#}");
        }
    }
    match o.test_results() {
        Ok(v) => {
            let _ = writeln!(t, "Prüfergebnisse (Mode 06): {}", v.len());
            for r in v {
                let _ = writeln!(t, "  {}  {r:?}", r.name());
            }
        }
        Err(e) => {
            let _ = writeln!(t, "Prüfergebnisse (Mode 06): {e:#}");
        }
    }
    let _ = writeln!(t, "\nMesswerte (einmal):");
    for p in sup.iter().copied().filter(|p| !p.is_multiple_of(0x20)) {
        match o.read_pid(p) {
            Ok(d) => {
                let (name, w) = if let Some((n, text)) = obd::pid_text(p, &d) {
                    (crate::i18n::t(n), text)
                } else {
                    let (name, einheit) = obd::pid_info(p).map(|(n, e)| (crate::i18n::t(n), e)).unwrap_or(("?".into(), ""));
                    (name, obd::decode_pid(p, &d).map(|v| format!("{v:.2} {einheit}")).unwrap_or_default())
                };
                let _ = writeln!(t, "  {p:02X} {name:<32} {w:<14} roh {}", hex(&d));
            }
            Err(e) => {
                let _ = writeln!(t, "  {p:02X} {e:#}");
            }
        }
    }
    Ok(t)
}

/// Ergebnis eines Kennungs-Suchlaufs.
#[derive(Default)]
struct Suchlauf {
    lesbar: BTreeMap<u16, Vec<u8>>,
    /// NRC → Kennungen
    abgelehnt: BTreeMap<u8, Vec<u16>>,
    stumm: Vec<u16>,
    abbruch: Option<String>,
}

/// Kennungen lesen; `lies` liefert Daten oder einen Fehler (Abgelehnt = negative Antwort).
fn kennungen_lesen(kennungen: impl Iterator<Item = u16>, mut lies: impl FnMut(u16) -> Result<Vec<u8>>, mut weiter: impl FnMut(u16) -> bool) -> Suchlauf {
    let mut s = Suchlauf::default();
    let start = Instant::now();
    let mut stumm_folge = 0;
    for did in kennungen {
        if !weiter(did) {
            s.abbruch = Some(String::from("abgebrochen"));
            break;
        }
        if start.elapsed() > MAX_SUCHLAUF {
            s.abbruch = Some(format!("Zeitgrenze {} s bei {did:#06X}", MAX_SUCHLAUF.as_secs()));
            break;
        }
        match lies(did) {
            Ok(d) => {
                stumm_folge = 0;
                s.lesbar.insert(did, d);
            }
            Err(e) => match e.chain().find_map(|c| c.downcast_ref::<Abgelehnt>()) {
                Some(a) => {
                    stumm_folge = 0;
                    s.abgelehnt.entry(a.nrc.unwrap_or(0)).or_default().push(did);
                }
                None => {
                    s.stumm.push(did);
                    stumm_folge += 1;
                    if stumm_folge >= MAX_STUMM {
                        s.abbruch = Some(format!("{MAX_STUMM} Anfragen ohne Antwort bis {did:#06X}: {e:#}"));
                        break;
                    }
                }
            },
        }
    }
    // „besetzt“ (0x21) heißt nur: gerade nicht. Am Ende einmal nachfragen (am Polo-Kombi
    // kam das alle ~11 s, auch nach den fünf Wiederholungen in `Uds::request`).
    if s.abbruch.is_none() {
        if let Some(besetzt) = s.abgelehnt.remove(&0x21) {
            for did in besetzt {
                if !weiter(did) {
                    break;
                }
                match lies(did) {
                    Ok(d) => {
                        s.lesbar.insert(did, d);
                    }
                    Err(e) => {
                        let nrc = e.chain().find_map(|c| c.downcast_ref::<Abgelehnt>()).map(|a| a.nrc.unwrap_or(0));
                        match nrc {
                            Some(n) => s.abgelehnt.entry(n).or_default().push(did),
                            None => s.stumm.push(did),
                        }
                    }
                }
            }
        }
    }
    s
}

/// Kennungen als zusammenhängende Bereiche: "0x0100–0x01FF, 0x0300".
fn bereiche_text(v: &[u16]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let mut j = i;
        while j + 1 < v.len() && v[j + 1] == v[j] + 1 {
            j += 1;
        }
        out.push(if i == j { format!("{:04X}", v[i]) } else { format!("{:04X}–{:04X}", v[i], v[j]) });
        i = j + 1;
    }
    out.join(", ")
}

fn suchlauf_text(t: &mut String, s: &Suchlauf) {
    let _ = writeln!(t, "Lesbar: {}", s.lesbar.len());
    for (did, d) in &s.lesbar {
        let was = crate::swinfo::kennung_text(*did, d).map(|w| format!("  ← {w}")).unwrap_or_default();
        let _ = writeln!(t, "  {did:04X} ({:3} B)  {}  |{}|{was}", d.len(), hex(d), ascii(d));
    }
    for (nrc, v) in &s.abgelehnt {
        let _ = writeln!(t, "Abgelehnt NRC {nrc:#04x} ({}) — {} Kennungen:", crate::uds::nrc_name(*nrc), v.len());
        // „gibt es nicht“ (0x31) nur als Bereiche, sonst jede Kennung
        let _ = writeln!(t, "  {}", bereiche_text(v));
    }
    if !s.stumm.is_empty() {
        let _ = writeln!(t, "Ohne Antwort: {}", bereiche_text(&s.stumm));
    }
    if let Some(a) = &s.abbruch {
        let _ = writeln!(t, "SUCHLAUF BEENDET: {a}");
    }
}

/// Ein UDS-Steuergerät gründlich lesen: Identifikation, Fehlerspeicher roh,
/// Kennungs-Suchlauf in Standard- und erweiterter Sitzung.
fn uds_tief(be: &Backend, tx: u16, rx: u16, name: &str, titel: &str, b: &mut dyn Begleiter, abbruch: &AtomicBool) -> Result<(String, String)> {
    let tp = be.open(tx, rx)?;
    let u = Uds::new(&*tp).mit_tx(tx);
    let mut t = String::new();
    let _ = writeln!(t, "Steuergerät {tx:#05x}/{rx:#05x} {name}\n");
    u.diagnostic_session(crate::uds::SESSION_DEFAULT).context("Standardsitzung")?;
    for (req, was) in [(&[0x19u8, 0x02, 0xFF][..], "Fehler (19 02 FF)"), (&[0x19, 0x0A], "unterstützte Fehler (19 0A)"), (&[0x19, 0x01, 0xFF], "Fehleranzahl (19 01 FF)")] {
        let r = u.request(req[0], &req[1..]).map(|d| hex(&d)).unwrap_or_else(|e| format!("{e:#}"));
        let _ = writeln!(t, "{was}: {r}");
    }
    let mut letzte = Instant::now();
    let mut zeige = |b: &mut dyn Begleiter, did: u16, s: &str| {
        if letzte.elapsed() > Duration::from_millis(300) {
            b.fortschritt(&format!("{titel}: {s} {did:04X}"));
            letzte = Instant::now();
        }
    };
    let _ = writeln!(t, "\n--- Standardsitzung (0x01), Bereiche {}", UDS_BEREICHE.iter().map(|(a, z)| format!("{a:04X}–{z:04X}")).collect::<Vec<_>>().join(", "));
    let mut tester = Instant::now();
    let s1 = kennungen_lesen(
        UDS_BEREICHE.iter().flat_map(|&(a, z)| a..=z),
        |did| u.read_data_by_id(did),
        |did| {
            zeige(b, did, "Standard");
            if tester.elapsed() > Duration::from_secs(2) {
                let _ = u.tester_present();
                tester = Instant::now();
            }
            !abbruch.load(Ordering::Relaxed)
        },
    );
    suchlauf_text(&mut t, &s1);
    let mut kurz = format!("{} lesbar", s1.lesbar.len());

    if !abbruch.load(Ordering::Relaxed) && s1.abbruch.is_none() {
        match u.diagnostic_session(0x03) {
            Ok(_) => {
                let rest: Vec<u16> = UDS_BEREICHE_ERWEITERT.iter().flat_map(|&(a, z)| a..=z).filter(|d| !s1.lesbar.contains_key(d)).collect();
                let _ = writeln!(t, "\n--- Erweiterte Sitzung (0x03), nur in 0x01 nicht lesbare Kennungen");
                let mut tester = Instant::now();
                let s3 = kennungen_lesen(
                    rest.into_iter(),
                    |did| u.read_data_by_id(did),
                    |did| {
                        zeige(b, did, "erweitert");
                        if tester.elapsed() > Duration::from_secs(2) {
                            let _ = u.tester_present();
                            tester = Instant::now();
                        }
                        !abbruch.load(Ordering::Relaxed)
                    },
                );
                suchlauf_text(&mut t, &s3);
                kurz += &format!(", {} nur in 0x03", s3.lesbar.len());
            }
            Err(e) => {
                let _ = writeln!(t, "\nErweiterte Sitzung (0x03) abgelehnt: {e:#}");
            }
        }
        let _ = u.diagnostic_session(crate::uds::SESSION_DEFAULT);
    }
    if let Some(a) = &s1.abbruch {
        kurz += &format!(" (beendet: {a})");
    }
    Ok((t, kurz))
}

/// Ein TP-2.0-Steuergerät gründlich lesen: Identifikation roh, Messwertblöcke
/// 1–255, Kennungen über 0x22 (falls das Steuergerät 0x22 versteht).
fn tp20_tief(be: &Backend, adr: u8, name: &str, titel: &str, b: &mut dyn Begleiter, abbruch: &AtomicBool) -> Result<(String, String)> {
    use crate::kwp::Kwp;
    let mut t = String::new();
    let _ = writeln!(t, "Steuergerät TP 2.0 {adr:02X} {name}\n");
    let mut ch = match crate::kwp::open_session(be, adr) {
        Ok(ch) => ch,
        Err(e) if e.chain().any(|c| c.downcast_ref::<crate::tp20::KLeitungImTunnel>().is_some()) => {
            return tunnel_tief(be, adr, t, b, titel, abbruch);
        }
        Err(e) => return Err(e),
    };
    for opt in [0x9Bu8, 0x9A, 0x91, 0x86, 0x9C, 0x9F] {
        let r = Kwp::new(&mut ch).read_ecu_id(opt).map(|d| format!("{}  |{}|", hex(&d), ascii(&d))).unwrap_or_else(|e| format!("{e:#}"));
        let _ = writeln!(t, "Ident 1A {opt:02X}: {r}");
    }
    let r = Kwp::new(&mut ch).request(0x18, &[0x02, 0xFF, 0x00]).map(|d| hex(&d)).unwrap_or_else(|e| format!("{e:#}"));
    let _ = writeln!(t, "Fehler roh (18 02 FF 00): {r}");
    drop(ch);

    b.fortschritt(&format!("{titel}: Messwertblöcke"));
    let _ = writeln!(t, "\n--- Messwertblöcke 1–255 (Formel A B → Anzeige)");
    let mut bloecke = 0;
    match crate::kwp::blockscan(be, adr, 1, 255, |_| {}) {
        Ok(v) => {
            bloecke = v.len();
            for (blk, werte) in v {
                let felder: Vec<String> = werte.iter().map(|w| format!("[{:02X} {:02X} {:02X}] {}", w.formula, w.a, w.b, w.display())).collect();
                let _ = writeln!(t, "  {blk:03}: {}", felder.join("  |  "));
            }
        }
        Err(e) => {
            let _ = writeln!(t, "  Fehler: {e:#}");
        }
    }
    let mut kurz = format!("{bloecke} Blöcke");
    if abbruch.load(Ordering::Relaxed) {
        return Ok((t, kurz));
    }

    // 0x22 nur, wenn das Steuergerät die Codierungskennung versteht
    let mut ch = crate::kwp::open_session(be, adr)?;
    let versteht = Kwp::new(&mut ch).request(0x22, &[0x06, 0x00]).is_ok();
    if versteht {
        let _ = writeln!(t, "\n--- Kennungen über 0x22 ({})", crate::anpassung::BEREICHE_TP20.iter().map(|(a, z)| format!("{a:04X}–{z:04X}")).collect::<Vec<_>>().join(", "));
        let mut letzte = Instant::now();
        let s = kennungen_lesen(
            crate::anpassung::BEREICHE_TP20.iter().flat_map(|&(a, z)| a..=z),
            |did| Kwp::new(&mut ch).request(0x22, &[(did >> 8) as u8, did as u8]).map(|d| d.get(2..).map(<[u8]>::to_vec).unwrap_or_default()),
            |did| {
                if letzte.elapsed() > Duration::from_millis(300) {
                    b.fortschritt(&format!("{titel}: 0x22 {did:04X}"));
                    letzte = Instant::now();
                }
                !abbruch.load(Ordering::Relaxed)
            },
        );
        suchlauf_text(&mut t, &s);
        kurz += &format!(", {} Kennungen", s.lesbar.len());
    } else {
        let _ = writeln!(t, "\n0x22 0x0600 nicht verstanden — keine Kennungen über 0x22");
    }
    Ok((t, kurz))
}

/// K-Leitungs-Steuergerät hinter dem Gateway (Polo 6R: ABS, Lenkhilfe): Ident,
/// Fehler und bei KW1281 die Messwertgruppen 1–64 (nur lesen).
fn tunnel_tief(be: &Backend, ziel: u8, mut t: String, b: &mut dyn Begleiter, titel: &str, abbruch: &AtomicBool) -> Result<(String, String)> {
    use crate::ktunnel::{self, KTunnel, KwpK};
    let adresse = ktunnel::adresse_fuer(ziel);
    let _ = writeln!(t, "K-Leitung im Tunnel des Gateways: Kanal {ziel:02X}, Adresse {adresse:02X}");
    let io = be.tunnel_io()?;
    let mut tn = KTunnel::oeffnen(io, ziel)?;
    let kw = tn.anmelden(adresse)?;
    let _ = writeln!(t, "Schlüsselwort: {:02X} {:02X}", kw[0], kw[1]);
    if kw == [0x01, 0x8A] {
        let mut k = crate::kw1281::Kw1281::nach_fuenf_baud(tn)?;
        let _ = writeln!(t, "Protokoll: KW1281");
        for z in &k.ident {
            let _ = writeln!(t, "Ident: {z}");
        }
        match k.fehler_lesen() {
            Ok(f) => {
                for (c, st) in f {
                    let _ = writeln!(t, "Fehler {c:05} Status {st:#04x} ({})", crate::kw1281::fehlerart(st));
                }
            }
            Err(e) => {
                let _ = writeln!(t, "Fehler lesen: {e:#}");
            }
        }
        let _ = writeln!(t, "\n--- Messwertgruppen 1–64 (Formel A B → Anzeige)");
        let (mut n, mut fehler_folge) = (0, 0);
        for g in 1..=64u8 {
            if abbruch.load(Ordering::Relaxed) {
                break;
            }
            b.fortschritt(&format!("{titel}: Gruppe {g}"));
            match k.gruppe_lesen(g) {
                Ok(w) if !w.is_empty() => {
                    fehler_folge = 0;
                    n += 1;
                    let felder: Vec<String> = w.iter().map(|v| format!("[{:02X} {:02X} {:02X}] {}", v.formula, v.a, v.b, v.display())).collect();
                    let _ = writeln!(t, "  {g:03}: {}", felder.join("  |  "));
                }
                Ok(_) => {}
                Err(e) => {
                    let _ = writeln!(t, "  {g:03}: {e:#}");
                    fehler_folge += 1;
                    // Verbindung weg: nicht 60-mal in die Zeitüberschreitung laufen
                    if fehler_folge >= 3 {
                        break;
                    }
                }
            }
        }
        k.beenden();
        Ok((t, format!("KW1281, {n} Gruppen")))
    } else {
        let kz = ktunnel::BEKANNT.iter().find(|x| x.1 == ziel && x.2 != 0).map(|x| x.2).context(tr!("KWP2000-Adresse unbekannt — mit --kwp-ziel angeben"))?;
        let mut k = KwpK::verbinden(tn, adresse, kw, kz)?;
        let _ = writeln!(t, "Protokoll: KWP2000 (Ziel {kz:02X})");
        for did in [0xF187u16, 0xF189, 0xF18C, 0xF191, 0xF197, 0xF19E, 0xF1A2, 0xF1A3, 0xF1AA] {
            let _ = writeln!(t, "{did:04X}: {}", k.text(did).unwrap_or_else(|| "—".into()));
        }
        for (req, was) in [(&[0x18u8, 0x02, 0xFF, 0x00][..], "Fehler (18 02 FF 00)"), (&[0x1A, 0x9B], "Ident (1A 9B)")] {
            let r = k.anfrage(req).map(|d| format!("{}  |{}|", hex(&d), ascii(&d))).unwrap_or_else(|e| format!("{e:#}"));
            let _ = writeln!(t, "{was}: {r}");
        }
        let _ = writeln!(t, "\n--- Messwertblöcke 1–64 (21 xx, roh)");
        let mut n = 0;
        let mut fehler_folge = 0;
        for g in 1..=64u8 {
            if abbruch.load(Ordering::Relaxed) {
                break;
            }
            b.fortschritt(&format!("{titel}: Block {g}"));
            match k.anfrage(&[0x21, g]) {
                Ok(d) if d.first() != Some(&0x7F) => {
                    fehler_folge = 0;
                    n += 1;
                    let _ = writeln!(t, "  {g:03}: {}", hex(&d));
                }
                Ok(_) => fehler_folge = 0,
                Err(e) => {
                    let _ = writeln!(t, "  {g:03}: {e:#}");
                    fehler_folge += 1;
                    if fehler_folge >= 3 {
                        break;
                    }
                }
            }
        }
        k.beenden();
        Ok((t, format!("KWP2000, {n} Blöcke")))
    }
}

/// Einen Schritt des Auftrags ausführen.
fn auftrag_schritt(be: &Backend, s: &AuftragSchritt, l: &mut Lauf, b: &mut dyn Begleiter) -> Result<(String, String)> {
    let mut t = format!("{s:?}\n\n");
    match s {
        AuftragSchritt::UdsKennungen { tx, rx, kennungen, von, bis, sitzung, notiz } => {
            let _ = writeln!(t, "{notiz}");
            let (tx, rx) = (hex_zahl(tx)?, hex_zahl(rx)?);
            let tp = be.open(tx, rx)?;
            let u = Uds::new(&*tp).mit_tx(tx);
            let sz = sitzung_pruefen(sitzung.as_deref())?;
            u.diagnostic_session(sz)?;
            let mut liste: Vec<u16> = kennungen.iter().map(|k| hex_zahl(k)).collect::<Result<_>>()?;
            if let (Some(a), Some(z)) = (von, bis) {
                liste.extend(hex_zahl(a)?..=hex_zahl(z)?);
            }
            let mut tester = Instant::now();
            let ab = l.abbruch;
            let sl = kennungen_lesen(liste.into_iter(), |did| u.read_data_by_id(did), |_| {
                if tester.elapsed() > Duration::from_secs(2) {
                    let _ = u.tester_present();
                    tester = Instant::now();
                }
                !ab.load(Ordering::Relaxed)
            });
            suchlauf_text(&mut t, &sl);
            if sz != 0x01 {
                let _ = u.diagnostic_session(crate::uds::SESSION_DEFAULT);
            }
            Ok((t, format!("{} lesbar", sl.lesbar.len())))
        }
        AuftragSchritt::UdsAnfrage { tx, rx, anfrage, sitzung, notiz } => {
            let _ = writeln!(t, "{notiz}");
            let req = hex_bytes(anfrage)?;
            if !uds_nur_lesen(&req) {
                bail!(tr!("„{a}“ ist kein nur lesender UDS-Dienst", a = anfrage));
            }
            let (tx, rx) = (hex_zahl(tx)?, hex_zahl(rx)?);
            let tp = be.open(tx, rx)?;
            let u = Uds::new(&*tp).mit_tx(tx);
            let sz = sitzung_pruefen(sitzung.as_deref())?;
            u.diagnostic_session(sz)?;
            let r = u.request(req[0], &req[1..]);
            if sz != 0x01 {
                let _ = u.diagnostic_session(crate::uds::SESSION_DEFAULT);
            }
            let kurz = match &r {
                Ok(d) => format!("{} Byte", d.len()),
                Err(e) => format!("{e:#}"),
            };
            let _ = writeln!(t, "{}", r.map(|d| format!("{:02X} {}  |{}|", req[0] + 0x40, hex(&d), ascii(&d))).unwrap_or_else(|e| format!("{e:#}")));
            Ok((t, kurz))
        }
        AuftragSchritt::UdsSpeicher { tx, rx, von, laenge, block, sitzung, notiz } => {
            let _ = writeln!(t, "{notiz}");
            let a = crate::speicher::Auftrag {
                tx: hex_zahl(tx)?,
                rx: hex_zahl(rx)?,
                von: hex_zahl32(von)?,
                laenge: *laenge,
                block: block.unwrap_or(128),
                sitzung: Some(sitzung_pruefen(sitzung.as_deref())?),
            };
            let mut letzte = Instant::now();
            let z = crate::speicher::lesen(be, &a, |g, n| {
                if letzte.elapsed() > Duration::from_millis(300) {
                    b.fortschritt(&tr!("Speicher: {a} von {b} Byte", a = g, b = n));
                    letzte = Instant::now();
                }
            })?;
            let _ = writeln!(t, "{}", z.zusammenfassung());
            for (adr, n, grund) in &z.luecken {
                let _ = writeln!(t, "Lücke {adr:#010x} +{n}: {grund}");
            }
            let name = format!("auftrag/speicher-{:03X}-{:08X}.bin", a.tx, a.von);
            l.datei(&name, z.abbild())?;
            let _ = writeln!(t, "Abbild: {name} (Lücken mit 0xFF gefüllt)");
            Ok((t, z.zusammenfassung()))
        }
        AuftragSchritt::Tp20Anfrage { adresse, anfragen, notiz } => {
            let _ = writeln!(t, "{notiz}");
            let adr = tp20_adresse(adresse)?;
            let mut ch = crate::kwp::open_session(be, adr)?;
            let mut ok = 0;
            for a in anfragen {
                let req = hex_bytes(a)?;
                if !kwp_nur_lesen(&req) {
                    bail!(tr!("„{a}“ ist kein nur lesender KWP-Dienst", a = a));
                }
                let mut r = ch.request(&req);
                for _ in 0..10 {
                    match &r {
                        Ok(x) if x.len() >= 3 && x[0] == 0x7F && x[2] == 0x78 => r = ch.recv(),
                        _ => break,
                    }
                }
                if r.as_ref().is_ok_and(|x| x.first() != Some(&0x7F)) {
                    ok += 1;
                }
                let _ = writeln!(t, "> {}\n< {}", hex(&req), r.map(|d| format!("{}  |{}|", hex(&d), ascii(&d))).unwrap_or_else(|e| format!("{e:#}")));
            }
            Ok((t, format!("{ok}/{} beantwortet", anfragen.len())))
        }
        AuftragSchritt::Tp20Bloecke { adresse, bloecke, wiederholen, abstand_ms, notiz } => {
            let _ = writeln!(t, "{notiz}");
            let adr = tp20_adresse(adresse)?;
            let mut ch = crate::kwp::open_session(be, adr)?;
            let t0 = Instant::now();
            let _ = writeln!(t, "Zeit_s;Block;Feld;Formel;A;B;Anzeige");
            for n in 0..*wiederholen {
                if l.abgebrochen() {
                    break;
                }
                b.fortschritt(&tr!("Messwertblöcke {a}/{b}", a = n + 1, b = wiederholen));
                for &blk in bloecke {
                    let z = t0.elapsed().as_secs_f64();
                    match crate::kwp::Kwp::new(&mut ch).read_block(blk) {
                        Ok(v) => {
                            for (i, w) in v.iter().enumerate() {
                                let _ = writeln!(t, "{z:.2};{blk};{};{:02X};{:02X};{:02X};{}", i + 1, w.formula, w.a, w.b, w.display());
                            }
                        }
                        Err(e) => {
                            let _ = writeln!(t, "{z:.2};{blk};;;;;FEHLER {e:#}");
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(*abstand_ms));
            }
            Ok((t, format!("{wiederholen}× {} Blöcke", bloecke.len())))
        }
        AuftragSchritt::ObdLive { pids, sekunden, notiz } => {
            let _ = writeln!(t, "{notiz}");
            let pids: Vec<u8> = pids.iter().map(|p| obd_pid(p)).collect::<Result<_>>()?;
            let tp = be.open(0x7E0, 0x7E8)?;
            let o = crate::obd::Obd::new(&*tp);
            let t0 = Instant::now();
            let _ = writeln!(t, "Zeit_s;PID;Wert;Roh");
            let mut n = 0;
            while t0.elapsed() < Duration::from_secs(*sekunden) && !l.abgebrochen() {
                b.fortschritt(&tr!("OBD-Werte: {a} von {b} s", a = t0.elapsed().as_secs(), b = sekunden));
                for &p in &pids {
                    let z = t0.elapsed().as_secs_f64();
                    match o.read_pid(p) {
                        Ok(d) => {
                            let w = crate::obd::decode_pid(p, &d).map(|v| format!("{v:.2}")).unwrap_or_default();
                            let _ = writeln!(t, "{z:.2};{p:02X};{w};{}", hex(&d));
                        }
                        Err(e) => {
                            let _ = writeln!(t, "{z:.2};{p:02X};;FEHLER {e:#}");
                        }
                    }
                }
                n += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            Ok((t, format!("{n} Durchgänge")))
        }
        AuftragSchritt::Hinweis { text, sekunden } => {
            l.log.zeile(&format!("    Hinweis an den Nutzer: {text}"));
            let t0 = Instant::now();
            let bestaetigt = b.hinweis(text, Duration::from_secs(*sekunden));
            let w = t0.elapsed().as_secs_f64();
            l.log.zeile(&format!("    {} nach {w:.1} s", if bestaetigt { "bestätigt" } else { "Zeit abgelaufen" }));
            let _ = writeln!(t, "{} nach {w:.1} s", if bestaetigt { "bestätigt" } else { "Zeit abgelaufen" });
            Ok((t, if bestaetigt { String::from("bestätigt") } else { String::from("Zeit abgelaufen") }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Still;
    impl Begleiter for Still {
        fn fortschritt(&mut self, _: &str) {}
        fn hinweis(&mut self, _: &str, _: Duration) -> bool {
            true
        }
    }

    #[test]
    fn nur_lesende_dienste() {
        assert!(uds_nur_lesen(&[0x22, 0xF1, 0x90]));
        assert!(uds_nur_lesen(&[0x19, 0x02, 0xFF]));
        assert!(uds_nur_lesen(&[0x10, 0x03]));
        assert!(!uds_nur_lesen(&[0x10, 0x02])); // Programmiersitzung
        assert!(!uds_nur_lesen(&[0x2E, 0x06, 0x00, 0x01]));
        assert!(!uds_nur_lesen(&[0x31, 0x01, 0x02, 0x03]));
        assert!(!uds_nur_lesen(&[0x14, 0xFF, 0xFF, 0xFF]));
        assert!(!uds_nur_lesen(&[0x27, 0x03]));
        assert!(!uds_nur_lesen(&[0x22, 0xF1]));
        assert!(kwp_nur_lesen(&[0x1A, 0x9B]));
        assert!(kwp_nur_lesen(&[0x21, 0x01]));
        assert!(!kwp_nur_lesen(&[0x14, 0xFF, 0x00]));
        assert!(!kwp_nur_lesen(&[0x31, 0xB8]));
        assert!(!kwp_nur_lesen(&[0x3B, 0x9A, 0x00]));
        assert!(!kwp_nur_lesen(&[0x10, 0x85]));
    }

    #[test]
    fn andere_marke_ohne_vw_suchlauf() {
        assert!(fremd_marke(Some("WF0XXXGCDX0000000")), "Ford");
        assert!(fremd_marke(Some("W0L0XCF0800000000")), "Opel");
        assert!(!fremd_marke(Some("WVWZZZ6RZXY000000")), "VW");
        assert!(!fremd_marke(Some("TMBZZZ1Z0000000000")), "Škoda");
        // unbekannt oder nicht lesbar: wie bisher (VW-Suchlauf)
        assert!(!fremd_marke(Some("XXX0000000000000")));
        assert!(!fremd_marke(None));
    }

    #[test]
    fn auftrag_lehnt_schreiben_ab() {
        let ok = r#"
            titel = "Test"
            [[schritt]]
            art = "uds-kennungen"
            tx = "0x710"
            rx = "77A"
            kennungen = ["0x2A2C"]
            von = "2A00"
            bis = "0x2A0F"
            sitzung = "0x03"
            [[schritt]]
            art = "tp20-anfrage"
            adresse = "19"
            anfragen = ["1A 9F", "22 06 00"]
            [[schritt]]
            art = "hinweis"
            text = "Motor starten"
        "#;
        let a: Auftrag = toml::from_str(ok).unwrap();
        a.pruefen().unwrap();
        assert_eq!(a.schritte.len(), 3);
        for schlecht in [
            "[[schritt]]\nart = \"uds-anfrage\"\ntx = \"710\"\nrx = \"77A\"\nanfrage = \"2E 06 00 01\"",
            "[[schritt]]\nart = \"uds-anfrage\"\ntx = \"710\"\nrx = \"77A\"\nanfrage = \"22 F1 90\"\nsitzung = \"0x02\"",
            "[[schritt]]\nart = \"tp20-anfrage\"\nadresse = \"01\"\nanfragen = [\"14 FF 00\"]",
            "[[schritt]]\nart = \"uds-kennungen\"\ntx = \"710\"\nrx = \"77A\"\nvon = \"2A00\"",
            "[[schritt]]\nart = \"tp20-bloecke\"\nadresse = \"0x99\"\nbloecke = [1]",
            "[[schritt]]\nart = \"uds-speicher\"\ntx = \"710\"\nrx = \"77A\"\nvon = \"0\"\nlaenge = 0",
            "[[schritt]]\nart = \"uds-speicher\"\ntx = \"710\"\nrx = \"77A\"\nvon = \"0\"\nlaenge = 16\nsitzung = \"0x02\"",
        ] {
            let a: Auftrag = toml::from_str(schlecht).unwrap();
            assert!(a.pruefen().is_err(), "{schlecht}");
        }
        // unbekannte Art oder Tippfehler im Feldnamen: schon beim Lesen abgelehnt
        assert!(toml::from_str::<Auftrag>("[[schritt]]\nart = \"uds-schreiben\"\ntx = \"710\"").is_err());
        assert!(toml::from_str::<Auftrag>("[[schritt]]\nart = \"hinweis\"\ntext = \"x\"\nsekunde = 3").is_err());
    }

    #[test]
    fn dateinamen_nur_ascii() {
        assert_eq!(sauber("Tür hinten links (J388)"), "Tuer-hinten-links-J388");
        assert_eq!(sauber("Lenksäulenelektronik"), "Lenksaeulenelektronik");
        assert_eq!(sauber("ABS/ESP"), "ABS-ESP");
    }

    #[test]
    fn bereiche_zusammenfassen() {
        assert_eq!(bereiche_text(&[0x100, 0x101, 0x102, 0x200, 0x202, 0x203]), "0100–0102, 0200, 0202–0203");
        assert_eq!(bereiche_text(&[]), "");
    }

    #[test]
    fn suchlauf_bricht_bei_stille_ab() {
        let s = kennungen_lesen(0..100u16, |_| Err(anyhow::anyhow!("Zeitüberschreitung")), |_| true);
        assert_eq!(s.stumm.len(), MAX_STUMM as usize);
        assert!(s.abbruch.is_some());
        let s = kennungen_lesen(
            0..10u16,
            |d| if d % 2 == 0 { Ok(vec![d as u8]) } else { Err(Abgelehnt { sid: 0x22, nrc: Some(0x31), text: String::new() }.into()) },
            |_| true,
        );
        assert_eq!(s.lesbar.len(), 5);
        assert_eq!(s.abgelehnt[&0x31].len(), 5);
        assert!(s.abbruch.is_none());
        // „besetzt“ beim ersten Mal: am Ende erneut gefragt
        let mut erstes = std::collections::HashSet::new();
        let s = kennungen_lesen(
            0..4u16,
            |d| if d == 2 && erstes.insert(d) { Err(Abgelehnt { sid: 0x22, nrc: Some(0x21), text: String::new() }.into()) } else { Ok(vec![d as u8]) },
            |_| true,
        );
        assert_eq!(s.lesbar.len(), 4);
        assert!(!s.abgelehnt.contains_key(&0x21));
    }

    #[test]
    fn paket_mit_simulation() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _s = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::sim::reset();
        let dir = std::env::temp_dir().join(format!("ecuwb-paket-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let auftrag: Auftrag = toml::from_str(
            "titel = \"Sim\"\n[[schritt]]\nart = \"uds-anfrage\"\ntx = \"0x7E0\"\nrx = \"0x7E8\"\nanfrage = \"22 F1 90\"\n[[schritt]]\nart = \"uds-speicher\"\ntx = \"0x7E0\"\nrx = \"0x7E8\"\nvon = \"0x0000\"\nlaenge = 64\nblock = 16\n[[schritt]]\nart = \"hinweis\"\ntext = \"Zündung an lassen\"\nsekunden = 1",
        )
        .unwrap();
        let opt = Optionen { notiz: "Ruckeln beim Anfahren".into(), km: Some(123_456), gruendlich: false, auftrag: Some(auftrag), ziel: dir.clone(), iface: None };
        let p = erstellen(&Backend::Demo, &LabelDb::default(), &opt, &mut Still, &AtomicBool::new(false)).unwrap();
        for f in ["LIESMICH.md", "protokoll.txt", "notiz.txt", "scan.txt", "scan.toml", "fehlerspeicher.pdf", "obd.txt", "auftrag/01.txt", "auftrag/02.txt", "auftrag/03.txt", "auftrag/speicher-7E0-00000000.bin"] {
            assert!(p.ordner.join(f).exists(), "{f} fehlt\n{}", std::fs::read_to_string(p.ordner.join("protokoll.txt")).unwrap_or_default());
        }
        let l = std::fs::read_to_string(p.ordner.join("LIESMICH.md")).unwrap();
        assert!(l.contains("Ruckeln beim Anfahren") && l.contains("123456 km"), "{l}");
        let a1 = std::fs::read_to_string(p.ordner.join("auftrag/01.txt")).unwrap();
        assert!(a1.contains("62 ") && !a1.contains("FEHLER"), "{a1}");
        assert!(p.zip.as_ref().is_some_and(|z| z.exists()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Nachgespieltes Ford-Paket: Die Simulation anonymisiert die Fahrgestellnummer,
    /// muss dabei aber die Marke behalten — sonst liefe ein Ford als VW mit TP 2.0.
    #[test]
    fn ford_aus_aufnahme_ohne_tp20() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _s = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ford = "# ECUWerkbank Aufnahme-Fahrzeug v1\n\
            vin = WF0XXXGCDX1234567\n\
            uds-standard 7E0 7E8 22 | 7F 22 31\n\
            uds 7E0 7E8 01 | 10 01 | 50 01 00 32 01 F4\n\
            uds 7E0 7E8 01 | 01 00 | 41 00 00 00 00 00\n\
            uds 7E0 7E8 01 | 09 02 | 49 02 01 57 46 30 58 58 58 47 43 44 58 31 32 33 34 35 36 37\n\
            uds 7E0 7E8 01 | 22 F1 90 | 62 F1 90 57 46 30 58 58 58 47 43 44 58 31 32 33 34 35 36 37\n\
            uds 7E0 7E8 01 | 19 02 FF | 59 02 FF 01 71 00 08\n";
        crate::sim::aufnahme_setzen(crate::aufnahme::Fahrzeug::aus_text(ford).unwrap());
        let dir = std::env::temp_dir().join(format!("ecuwb-paket-ford-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let opt = Optionen { notiz: String::new(), km: None, gruendlich: false, auftrag: None, ziel: dir.clone(), iface: None };
        let p = erstellen(&Backend::Demo, &LabelDb::default(), &opt, &mut Still, &AtomicBool::new(false));
        crate::sim::set_modell(crate::sim::Modell::Demo);
        let p = p.unwrap();
        let prot = std::fs::read_to_string(p.ordner.join("protokoll.txt")).unwrap();
        assert!(prot.contains("Marke: Ford") && prot.contains("kein TP 2.0"), "{prot}");
        assert!(!prot.contains("1234567"), "echte Nummer im Protokoll\n{prot}");
        assert!(!prot.contains("TP2.0") && !prot.contains("Gateway"), "{prot}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
