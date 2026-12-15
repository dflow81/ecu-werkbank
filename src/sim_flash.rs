//! Simuliertes Steuergerät mit Flash-Bootloader (CAN-ID 0x7E5, Antwort 0x7ED).
//! Gegenstelle für die Flash-Funktion: Sitzungen, Freischaltung per SA2, Löschen,
//! Download, Prüfsumme. Fehlerbilder kommen aus `flash=` (siehe `Fehler`).

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;

/// Test-Freischaltprogramm: rotieren, addieren, XOR. Selbst geschriebenes Gerüst für die
/// Simulation, KEIN Verfahren eines Herstellers.
pub const TEST_PROGRAMM: &[u8] = &[0x81, 0x93, 0x13, 0x57, 0x9B, 0xDF, 0x87, 0xA5, 0x5A, 0xC3, 0x3C];

/// CAN-ID, auf die der Bootloader hört, und die seiner Antworten.
pub const TX: u16 = 0x7E5;
pub const RX: u16 = 0x7ED;

/// Fehlerbilder aus `flash=abbruch:<n>,crc,freischaltung,bootloader,pending,ohnestatus,erweitert`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fehler {
    /// Nach dem n-ten Datenblock antwortet das Gerät einmal nicht und fällt in den Bootloader.
    pub abbruch: Option<usize>,
    /// Prüfsummen-Routine meldet „nicht in Ordnung“.
    pub crc: bool,
    /// Key wird immer abgelehnt.
    pub freischaltung: bool,
    /// Nach dem Reset bleibt das Gerät im Bootloader.
    pub bootloader: bool,
    /// Löschen meldet erst „Antwort folgt“ (0x78).
    pub pending: bool,
    /// Prüfsummen-Routine antwortet positiv, aber ohne Status-Byte.
    pub ohnestatus: bool,
    /// Im Bootloader wird die erweiterte Sitzung (10 03) angenommen (statt abgelehnt);
    /// die Kennung fehlt trotzdem.
    pub erweitert: bool,
}

impl Fehler {
    pub fn parse(s: &str) -> anyhow::Result<Self> {
        let mut f = Fehler::default();
        for t in s.split(',').map(str::trim).filter(|x| !x.is_empty()) {
            let (k, v) = t.split_once(':').unwrap_or((t, ""));
            match k.to_lowercase().as_str() {
                "abbruch" => f.abbruch = Some(v.trim().parse().map_err(|_| anyhow::anyhow!("flash=abbruch:<n> erwartet eine Zahl")).and_then(|n: usize| if n == 0 { Err(anyhow::anyhow!("flash=abbruch:<n> ab 1")) } else { Ok(n) })?),
                "crc" => f.crc = true,
                "freischaltung" => f.freischaltung = true,
                "bootloader" => f.bootloader = true,
                "pending" => f.pending = true,
                "ohnestatus" => f.ohnestatus = true,
                "erweitert" => f.erweitert = true,
                _ => anyhow::bail!("flash={t}: unbekannt (abbruch:<n>, crc, freischaltung, bootloader, pending, ohnestatus, erweitert)"),
            }
        }
        Ok(f)
    }
}

/// Inhalt des Bootloader-Speichers an `adresse` beim Auslesen per RequestUpload (0x35/0x36).
/// Deterministisch, damit Tests das Ergebnis nachrechnen können. Das Gerät lehnt 0x23 ab
/// (Dienst nicht unterstützt) und liefert Speicher nur über den Upload.
pub fn upload_byte(adresse: u32) -> u8 {
    (adresse.wrapping_mul(31).wrapping_add(7) >> 1) as u8 ^ 0x5A
}

/// Von außen sichtbarer Zustand (für Tests).
#[derive(Clone, Debug, PartialEq)]
pub struct SimFlashZustand {
    pub sitzung: u8,
    pub entsperrt: bool,
    pub speicher_crc: u32,
    pub software: String,
    pub im_bootloader: bool,
    pub bloecke_empfangen: usize,
}

