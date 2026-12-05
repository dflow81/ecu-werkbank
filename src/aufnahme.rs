//! Aufnahme-Fahrzeug: ein „virtuelles Auto“ aus einem echten CAN-Mitschnitt.
//!
//! Aus einem Mitschnitt (candump -L, z. B. `mitschnitt.log` aus einem
//! Diagnose-Paket oder ein Mitschnitt des Werkstattgeräts) wird eine Tabelle
//! „Anfrage → Antwort“ je Steuergerät gebaut. Die Simulation (`-t aufnahme:<datei>`)
//! antwortet damit wie das echte Auto — so lässt sich das ganze Programm ohne
//! Auto gegen echte Antworten prüfen.
//!
//! - **UDS/OBD** (ISO-TP): je Anfrage-ID und Diagnosesitzung.
//! - **TP 2.0 / KWP2000**: je Steuergeräte-Adresse.
//! - **K-Leitung im Tunnel** wird nur erkannt, nicht nachgebildet.
//!
//! Was im Mitschnitt öfter vorkam, wird reihum beantwortet (Messwerte ändern
//! sich also wie bei der Aufnahme). Anfragen, die nie gestellt wurden, bekommen
//! die häufigste Ablehnung dieses Steuergeräts für diesen Dienst („Standard“),
//! sonst keine Antwort. Sie werden als Lücke gemerkt.
//!
//! Die Tabelle lässt sich als Text speichern (`aufnahme`-Befehl), wahlweise
//! ohne Fahrgestellnummer und Wegfahrsperren-Kennung.