struct Sim {
    fehler: Fehler,
    sitzung: u8,
    entsperrt: bool,
    seed: Option<u32>,
    seed_zaehler: u32,
    /// Programmspeicher: Adresse → Byte (gelöscht = nicht vorhanden)
    speicher: BTreeMap<u32, u8>,
    /// Nächste Schreibadresse des laufenden Downloads
    schreib_pos: u32,
    /// Bereich des zuletzt übertragenen Blocks (Start, Länge) — für die Prüfsummen-Routine
    letzter_block: (u32, u32),
    bloecke: usize,
    zaehler: u8,
    download: bool,
    /// Upload läuft: nächste Adresse und Rest in Bytes
    upload: Option<(u32, u32)>,
    software: String,
    neue_software: String,
    erwartete_crc: Option<u32>,
    geprueft_ok: bool,
    im_bootloader: bool,
    stumm_einmal: bool,
    /// Weitere Antworten auf eine Anfrage, die zuerst „Antwort folgt“ (0x78) bekam
    nachgereicht: VecDeque<Vec<u8>>,
}

impl Sim {
    fn neu() -> Self {
        Self {
            fehler: Fehler::default(),
            sitzung: 1,
            entsperrt: false,
            seed: None,
            seed_zaehler: 0,
            speicher: BTreeMap::new(),
            schreib_pos: 0,
            letzter_block: (0, 0),
            bloecke: 0,
            zaehler: 1,
            download: false,
            upload: None,
            software: "0001".into(),
            neue_software: "0002".into(),
            erwartete_crc: None,
            geprueft_ok: false,
            im_bootloader: false,
            stumm_einmal: false,
            nachgereicht: VecDeque::new(),
        }
    }
}

#[cfg(not(test))]
fn zelle() -> &'static Mutex<Sim> {
    static S: std::sync::OnceLock<Mutex<Sim>> = std::sync::OnceLock::new();
    S.get_or_init(|| Mutex::new(Sim::neu()))
}

#[cfg(test)]
fn zelle() -> &'static Mutex<Sim> {
    thread_local!(static S: &'static Mutex<Sim> = Box::leak(Box::new(Mutex::new(Sim::neu()))));
    S.with(|c| *c)
}

/// Alles zurück in den Auslieferungszustand (auch die Fehlerbilder).
pub fn zuruecksetzen() {
    *zelle().lock().unwrap() = Sim::neu();
}

/// Fehlerbilder setzen (`flash=`).
pub fn setze_fehler(f: Fehler) {
    zelle().lock().unwrap().fehler = f;
}

/// Software-Stand, den das Gerät nach erfolgreichem Flash und Reset meldet (aus dem Plan).
pub fn setze_neue_software(s: &str) {
    zelle().lock().unwrap().neue_software = s.to_string();
}

/// Nur gezielte Tests: Prüfsumme, die die Routine 0x0202 für den zuletzt übertragenen Block
/// zusätzlich verlangt. Unabhängig davon vergleicht die Routine immer die mitgeschickte
/// Prüfsumme mit den tatsächlich empfangenen Bytes.
pub fn setze_erwartete_crc(c: Option<u32>) {
    zelle().lock().unwrap().erwartete_crc = c;
}

pub fn zustand() -> SimFlashZustand {
    let s = zelle().lock().unwrap();
    SimFlashZustand {
        sitzung: s.sitzung,
        entsperrt: s.entsperrt,
        speicher_crc: crate::zip::crc32(&s.speicher.values().copied().collect::<Vec<u8>>()),
        software: s.software.clone(),
        im_bootloader: s.im_bootloader,
        bloecke_empfangen: s.bloecke,
    }
}

/// Nächste Antwort nach einem „Antwort folgt“ (0x78), falls eine ansteht. Beim Löschen
/// mit `pending` kommen zwei weitere 0x78, dann die positive Antwort.
pub fn nachgereicht() -> Option<Vec<u8>> {
    zelle().lock().unwrap().nachgereicht.pop_front()
}

fn neg(sid: u8, nrc: u8) -> Vec<u8> {
    vec![0x7F, sid, nrc]
}

/// Antwort auf `req`. Leer = das Gerät antwortet nicht.
pub fn antwort(req: &[u8]) -> Vec<u8> {
    let mut s = zelle().lock().unwrap();
    if s.stumm_einmal {
        s.stumm_einmal = false;
        return Vec::new();
    }
    let Some(&sid) = req.first() else { return Vec::new() };
    let r = s.verarbeite(sid, req);
    // Abbruch nach dem n-ten Block: dieser wird noch beantwortet, danach schweigt das Gerät
    // einmal (Reset) und landet im Bootloader.
    if sid == 0x36 && r.first() == Some(&0x76) && s.fehler.abbruch == Some(s.bloecke) {
        s.stumm_einmal = true;
        s.sitzung = 1;
        s.entsperrt = false;
        s.seed = None;
        s.download = false;
        s.im_bootloader = true;
        s.fehler.abbruch = None;
    }
    r
}

/// Big-Endian-Zahl aus bis zu 4 Bytes.
fn zahl(b: &[u8]) -> u32 {
    b.iter().fold(0u32, |a, x| (a << 8) | u32::from(*x))
}

impl Sim {
    /// Bytes des zuletzt übertragenen Blocks (aus dem Speicher, wie das Gerät sie hat).
    fn letzter_block_daten(&self) -> Vec<u8> {
        let (von, n) = self.letzter_block;
        (0..n).map(|i| self.speicher.get(&(von.wrapping_add(i))).copied().unwrap_or(0xFF)).collect()
    }

    fn schreibbar(&self, sid: u8) -> Option<Vec<u8>> {
        if self.sitzung != 2 {
            return Some(neg(sid, 0x7F));
        }
        if !self.entsperrt {
            return Some(neg(sid, 0x33));
        }
        None
    }