use crate::canlog::{parse_line, Decoder, Proto};
use anyhow::{bail, Context, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Mutex;

/// Erste Zeile der Textform.
const KOPF: &str = "# ECUWerkbank Aufnahme-Fahrzeug v1";
/// So oft muss eine Ablehnung vorkommen, um als Standardantwort zu gelten.
const STANDARD_AB: usize = 3;
/// Eine physische UDS-Anfrage ohne Antwort gilt nach dieser Zeit als verfallen.
const OFFEN_MAX_S: f64 = 2.0;
/// Fahrgestellnummer in der anonymen Textform.
pub const ANONYM_VIN: &str = "WVWZZZ6RZXY000000";

/// Antworten eines Steuergeräts.
#[derive(Debug, Default, Clone)]
pub struct Geraet {
    /// (Sitzung, Anfrage) → beobachtete Antworten (je ein Satz Nachrichten).
    /// TP 2.0 kennt keine Sitzung hier: immer 0.
    pub antworten: BTreeMap<(u8, Vec<u8>), Vec<Vec<Vec<u8>>>>,
    /// Dienst → häufigste Ablehnung (für Anfragen, die nie gestellt wurden).
    pub standard: BTreeMap<u8, Vec<u8>>,
}

impl Geraet {
    fn neu_eintrag(&mut self, sitzung: u8, req: Vec<u8>, satz: Vec<Vec<u8>>) {
        let v = self.antworten.entry((sitzung, req)).or_default();
        if !v.contains(&satz) {
            v.push(satz);
        }
    }

    fn standard_berechnen(&mut self) {
        let mut zaehler: BTreeMap<u8, BTreeMap<Vec<u8>, usize>> = BTreeMap::new();
        for ((_, req), saetze) in &self.antworten {
            let (Some(&sid), Some(satz)) = (req.first(), saetze.last()) else { continue };
            if let Some(r) = satz.first().filter(|r| r.len() >= 3 && r[0] == 0x7F && r[1] == sid) {
                *zaehler.entry(sid).or_default().entry(r.clone()).or_default() += 1;
            }
        }
        for (sid, m) in zaehler {
            if let Some((r, n)) = m.into_iter().max_by_key(|(_, n)| *n) {
                if n >= STANDARD_AB {
                    self.standard.insert(sid, r);
                }
            }
        }
    }

    pub fn anfragen(&self) -> usize {
        self.antworten.len()
    }
}

/// Ein UDS-Steuergerät der Aufnahme.
#[derive(Debug, Default, Clone)]
pub struct UdsGeraet {
    pub rx: u16,
    pub g: Geraet,
}

/// Das ganze Aufnahme-Fahrzeug.
#[derive(Debug, Default)]
pub struct Fahrzeug {
    pub uds: BTreeMap<u16, UdsGeraet>,
    pub kwp: BTreeMap<u8, Geraet>,
    /// TP-2.0-Adressen mit K-Leitung im Tunnel (nicht nachgebildet).
    pub tunnel: BTreeSet<u8>,
    pub vin: Option<String>,
    /// Woher die Aufnahme stammt (Dateinamen).
    pub quelle: Vec<String>,
    reihum: Mutex<HashMap<(u16, u8, Vec<u8>), usize>>,
    sitzung: Mutex<HashMap<u16, u8>>,
    luecken: Mutex<BTreeSet<String>>,
}

/// Eine offene UDS-Anfrage beim Einlesen.
struct Offen {
    t: f64,
    tx: u16,
    sitzung: u8,
    req: Vec<u8>,
}

fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

fn ist_pending(r: &[u8]) -> bool {
    r.len() >= 3 && r[0] == 0x7F && r[2] == 0x78
}

/// Antwort-SID → Anfrage-SID.
fn anfrage_sid(r: &[u8]) -> Option<u8> {
    match r.first()? {
        0x7F => r.get(1).copied(),
        s if *s >= 0x40 => Some(s - 0x40),
        _ => None,
    }
}

impl Fahrzeug {
    /// Aus einer Datei laden: Textform, Mitschnitt (candump -L), Ordner eines
    /// Diagnose-Pakets oder dessen ZIP.
    pub fn laden(pfad: &Path) -> Result<Self> {
        let mut f = Self::default();
        f.dazu(pfad)?;
        f.fertig();
        Ok(f)
    }

    /// Mehrere Dateien zu einem Fahrzeug zusammenführen.
    pub fn laden_alle(pfade: &[std::path::PathBuf]) -> Result<Self> {
        let mut f = Self::default();
        for p in pfade {
            f.dazu(p)?;
        }
        f.fertig();
        Ok(f)
    }

    /// Aus der Textform (eingebaute Aufnahmen).
    pub fn aus_text(text: &str) -> Result<Self> {
        let mut f = Self::default();
        f.text_einlesen(text)?;
        f.fertig();
        Ok(f)
    }

    fn dazu(&mut self, pfad: &Path) -> Result<()> {
        if pfad.is_dir() {
            let log = pfad.join("mitschnitt.log");
            if !log.is_file() {
                bail!(crate::tr!("{a}: kein mitschnitt.log im Ordner", a = pfad.display()));
            }
            return self.dazu(&log);
        }
        if pfad.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            let tmp = std::env::temp_dir().join(format!("ecu-werkbank-aufnahme-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(&tmp)?;
            let namen = crate::zip::unzip_to(pfad, &tmp, true)?;
            let log = namen.iter().find(|n| n.ends_with("mitschnitt.log")).context(crate::tr!("{a}: kein mitschnitt.log im ZIP", a = pfad.display()))?;
            let r = self.dazu(&tmp.join(log));
            let _ = std::fs::remove_dir_all(&tmp);
            return r;
        }
        let text = std::fs::read_to_string(pfad).with_context(|| pfad.display().to_string())?;
        self.quelle.push(pfad.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        if text.starts_with(KOPF) {
            self.text_einlesen(&text)
        } else {
            self.mitschnitt_einlesen(&text);
            Ok(())
        }
    }

    /// Nach dem Einlesen: Standardantworten und Fahrgestellnummer.
    fn fertig(&mut self) {
        for u in self.uds.values_mut() {
            u.g.standard_berechnen();
        }
        for g in self.kwp.values_mut() {
            g.standard_berechnen();
        }
        if self.vin.is_none() {
            self.vin = self.vin_suchen();
        }
    }

    fn vin_suchen(&self) -> Option<String> {
        let gueltig = |b: &[u8]| -> Option<String> {
            let s = std::str::from_utf8(b).ok()?.trim_matches(|c: char| c == '\0' || c == ' ');
            (s.len() == 17 && s.chars().all(|c| c.is_ascii_alphanumeric())).then(|| s.to_string())
        };
        for u in self.uds.values() {
            for ((_, req), saetze) in &u.g.antworten {
                if req == &[0x22, 0xF1, 0x90] {
                    if let Some(v) = saetze.iter().filter_map(|s| s.first()).find_map(|r| r.get(3..).and_then(gueltig)) {
                        return Some(v);
                    }
                }
            }
        }
        // OBD 09 02
        for u in self.uds.values() {
            for ((_, req), saetze) in &u.g.antworten {
                if req == &[0x09, 0x02] {
                    if let Some(v) = saetze.iter().filter_map(|s| s.first()).find_map(|r| r.get(3..).and_then(gueltig)) {
                        return Some(v);
                    }
                }
            }
        }
        None
    }

    /// Einen Mitschnitt (candump -L oder Bildschirmformat) einlesen.
    pub fn mitschnitt_einlesen(&mut self, text: &str) {
        let mut dec = Decoder::new();
        let mut tunnel_ids = BTreeSet::new();
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            let Some(f) = parse_line(l) else { continue };
            if !f.extended && (0x201..=0x27F).contains(&f.id) && crate::ktunnel::ist_tunnel_antwort(&f.data) {
                let adr = (f.id - 0x200) as u8;
                self.tunnel.insert(crate::ktunnel::adresse_fuer(adr));
                tunnel_ids.insert(0x7A0u32);
                tunnel_ids.insert(0x700 + u32::from(f.data[2]));
            }
            dec.feed(&f);
        }

        // --- UDS/OBD über ISO-TP ---
        let mut offen: Vec<Offen> = Vec::new();
        let mut rx_von: HashMap<u16, u16> = HashMap::new();
        let mut sitzung: HashMap<u16, u8> = HashMap::new();
        // --- TP 2.0: laufende Anfrage je Adresse ---
        let mut kwp_lauf: HashMap<u8, (Vec<u8>, Vec<Vec<u8>>)> = HashMap::new();

        for m in &dec.messages {
            if m.proto == Proto::Kwp {
                let Some(adr) = m.address else { continue };
                if m.from_tester {
                    if let Some((req, satz)) = kwp_lauf.insert(adr, (m.data.clone(), Vec::new())) {
                        if !satz.is_empty() {
                            self.kwp.entry(adr).or_default().neu_eintrag(0, req, satz);
                        }
                    }
                } else if !ist_pending(&m.data) {
                    if let Some((_, satz)) = kwp_lauf.get_mut(&adr) {
                        satz.push(m.data.clone());
                    }
                }
                continue;
            }
            if tunnel_ids.contains(&m.id) || m.id > 0x7FF {
                continue;
            }
            let id = m.id as u16;
            let t = m.t.unwrap_or(0.0);
            if m.from_tester {
                offen.retain(|o| o.tx != id && t - o.t < OFFEN_MAX_S);
                offen.push(Offen { t, tx: id, sitzung: sitzung.get(&id).copied().unwrap_or(1), req: m.data.clone() });
                continue;
            }
            if ist_pending(&m.data) {
                continue;
            }
            let Some(sid) = anfrage_sid(&m.data) else { continue };
            // Passende offene Anfrage: zuerst die, deren Antwort-ID bekannt ist
            let passt = |o: &Offen| o.req.first() == Some(&sid);
            let idx = offen
                .iter()
                .rposition(|o| passt(o) && o.tx != 0x7DF && (rx_von.get(&o.tx) == Some(&id) || crate::uds::antwort_id(o.tx) == id))
                .or_else(|| offen.iter().rposition(|o| passt(o) && o.tx != 0x7DF && !rx_von.contains_key(&o.tx)))
                .or_else(|| offen.iter().rposition(|o| passt(o) && o.tx == 0x7DF && id == 0x7E8));
            let Some(i) = idx else { continue };
            let o = &offen[i];
            let tx = o.tx;
            if tx != 0x7DF {
                rx_von.insert(tx, id);
            }
            // Sitzungswechsel merken
            if m.data.first() == Some(&0x50) {
                if let Some(&s) = m.data.get(1) {
                    sitzung.insert(tx, s);
                }
            }
            let rx = if tx == 0x7DF { 0x7E8 } else { id };
            let u = self.uds.entry(tx).or_insert_with(|| UdsGeraet { rx, g: Geraet::default() });
            u.g.neu_eintrag(o.sitzung, o.req.clone(), vec![m.data.clone()]);
            if tx != 0x7DF {
                offen.remove(i);
            }
        }
        for (adr, (req, satz)) in kwp_lauf {
            if !satz.is_empty() {
                self.kwp.entry(adr).or_default().neu_eintrag(0, req, satz);
            }
        }
    }

    /// Antwortsatz aussuchen: reihum unter den positiven, sonst der letzte.
    fn waehle(&self, schluessel: (u16, u8, Vec<u8>), saetze: &[Vec<Vec<u8>>]) -> Vec<Vec<u8>> {
        let positiv: Vec<&Vec<Vec<u8>>> = saetze.iter().filter(|s| s.first().is_some_and(|r| r.first() != Some(&0x7F))).collect();
        if positiv.is_empty() {
            return saetze.last().cloned().unwrap_or_default();
        }
        let mut z = self.reihum.lock().unwrap();
        let n = z.entry(schluessel).or_default();
        let s = positiv[*n % positiv.len()].clone();
        *n += 1;
        s
    }

    fn luecke(&self, text: String) {
        self.luecken.lock().unwrap().insert(text);
    }

    /// Anfragen, die die Aufnahme nicht beantworten konnte.
    pub fn luecken(&self) -> Vec<String> {
        self.luecken.lock().unwrap().iter().cloned().collect()
    }

    /// UDS-Antwort (oder None = keine Antwort).
    pub fn uds_antwort(&self, tx: u16, req: &[u8]) -> Option<Vec<u8>> {
        let sid = *req.first()?;
        let tx = if tx == 0x7DF && !self.uds.contains_key(&0x7DF) { 0x7E0 } else { tx };
        let Some(u) = self.uds.get(&tx) else {
            return None; // Gerät gibt es in der Aufnahme nicht: schweigt wie am Auto
        };
        let sitzung = self.sitzung.lock().unwrap().get(&tx).copied().unwrap_or(1);
        let exakt = u.g.antworten.get(&(sitzung, req.to_vec()));
        let irgendeine = || u.g.antworten.iter().filter(|((_, r), _)| r == req).map(|(_, s)| s).max_by_key(|s| s.iter().filter(|x| x.first().is_some_and(|r| r.first() != Some(&0x7F))).count());
        let antwort = match exakt.or_else(irgendeine) {
            Some(s) => self.waehle((tx, sitzung, req.to_vec()), s).into_iter().next(),
            None => {
                let s = u.g.standard.get(&sid).cloned();
                self.luecke(format!("UDS {tx:03X} s{sitzung:02X}: {}{}", hex(req), if s.is_some() { " (Standardablehnung)" } else { " (keine Antwort)" }));
                s
            }
        };
        // Sitzung nachführen
        if sid == 0x10 {
            if let Some(r) = antwort.as_ref().filter(|r| r.first() == Some(&0x50)) {
                self.sitzung.lock().unwrap().insert(tx, r.get(1).copied().unwrap_or(1));
            }
        }
        antwort
    }

    /// KWP2000-Antworten über TP 2.0 (leer = keine Antwort).
    pub fn kwp_antworten(&self, adr: u8, req: &[u8]) -> Vec<Vec<u8>> {
        let Some(g) = self.kwp.get(&adr) else { return Vec::new() };
        match g.antworten.get(&(0, req.to_vec())) {
            Some(s) => self.waehle((u16::from(adr) | 0x8000, 0, req.to_vec()), s),
            None => {
                let s = req.first().and_then(|sid| g.standard.get(sid)).cloned();
                self.luecke(format!("TP2.0 {adr:02X}: {}{}", hex(req), if s.is_some() { " (Standardablehnung)" } else { " (keine Antwort)" }));
                s.into_iter().collect()
            }
        }
    }

    /// Fahrgestellnummer in allen Antworten durch [`ANONYM_VIN`] ersetzen. Die
    /// Simulation macht das immer: sonst landen simulierte Scans im Verlauf des
    /// echten Fahrzeugs.
    pub fn vin_ersetzen(&mut self) {
        let Some(alt) = self.vin.replace(ANONYM_VIN.to_string()) else { return };
        let alt = alt.into_bytes();
        let saetze = self.uds.values_mut().map(|u| &mut u.g).chain(self.kwp.values_mut()).flat_map(|g| g.antworten.values_mut());
        for r in saetze.flatten().flatten() {
            ersetzen(r, &alt, ANONYM_VIN.as_bytes());
        }
    }

    /// Sitzungen auf „Standard“ zurück (wie Zündung aus/an).
    pub fn zuruecksetzen(&self) {
        self.sitzung.lock().unwrap().clear();
        self.reihum.lock().unwrap().clear();
        self.luecken.lock().unwrap().clear();
    }

    /// Kurzer Überblick.
    pub fn ueberblick(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "{}", crate::tr!("Aufnahme-Fahrzeug aus {a}", a = self.quelle.join(", ")));
        if let Some(v) = &self.vin {
            let _ = writeln!(s, "  VIN {v}");
        }
        for (tx, u) in &self.uds {
            let _ = writeln!(s, "  UDS    {tx:03X}/{:03X}  {}", u.rx, crate::tr!("{n} Anfragen", n = u.g.anfragen()));
        }
        for (a, g) in &self.kwp {
            let _ = writeln!(s, "  TP 2.0 {a:02X}       {}", crate::tr!("{n} Anfragen", n = g.anfragen()));
        }
        for a in &self.tunnel {
            let _ = writeln!(s, "  {}", crate::tr!("K-Leitung im Tunnel {a} — nicht nachgebildet", a = format!("{a:02X}")));
        }
        s
    }

    /// Textform. Mit `anonym`: Fahrgestellnummer, Wegfahrsperren-Kennung und Seriennummern
    /// ersetzt, Antworten gleich der Standardablehnung weggelassen.
    pub fn als_text(&self, anonym: bool) -> String {
        let vin = self.vin.as_deref().filter(|_| anonym).map(|v| v.as_bytes().to_vec());
        let ersetze = |d: &[u8]| -> Vec<u8> {
            let mut d = d.to_vec();
            if anonym {
                seriennummer_schwaerzen(&mut d);
            }
            if let Some(v) = &vin {
                ersetzen(&mut d, v, ANONYM_VIN.as_bytes());
            }
            if anonym {
                immo_kennung_entfernen(&mut d);
            }
            d
        };
        let mut s = String::new();
        let _ = writeln!(s, "{KOPF}");
        let _ = writeln!(s, "# Quelle: {}", self.quelle.join(", "));
        let _ = writeln!(s, "# Zeilen: uds <tx> <rx> <Sitzung> | Anfrage | Antwort");
        let _ = writeln!(s, "#         kwp <Adresse> | Anfrage | Antwort ; Antwort …   (mehrere Zeilen = reihum)");
        if let Some(v) = &self.vin {
            let _ = writeln!(s, "vin = {}", if anonym { ANONYM_VIN } else { v });
        }
        for a in &self.tunnel {
            let _ = writeln!(s, "tunnel {a:02X}");
        }
        for (tx, u) in &self.uds {
            for (sid, r) in &u.g.standard {
                let _ = writeln!(s, "uds-standard {tx:03X} {:03X} {sid:02X} | {}", u.rx, hex(r));
            }
            for ((sz, req), saetze) in &u.g.antworten {
                for satz in saetze {
                    if anonym && saetze.len() == 1 && req.first().and_then(|x| u.g.standard.get(x)) == satz.first() {
                        continue;
                    }
                    let _ = writeln!(s, "uds {tx:03X} {:03X} {sz:02X} | {} | {}", u.rx, hex(&ersetze(req)), satz.iter().map(|r| hex(&ersetze(r))).collect::<Vec<_>>().join(" ; "));
                }
            }
        }
        for (a, g) in &self.kwp {
            for (sid, r) in &g.standard {
                let _ = writeln!(s, "kwp-standard {a:02X} {sid:02X} | {}", hex(r));
            }
            for ((_, req), saetze) in &g.antworten {
                for satz in saetze {
                    if anonym && saetze.len() == 1 && satz.len() == 1 && req.first().and_then(|x| g.standard.get(x)) == satz.first() {
                        continue;
                    }
                    let _ = writeln!(s, "kwp {a:02X} | {} | {}", hex(&ersetze(req)), satz.iter().map(|r| hex(&ersetze(r))).collect::<Vec<_>>().join(" ; "));
                }
            }
        }
        s
    }

    fn text_einlesen(&mut self, text: &str) -> Result<()> {
        let bytes = |s: &str| crate::diagnosepaket::hex_bytes(s.trim());
        let zahl = |s: &str| u16::from_str_radix(s, 16);
        for (nr, zeile) in text.lines().enumerate() {
            let z = zeile.trim();
            if z.is_empty() || z.starts_with('#') {
                continue;
            }
            let fehler = || crate::tr!("Zeile {n}: {z}", n = nr + 1, z = z);
            let teile: Vec<&str> = z.split('|').collect();
            let kopf: Vec<&str> = teile[0].split_whitespace().collect();
            match kopf.first().copied() {
                Some("vin") => self.vin = z.split_once('=').map(|(_, v)| v.trim().to_string()),
                Some("tunnel") => {
                    self.tunnel.insert(u8::from_str_radix(kopf.get(1).with_context(fehler)?, 16).with_context(fehler)?);
                }
                Some("uds") if kopf.len() == 4 && teile.len() == 3 => {
                    let tx = zahl(kopf[1]).with_context(fehler)?;
                    let rx = zahl(kopf[2]).with_context(fehler)?;
                    let sz = u8::from_str_radix(kopf[3], 16).with_context(fehler)?;
                    let satz = teile[2].split(';').map(bytes).collect::<Result<Vec<_>>>().with_context(fehler)?;
                    let u = self.uds.entry(tx).or_insert_with(|| UdsGeraet { rx, g: Geraet::default() });
                    u.g.neu_eintrag(sz, bytes(teile[1]).with_context(fehler)?, satz);
                }
                Some("uds-standard") if kopf.len() == 4 && teile.len() == 2 => {
                    let tx = zahl(kopf[1]).with_context(fehler)?;
                    let rx = zahl(kopf[2]).with_context(fehler)?;
                    let sid = u8::from_str_radix(kopf[3], 16).with_context(fehler)?;
                    let u = self.uds.entry(tx).or_insert_with(|| UdsGeraet { rx, g: Geraet::default() });
                    u.g.standard.insert(sid, bytes(teile[1]).with_context(fehler)?);
                }
                Some("kwp") if kopf.len() == 2 && teile.len() == 3 => {
                    let a = u8::from_str_radix(kopf[1], 16).with_context(fehler)?;
                    let satz = teile[2].split(';').map(bytes).collect::<Result<Vec<_>>>().with_context(fehler)?;
                    self.kwp.entry(a).or_default().neu_eintrag(0, bytes(teile[1]).with_context(fehler)?, satz);
                }
                Some("kwp-standard") if kopf.len() == 3 && teile.len() == 2 => {
                    let a = u8::from_str_radix(kopf[1], 16).with_context(fehler)?;
                    let sid = u8::from_str_radix(kopf[2], 16).with_context(fehler)?;
                    self.kwp.entry(a).or_default().standard.insert(sid, bytes(teile[1]).with_context(fehler)?);
                }
                _ => bail!(fehler()),
            }
        }
        Ok(())
    }
}

/// Kennungen mit Seriennummern einzelner Bauteile (UDS): Seriennummer (F18C),
/// FAZIT-Kennung (F17C), Airbag-Bauteile (0702–0705).
const SERIEN_DIDS: &[u16] = &[0xF18C, 0xF17C, 0x0702, 0x0703, 0x0704, 0x0705];

/// In Antworten auf `SERIEN_DIDS` alle Buchstaben und Ziffern durch „0“ ersetzen
/// (Länge und Trennzeichen bleiben).
fn seriennummer_schwaerzen(d: &mut [u8]) {
    if d.len() > 3 && d[0] == 0x62 && SERIEN_DIDS.contains(&u16::from_be_bytes([d[1], d[2]])) {
        for b in &mut d[3..] {
            if b.is_ascii_alphanumeric() {
                *b = b'0';
            }
        }
    }
}

/// Jedes Vorkommen von `alt` in `d` durch `neu` (gleich lang) ersetzen.
fn ersetzen(d: &mut [u8], alt: &[u8], neu: &[u8]) {
    if alt.is_empty() || alt.len() != neu.len() || d.len() < alt.len() {
        return;
    }
    let mut i = 0;
    while i + alt.len() <= d.len() {
        if &d[i..i + alt.len()] == alt {
            d[i..i + alt.len()].copy_from_slice(neu);
            i += alt.len();
        } else {
            i += 1;
        }
    }
}

/// Wegfahrsperren-Kennung (14 Zeichen, „VWZ7Z0…“ / „AUZ…“ / „SKZ…“ …) ab dem vierten Zeichen durch Nullen ersetzen.
fn immo_kennung_entfernen(d: &mut [u8]) {
    let mut i = 0;
    while i + 14 <= d.len() {
        let w = &d[i..i + 14];
        // Aufbau wie „VWZ7Z0F1234567“: drei Buchstaben (Hersteller + Z), Ziffer, Z
        let kopf_ok = w[..3].iter().all(u8::is_ascii_uppercase) && w[2] == b'Z' && w[3].is_ascii_digit() && w[4] == b'Z';
        if kopf_ok && w[3..].iter().all(u8::is_ascii_alphanumeric) && w[3..].iter().filter(|b| b.is_ascii_digit()).count() >= 6 {
            d[i + 3..i + 14].fill(b'0');
            i += 14;
        } else {
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kleiner Mitschnitt: UDS mit Sitzungswechsel, wartender Antwort und
    /// Ablehnungen, dazu ein TP-2.0-Kanal mit KWP-Anfrage.
    const LOG: &str = "\
(1.000) can0 714#0322F19000000000
(1.010) can0 77E#037F227800000000
(1.050) can0 77E#037F222100000000
(1.200) can0 714#0322F19000000000
(1.210) can0 77E#100A62F190574157
(1.211) can0 714#3000000000000000
(1.215) can0 77E#215A5A5A36520000
(1.300) can0 714#0322220300000000
(1.310) can0 77E#037F223100000000
(1.400) can0 714#0322220400000000
(1.410) can0 77E#037F223100000000
(1.500) can0 714#0322220500000000
(1.510) can0 77E#037F223100000000
(1.600) can0 714#0210030000000000
(1.610) can0 77E#065003003201F400
(1.700) can0 714#0322220300000000
(1.710) can0 77E#0562220342AB0000
(2.000) can0 7E0#0322F19000000000
(9.000) can0 200#1FC000107E0301
(9.010) can0 21F#00D00003400701
(9.020) can0 740#A00F8AFF32FF
(9.030) can0 300#A10F8AFF4AFF
(9.040) can0 740#1000021A9B
(9.050) can0 300#B1
(9.060) can0 300#1000045A9B4142
(9.070) can0 740#B1
";

    #[test]
    fn mitschnitt_wird_zum_fahrzeug() {
        let mut f = Fahrzeug::default();
        f.mitschnitt_einlesen(LOG);
        f.fertig();
        let u = f.uds.get(&0x714).expect("Kombi erkannt");
        assert_eq!(u.rx, 0x77E);
        // 0x7E0 hat nie geantwortet: kein Gerät
        assert!(!f.uds.contains_key(&0x7E0));
        // Standardablehnung aus drei gleichen NRC
        assert_eq!(u.g.standard.get(&0x22), Some(&vec![0x7F, 0x22, 0x31]));
        // Positive Antwort wird bevorzugt (busy 0x21 vorher)
        let r = f.uds_antwort(0x714, &[0x22, 0xF1, 0x90]).unwrap();
        assert_eq!(&r[..3], &[0x62, 0xF1, 0x90]);
        // 0x2203 in der Standardsitzung abgelehnt, in der erweiterten gelesen
        assert_eq!(f.uds_antwort(0x714, &[0x22, 0x22, 0x03]), Some(vec![0x7F, 0x22, 0x31]));
        assert_eq!(f.uds_antwort(0x714, &[0x10, 0x03]).unwrap()[0], 0x50);
        assert_eq!(f.uds_antwort(0x714, &[0x22, 0x22, 0x03]), Some(vec![0x62, 0x22, 0x03, 0x42, 0xAB]));
        // Nie gefragt: Standardablehnung, als Lücke gemerkt
        assert_eq!(f.uds_antwort(0x714, &[0x22, 0x99, 0x99]), Some(vec![0x7F, 0x22, 0x31]));
        assert!(f.luecken().iter().any(|l| l.contains("22 99 99")));
        // TP 2.0
        assert_eq!(f.kwp_antworten(0x1F, &[0x1A, 0x9B]), vec![vec![0x5A, 0x9B, 0x41, 0x42]]);
        assert!(f.kwp_antworten(0x1F, &[0x1A, 0x9C]).is_empty());
    }

    #[test]
    fn textform_hin_und_zurueck() {
        let mut f = Fahrzeug::default();
        f.mitschnitt_einlesen(LOG);
        f.fertig();
        let t = f.als_text(false);
        let mut g = Fahrzeug::default();
        g.text_einlesen(&t).unwrap();
        g.fertig();
        assert_eq!(g.uds.get(&0x714).unwrap().g.antworten, f.uds.get(&0x714).unwrap().g.antworten);
        assert_eq!(g.kwp.get(&0x1F).unwrap().antworten, f.kwp.get(&0x1F).unwrap().antworten);
        assert_eq!(g.uds_antwort(0x714, &[0x22, 0x99, 0x99]), Some(vec![0x7F, 0x22, 0x31]));
    }

    #[test]
    fn anonym_ohne_vin_und_immo_kennung() {
        let mut f = Fahrzeug::default();
        let vin = b"WVWZZZ6RZDY123456";
        let mut d = vec![0x62, 0xF1, 0x90];
        d.extend_from_slice(vin);
        f.uds.insert(0x714, UdsGeraet { rx: 0x77E, g: Geraet::default() });
        f.uds.get_mut(&0x714).unwrap().g.neu_eintrag(1, vec![0x22, 0xF1, 0x90], vec![d]);
        let mut immo = vec![0x5A, 0x9B];
        immo.extend_from_slice(b"VWZ7Z0A1234567");
        f.kwp.entry(0x25).or_default().neu_eintrag(0, vec![0x1A, 0x9B], vec![immo]);
        f.fertig();
        assert_eq!(f.vin.as_deref(), Some("WVWZZZ6RZDY123456"));
        let t = f.als_text(true);
        assert!(!t.contains("44 59 31 32 33 34 35 36"), "VIN-Ende weg");
        assert!(t.contains(&hex(ANONYM_VIN.as_bytes())));
        let mut g = Fahrzeug::default();
        g.text_einlesen(&f.als_text(false)).unwrap();
        g.fertig();
        g.vin_ersetzen();
        assert_eq!(g.vin.as_deref(), Some(ANONYM_VIN));
        assert_eq!(&g.uds_antwort(0x714, &[0x22, 0xF1, 0x90]).unwrap()[3..], ANONYM_VIN.as_bytes());
        assert!(t.contains(&hex(b"VWZ00000000000")), "{t}");
        let mut serie = vec![0x62, 0xF1, 0x8C];
        serie.extend_from_slice(b"AB-12");
        seriennummer_schwaerzen(&mut serie);
        assert_eq!(&serie[3..], b"00-00");
    }
}