    fn verarbeite(&mut self, sid: u8, req: &[u8]) -> Vec<u8> {
        match sid {
            0x10 => {
                let sub = req.get(1).copied().unwrap_or(0) & 0x7F;
                if !(1..=3).contains(&sub) {
                    return neg(sid, 0x12);
                }
                if self.im_bootloader && sub != 2 && !(sub == 3 && self.fehler.erweitert) {
                    return neg(sid, 0x22);
                }
                if sub != self.sitzung {
                    self.entsperrt = false;
                    self.seed = None;
                }
                self.sitzung = sub;
                vec![0x50, sub, 0x00, 0x32, 0x01, 0xF4]
            }
            0x27 => {
                if self.sitzung != 2 {
                    return neg(sid, 0x7F);
                }
                match req.get(1) {
                    Some(0x11) => {
                        self.seed_zaehler += 1;
                        let seed = 0x1357_9BDFu32 ^ self.seed_zaehler.wrapping_mul(0x9E37_79B1);
                        self.seed = Some(seed);
                        [vec![0x67, 0x11], seed.to_be_bytes().to_vec()].concat()
                    }
                    Some(0x12) => {
                        let Some(seed) = self.seed.take() else { return neg(sid, 0x24) };
                        let key = req.get(2..6).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
                        let soll = crate::flash::sa2::sa2_key(TEST_PROGRAMM, seed).ok();
                        if self.fehler.freischaltung || key.is_none() || key != soll {
                            return neg(sid, 0x35);
                        }
                        self.entsperrt = true;
                        vec![0x67, 0x12]
                    }
                    _ => neg(sid, 0x12),
                }
            }
            0x34 => {
                if let Some(n) = self.schreibbar(sid) {
                    return n;
                }
                // Adress-/Längenformat: oberes Halbbyte Länge, unteres Adresse (in Bytes)
                let alfi = req.get(2).copied().unwrap_or(0x44);
                let (na, nl) = (usize::from(alfi & 0x0F), usize::from(alfi >> 4));
                let (adr, laenge) = match (req.get(3..3 + na), req.get(3 + na..3 + na + nl)) {
                    (Some(a), Some(l)) if na <= 4 && nl <= 4 => (zahl(a), zahl(l)),
                    _ => (0, 0),
                };
                // Ungelöschter Flash lässt sich nicht beschreiben
                if laenge > 0 && self.speicher.range(adr..adr.saturating_add(laenge)).next().is_some() {
                    return neg(sid, 0x70);
                }
                self.download = true;
                self.zaehler = 1;
                self.geprueft_ok = false;
                self.schreib_pos = adr;
                self.letzter_block = (adr, 0);
                vec![0x74, 0x20, 0x04, 0x02]
            }
            0x35 => {
                // Format 00, Adress-/Längenformat 0x44, 4 Byte Adresse, 4 Byte Länge
                let (Some(a), Some(l)) = (req.get(3..7), req.get(7..11)) else { return neg(sid, 0x13) };
                let adr = u32::from_be_bytes([a[0], a[1], a[2], a[3]]);
                let len = u32::from_be_bytes([l[0], l[1], l[2], l[3]]);
                self.upload = Some((adr, len));
                self.zaehler = 1;
                // höchste Blocklänge 0x42 = 2 Byte SID/Zähler + 64 Byte Daten
                vec![0x75, 0x20, 0x00, 0x42]
            }
            0x36 if self.upload.is_some() => {
                let Some(&z) = req.get(1) else { return neg(sid, 0x13) };
                let (adr, rest) = self.upload.unwrap_or_default();
                if z != self.zaehler || rest == 0 {
                    return neg(sid, 0x73);
                }
                let n = rest.min(64);
                self.upload = Some((adr + n, rest - n));
                self.zaehler = self.zaehler.wrapping_add(1);
                [vec![0x76, z], (0..n).map(|i| upload_byte(adr + i)).collect()].concat()
            }
            0x36 => {
                if let Some(n) = self.schreibbar(sid) {
                    return n;
                }
                let Some(&z) = req.get(1) else { return neg(sid, 0x13) };
                if !self.download || z != self.zaehler {
                    return neg(sid, 0x73);
                }
                for b in &req[2..] {
                    self.speicher.insert(self.schreib_pos, *b);
                    self.schreib_pos = self.schreib_pos.wrapping_add(1);
                }
                self.letzter_block.1 += (req.len() - 2) as u32;
                self.bloecke += 1;
                self.zaehler = self.zaehler.wrapping_add(1);
                vec![0x76, z]
            }
            0x37 if self.upload.is_some() => {
                self.upload = None;
                vec![0x77]
            }
            0x37 => {
                if let Some(n) = self.schreibbar(sid) {
                    return n;
                }
                self.download = false;
                vec![0x77]
            }
            0x31 => self.routine(req),
            0x2E => {
                if req.get(1..3) == Some(&[0xF1, 0x5A]) {
                    vec![0x6E, 0xF1, 0x5A]
                } else {
                    neg(sid, 0x31)
                }
            }
            // Im Bootloader fehlt die Anwendung: keine Kennung (Teilenummer/Hardware/Software)
            0x22 if self.im_bootloader => neg(sid, 0x31),
            0x22 => {
                let did = req.get(1..3).map(|b| u16::from_be_bytes([b[0], b[1]]));
                let wert: Vec<u8> = match did {
                    Some(0xF187) => b"5Q0000000T".to_vec(),
                    Some(0xF191) => b"H01".to_vec(),
                    Some(0xF189) => self.software.clone().into_bytes(),
                    _ => return neg(sid, 0x31),
                };
                [vec![0x62], req[1..3].to_vec(), wert].concat()
            }
            0x11 => {
                // Reset: nach erfolgreichem Flash gilt der neue Software-Stand;
                // eine noch ausstehende Antwort verfällt mit dem Neustart
                self.nachgereicht.clear();
                if self.geprueft_ok {
                    self.software = self.neue_software.clone();
                    self.geprueft_ok = false;
                }
                self.sitzung = 1;
                self.entsperrt = false;
                self.seed = None;
                self.download = false;
                self.upload = None;
                self.im_bootloader = self.fehler.bootloader;
                vec![0x51, req.get(1).copied().unwrap_or(1)]
            }
            0x28 => vec![0x68, req.get(1).copied().unwrap_or(0)],
            0x85 => vec![0xC5, req.get(1).copied().unwrap_or(0)],
            0x3E => vec![0x7E, 0x00],
            // Fehlerspeicher: leer (damit der Scan das Gerät als lesbar führt)
            0x19 => vec![0x59, req.get(1).copied().unwrap_or(2), 0xFF],
            0x14 => vec![0x54],
            _ => neg(sid, 0x11),
        }
    }

    fn routine(&mut self, req: &[u8]) -> Vec<u8> {
        if req.get(1) != Some(&0x01) || req.len() < 4 {
            return neg(0x31, 0x12);
        }
        let id = u16::from_be_bytes([req[2], req[3]]);
        let kopf = vec![0x71, 0x01, req[2], req[3]];
        match id {
            0xFF00 => {
                if let Some(n) = self.schreibbar(0x31) {
                    return n;
                }
                // Mit Bereich (Adresse, Länge, je 4 Byte) nur diesen löschen, sonst alles
                match (req.get(4..8), req.get(8..12)) {
                    (Some(a), Some(l)) => {
                        let (von, n) = (zahl(a), zahl(l));
                        let weg: Vec<u32> = self.speicher.range(von..von.saturating_add(n)).map(|(k, _)| *k).collect();
                        for k in weg {
                            self.speicher.remove(&k);
                        }
                    }
                    _ => self.speicher.clear(),
                }
                self.bloecke = 0;
                if self.fehler.pending {
                    self.nachgereicht = VecDeque::from([neg(0x31, 0x78), neg(0x31, 0x78), kopf]);
                    return neg(0x31, 0x78);
                }
                kopf
            }
            0x0202 => {
                if self.sitzung != 2 {
                    return neg(0x31, 0x7F);
                }
                // Mitgeschickte Prüfsumme (CRC32, 4 Byte) gegen die empfangenen Bytes des Blocks
                let crc = crate::zip::crc32(&self.letzter_block_daten());
                let gesendet = req.get(4..8).map(zahl);
                let ok = !self.fehler.crc && gesendet.is_none_or(|g| g == crc) && self.erwartete_crc.is_none_or(|e| e == crc);
                self.geprueft_ok = ok;
                if self.fehler.ohnestatus {
                    return kopf;
                }
                [kopf, vec![if ok { 0x00 } else { 0x01 }]].concat()
            }
            0xFF01 => {
                if self.sitzung != 2 {
                    return neg(0x31, 0x7F);
                }
                kopf
            }
            _ => neg(0x31, 0x31),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flash::sa2::sa2_key;

    fn frisch() {
        zuruecksetzen();
    }

    fn entsperren() {
        assert_eq!(antwort(&[0x10, 0x02])[0], 0x50);
        let r = antwort(&[0x27, 0x11]);
        assert_eq!(&r[..2], &[0x67, 0x11]);
        let seed = u32::from_be_bytes([r[2], r[3], r[4], r[5]]);
        let key = sa2_key(TEST_PROGRAMM, seed).unwrap();
        assert_eq!(antwort(&[vec![0x27, 0x12], key.to_be_bytes().to_vec()].concat()), vec![0x67, 0x12]);
    }

    #[test]
    fn bootloader_normalablauf() {
        frisch();
        let daten = [0xAAu8; 8];
        setze_erwartete_crc(Some(crate::zip::crc32(&[daten, daten].concat())));
        setze_neue_software("0002");
        assert_eq!(antwort(&[0x22, 0xF1, 0x89]), [vec![0x62, 0xF1, 0x89], b"0001".to_vec()].concat());
        entsperren();
        assert_eq!(antwort(&[0x2E, 0xF1, 0x5A, 1, 2, 3]), vec![0x6E, 0xF1, 0x5A]);
        assert_eq!(antwort(&[0x31, 0x01, 0xFF, 0x00]), vec![0x71, 0x01, 0xFF, 0x00]);
        assert_eq!(antwort(&[0x34, 0x00, 0x44, 0, 0, 0, 0, 0, 0, 0, 0x10]), vec![0x74, 0x20, 0x04, 0x02]);
        assert_eq!(antwort(&[vec![0x36, 0x01], daten.to_vec()].concat()), vec![0x76, 0x01]);
        assert_eq!(antwort(&[vec![0x36, 0x03], daten.to_vec()].concat()), vec![0x7F, 0x36, 0x73]);
        assert_eq!(antwort(&[vec![0x36, 0x02], daten.to_vec()].concat()), vec![0x76, 0x02]);
        assert_eq!(antwort(&[0x37]), vec![0x77]);
        assert_eq!(antwort(&[0x31, 0x01, 0x02, 0x02]), vec![0x71, 0x01, 0x02, 0x02, 0x00]);
        assert_eq!(antwort(&[0x31, 0x01, 0xFF, 0x01]), vec![0x71, 0x01, 0xFF, 0x01]);
        assert_eq!(antwort(&[0x11, 0x01]), vec![0x51, 0x01]);
        assert_eq!(antwort(&[0x22, 0xF1, 0x89]), [vec![0x62, 0xF1, 0x89], b"0002".to_vec()].concat());
        let z = zustand();
        assert_eq!((z.bloecke_empfangen, z.im_bootloader, z.speicher_crc), (2, false, crate::zip::crc32(&[daten, daten].concat())));
    }

    #[test]
    fn ohne_freischaltung_kein_download() {
        frisch();
        // ohne Programmiersitzung: allgemeine Ablehnung
        assert_eq!(antwort(&[0x34, 0x00, 0x44]), vec![0x7F, 0x34, 0x7F]);
        assert_eq!(antwort(&[0x10, 0x02])[0], 0x50);
        assert_eq!(antwort(&[0x34, 0x00, 0x44]), vec![0x7F, 0x34, 0x33]);
        // falscher Key
        let _ = antwort(&[0x27, 0x11]);
        assert_eq!(antwort(&[0x27, 0x12, 0, 0, 0, 0]), vec![0x7F, 0x27, 0x35]);
        assert!(!zustand().entsperrt);
    }

    #[test]
    fn abbruch_laesst_bootloader() {
        frisch();
        setze_fehler(Fehler::parse("abbruch:2").unwrap());
        entsperren();
        assert_eq!(antwort(&[0x34, 0x00, 0x44]), vec![0x74, 0x20, 0x04, 0x02]);
        assert_eq!(antwort(&[0x36, 0x01, 1, 2]), vec![0x76, 0x01]);
        assert_eq!(antwort(&[0x36, 0x02, 3, 4]), vec![0x76, 0x02]);
        assert!(antwort(&[0x36, 0x03, 5, 6]).is_empty(), "nach Block 2 keine Antwort");
        assert_eq!(antwort(&[0x10, 0x01]), vec![0x7F, 0x10, 0x22]);
        assert!(zustand().im_bootloader);
        assert_eq!(antwort(&[0x10, 0x02])[0], 0x50);
    }

    #[test]
    fn fehlerbilder_parsen_und_pending() {
        assert!(Fehler::parse("quatsch").is_err());
        let f = Fehler::parse("abbruch:2,pending").unwrap();
        assert_eq!((f.abbruch, f.pending), (Some(2), true));
        frisch();
        setze_fehler(f);
        entsperren();
        assert_eq!(antwort(&[0x31, 0x01, 0xFF, 0x00]), vec![0x7F, 0x31, 0x78]);
        // zwei weitere „Antwort folgt“, dann die positive Antwort
        assert_eq!(nachgereicht(), Some(vec![0x7F, 0x31, 0x78]));
        assert_eq!(nachgereicht(), Some(vec![0x7F, 0x31, 0x78]));
        assert_eq!(nachgereicht(), Some(vec![0x71, 0x01, 0xFF, 0x00]));
        assert_eq!(nachgereicht(), None);
    }

    #[test]
    fn reset_und_zuruecksetzen_leeren_nachgereichtes() {
        frisch();
        setze_fehler(Fehler::parse("pending").unwrap());
        entsperren();
        assert_eq!(antwort(&[0x31, 0x01, 0xFF, 0x00]), vec![0x7F, 0x31, 0x78]);
        assert_eq!(antwort(&[0x11, 0x01]), vec![0x51, 0x01]);
        assert_eq!(nachgereicht(), None, "Reset verwirft die ausstehende Antwort");
        setze_fehler(Fehler::parse("pending").unwrap());
        entsperren();
        let _ = antwort(&[0x31, 0x01, 0xFF, 0x00]);
        zuruecksetzen();
        assert_eq!(nachgereicht(), None);
    }

    #[test]
    fn loeschbereich_und_pruefsumme_der_empfangenen_bytes() {
        frisch();
        entsperren();
        let crc = |d: &[u8]| crate::zip::crc32(d).to_be_bytes().to_vec();
        assert_eq!(antwort(&[0x31, 0x01, 0xFF, 0x00]), vec![0x71, 0x01, 0xFF, 0x00]);
        assert_eq!(antwort(&[0x34, 0x00, 0x44, 0, 0, 0, 0, 0, 0, 0, 4])[0], 0x74);
        assert_eq!(antwort(&[0x36, 0x01, 1, 2, 3, 4]), vec![0x76, 0x01]);
        assert_eq!(antwort(&[0x37]), vec![0x77]);
        // Routine vergleicht die mitgeschickte CRC mit den empfangenen Bytes
        assert_eq!(antwort(&[vec![0x31, 0x01, 0x02, 0x02], crc(&[1, 2, 3, 4])].concat()).last(), Some(&0x00));
        assert_eq!(antwort(&[vec![0x31, 0x01, 0x02, 0x02], crc(&[1, 2, 3, 5])].concat()).last(), Some(&0x01));
        // zweiter Block an 0x100, dann nur dessen Bereich löschen: Block 1 bleibt
        assert_eq!(antwort(&[0x34, 0x00, 0x44, 0, 0, 1, 0, 0, 0, 0, 2])[0], 0x74);
        assert_eq!(antwort(&[0x36, 0x01, 9, 9]), vec![0x76, 0x01]);
        assert_eq!(antwort(&[0x37]), vec![0x77]);
        assert_eq!(antwort(&[0x31, 0x01, 0xFF, 0x00, 0, 0, 1, 0, 0, 0, 0, 2]), vec![0x71, 0x01, 0xFF, 0x00]);
        assert_eq!(zustand().speicher_crc, crate::zip::crc32(&[1, 2, 3, 4]));
        // ungelöschten Bereich beschreiben: abgelehnt
        assert_eq!(antwort(&[0x34, 0x00, 0x44, 0, 0, 0, 0, 0, 0, 0, 4]), vec![0x7F, 0x34, 0x70]);
    }

    #[test]
    fn im_bootloader_keine_identitaet() {
        frisch();
        assert_eq!(antwort(&[0x22, 0xF1, 0x87])[0], 0x62);
        setze_fehler(Fehler::parse("abbruch:1").unwrap());
        entsperren();
        assert_eq!(antwort(&[0x34, 0x00, 0x44])[0], 0x74);
        assert_eq!(antwort(&[0x36, 0x01, 1, 2]), vec![0x76, 0x01]);
        assert!(antwort(&[0x3E, 0x00]).is_empty(), "einmal keine Antwort (Neustart in den Bootloader)");
        assert!(zustand().im_bootloader);
        for did in [[0xF1, 0x87], [0xF1, 0x91], [0xF1, 0x89]] {
            assert_eq!(antwort(&[0x22, did[0], did[1]])[0], 0x7F, "Bootloader: keine Anwendungs-Kennung {did:02X?}");
        }
    }
}
