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
//! - **K-Leitung im Tunnel** (Polo: ABS, Lenkhilfe): das Gespräch wird der Reihe
//!   nach nachgespielt — KW1281 schickt nach derselben Quittung nacheinander
//!   verschiedene Blöcke, eine Tabelle reicht dort nicht.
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
/// Anonyme Fahrgestellnummer, wenn keine brauchbare echte da ist (sonst siehe [`anonym_vin`]).
pub const ANONYM_VIN: &str = "WVWZZZ6RZXY000000";

/// Anonyme Fahrgestellnummer: Hersteller, Typ und Modelljahr (Stellen 1–10) bleiben,
/// damit Marke und Modell erkannt werden — sonst spielt etwa ein Ford-Paket als VW
/// nach. Ersetzt werden Werk und Seriennummer (Stellen 11–17), die das einzelne
/// Auto ausmachen.
pub fn anonym_vin(echt: &str) -> String {
    match echt.get(..10) {
        Some(kopf) if echt.len() == 17 && kopf.chars().all(|c| c.is_ascii_alphanumeric()) => format!("{kopf}{}", &ANONYM_VIN[10..]),
        _ => ANONYM_VIN.to_string(),
    }
}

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
    /// Steuergeräte-Adressen mit K-Leitung im Tunnel (z. B. 03, 44).
    pub tunnel: BTreeSet<u8>,
    /// Ziel am Kanalaufbau → (Antwort-ID, Gespräch der Reihe nach).
    pub tunnel_gespraech: BTreeMap<u8, (u16, Vec<TunnelSchritt>)>,
    pub vin: Option<String>,
    /// Woher die Aufnahme stammt (Dateinamen).
    pub quelle: Vec<String>,
    reihum: Mutex<HashMap<(u16, u8, Vec<u8>), usize>>,
    sitzung: Mutex<HashMap<u16, u8>>,
    luecken: Mutex<BTreeSet<String>>,
}

/// Ein Schritt im Tunnel: Nachricht des Testers und die Antworten darauf.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TunnelSchritt {
    /// Erster Schritt nach einem Kanalaufbau
    pub neu: bool,
    /// Nachricht des Testers (KW1281-Blockzähler auf 0 gesetzt)
    pub anfrage: Vec<u8>,
    pub antworten: Vec<Vec<u8>>,
}

/// KW1281-Block (`Länge Zähler Titel … 03`): Zähler auf 0, damit Gespräche
/// vergleichbar sind, auch wenn der Zähler anders läuft.
fn tunnel_norm(m: &[u8]) -> Vec<u8> {
    let mut m = m.to_vec();
    if m.len() >= 4 && usize::from(m[0]) + 1 == m.len() && m.last() == Some(&0x03) {
        m[1] = 0;
    }
    m
}

/// Ein laufender Tunnel beim Einlesen.
struct TunnelLauf {
    ziel: u8,
    rx: u32,
    neu: bool,
    tester: Vec<u8>,
    ecu: Vec<u8>,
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
        self.alle_vins().into_iter().next()
    }

    /// Alle Fahrgestellnummern in den Antworten (UDS 22 F1 90, OBD 09 02, KWP 1A 90),
    /// in dieser Reihenfolge und ohne doppelte. Eine Aufnahme aus mehreren Quellen kann
    /// mehrere enthalten — beim Anonymisieren müssen alle weg.
    fn alle_vins(&self) -> Vec<String> {
        let gueltig = |b: &[u8]| -> Option<String> {
            let s = std::str::from_utf8(b).ok()?.trim_matches(|c: char| c == '\0' || c == ' ');
            (s.len() == 17 && s.chars().all(|c| c.is_ascii_alphanumeric())).then(|| s.to_string())
        };
        let mut v: Vec<String> = Vec::new();
        let mut dazu = |saetze: &Vec<Vec<Vec<u8>>>, ab: usize| {
            for r in saetze.iter().flatten() {
                if let Some(n) = r.get(ab..).and_then(gueltig) {
                    if !v.contains(&n) {
                        v.push(n);
                    }
                }
            }
        };
        for (anfrage, ab) in [(&[0x22u8, 0xF1, 0x90][..], 3), (&[0x09, 0x02][..], 3)] {
            for u in self.uds.values() {
                for ((_, req), saetze) in &u.g.antworten {
                    if req == anfrage {
                        dazu(saetze, ab);
                    }
                }
            }
        }
        for g in self.kwp.values() {
            for ((_, req), saetze) in &g.antworten {
                if req == &[0x1A, 0x90] {
                    dazu(saetze, 2);
                }
            }
        }
        v
    }

    /// Paare (echt → anonym) für alle Fahrgestellnummern der Aufnahme.
    fn vin_ersatz(&self) -> Vec<(Vec<u8>, Vec<u8>)> {
        let mut alle = self.alle_vins();
        if let Some(v) = &self.vin {
            if !alle.contains(v) {
                alle.insert(0, v.clone());
            }
        }
        alle.iter().map(|v| (v.as_bytes().to_vec(), anonym_vin(v).into_bytes())).filter(|(a, n)| a != n && a.len() == n.len()).collect()
    }

    /// Einen Mitschnitt (candump -L oder Bildschirmformat) einlesen.
    pub fn mitschnitt_einlesen(&mut self, text: &str) {
        let mut dec = Decoder::new();
        let mut tunnel_ids = BTreeSet::new();
        let mut lauf: Option<TunnelLauf> = None;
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
                let rx = 0x700 + u32::from(f.data[2]);
                self.tunnel_gespraech.entry(adr).or_insert((rx as u16, Vec::new()));
                lauf = Some(TunnelLauf { ziel: adr, rx, neu: true, tester: Vec::new(), ecu: Vec::new() });
            } else if let Some(t) = lauf.as_mut().filter(|t| !f.extended && (f.id == 0x7A0 || f.id == t.rx)) {
                self.tunnel_frame(t, f.id == 0x7A0, &f.data);
                if f.data.first() == Some(&0xA8) {
                    lauf = None;
                }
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

    /// Ein Frame im Tunnel: Nachrichten zusammensetzen und als Schritte ablegen.
    fn tunnel_frame(&mut self, t: &mut TunnelLauf, vom_tester: bool, d: &[u8]) {
        let Some(&b0) = d.first() else { return };
        let op = b0 >> 4;
        let schritte = &mut self.tunnel_gespraech.entry(t.ziel).or_default().1;
        if vom_tester {
            if matches!(op, 2 | 3) {
                t.tester.extend_from_slice(&d[1..]);
            }
            if op == 3 && !t.tester.is_empty() {
                schritte.push(TunnelSchritt { neu: std::mem::take(&mut t.neu), anfrage: tunnel_norm(&t.tester), antworten: Vec::new() });
                t.tester.clear();
            }
        } else if op <= 3 {
            t.ecu.extend_from_slice(&d[1..]);
            if op == 1 || op == 3 {
                let m = std::mem::take(&mut t.ecu);
                // Antwort gehört zum letzten Schritt dieses Kanals
                if !t.neu {
                    if let Some(s) = schritte.last_mut() {
                        s.antworten.push(m);
                    }
                }
            }
        }
    }

    /// Simulierte Tunnel-Steuergeräte für einen virtuellen Bus.
    pub fn tunnel_sims(self: &std::sync::Arc<Self>) -> Vec<TunnelSim> {
        self.tunnel_gespraech
            .iter()
            .filter(|(_, (_, s))| !s.is_empty())
            .map(|(&ziel, (rx, _))| TunnelSim { f: self.clone(), ziel, rx: *rx, offen: false, pos: 0, puffer: Vec::new() })
            .collect()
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

    /// Alle Fahrgestellnummern in allen Antworten durch [`anonym_vin`] ersetzen. Die
    /// Simulation macht das immer: sonst landen simulierte Scans im Verlauf des
    /// echten Fahrzeugs.
    pub fn vin_ersetzen(&mut self) {
        let paare = self.vin_ersatz();
        let Some(v) = self.vin.clone().or_else(|| self.vin_suchen()) else { return };
        self.vin = Some(anonym_vin(&v));
        let saetze = self.uds.values_mut().map(|u| &mut u.g).chain(self.kwp.values_mut()).flat_map(|g| g.antworten.values_mut());
        for r in saetze.flatten().flatten() {
            for (alt, neu) in &paare {
                ersetzen(r, alt, neu);
            }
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
        for (ziel, (rx, g)) in &self.tunnel_gespraech {
            let a = format!("{:02X}", crate::ktunnel::adresse_fuer(*ziel));
            if g.is_empty() {
                let _ = writeln!(s, "  {}", crate::tr!("K-Leitung im Tunnel {a} — nicht nachgebildet", a = a));
            } else {
                let _ = writeln!(s, "  Tunnel {a}    {rx:03X}  {}", crate::tr!("{n} Schritte", n = g.len()));
            }
        }
        s
    }

    /// Textform. Mit `anonym`: Fahrgestellnummer, Wegfahrsperren-Kennung und Seriennummern
    /// ersetzt, Antworten gleich der Standardablehnung weggelassen, und statt der
    /// Dateinamen (oft mit Name oder Kennzeichen) nur „Aufnahme 1, Aufnahme 2 …“.
    pub fn als_text(&self, anonym: bool) -> String {
        let paare = if anonym { self.vin_ersatz() } else { Vec::new() };
        let ersetze = |d: &[u8]| -> Vec<u8> {
            let mut d = d.to_vec();
            if anonym {
                seriennummer_schwaerzen(&mut d);
            }
            for (alt, neu) in &paare {
                ersetzen(&mut d, alt, neu);
            }
            if anonym {
                immo_kennung_entfernen(&mut d);
            }
            d
        };
        let mut s = String::new();
        let _ = writeln!(s, "{KOPF}");
        let quelle = if anonym { (1..=self.quelle.len()).map(|n| format!("Aufnahme {n}")).collect::<Vec<_>>().join(", ") } else { self.quelle.join(", ") };
        let _ = writeln!(s, "# Quelle: {quelle}");
        let _ = writeln!(s, "# Zeilen: uds <tx> <rx> <Sitzung> | Anfrage | Antwort");
        let _ = writeln!(s, "#         kwp <Adresse> | Anfrage | Antwort ; Antwort …   (mehrere Zeilen = reihum)");
        if let Some(v) = &self.vin {
            let _ = writeln!(s, "vin = {}", if anonym { anonym_vin(v) } else { v.clone() });
        }
        for a in &self.tunnel {
            let _ = writeln!(s, "tunnel {a:02X}");
        }
        for (ziel, (rx, g)) in &self.tunnel_gespraech {
            let _ = writeln!(s, "tunnel-kanal {ziel:02X} {rx:03X}");
            for st in g {
                let _ = writeln!(s, "tunnel-schritt {ziel:02X} {} | {} | {}", if st.neu { "neu" } else { "-" }, hex(&ersetze(&st.anfrage)), st.antworten.iter().map(|r| hex(&ersetze(r))).collect::<Vec<_>>().join(" ; "));
            }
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
                Some("tunnel-kanal") if kopf.len() == 3 => {
                    let ziel = u8::from_str_radix(kopf[1], 16).with_context(fehler)?;
                    self.tunnel_gespraech.entry(ziel).or_default().0 = zahl(kopf[2]).with_context(fehler)?;
                }
                Some("tunnel-schritt") if kopf.len() == 3 && teile.len() == 3 => {
                    let ziel = u8::from_str_radix(kopf[1], 16).with_context(fehler)?;
                    let antworten = teile[2].split(';').filter(|t| !t.trim().is_empty()).map(bytes).collect::<Result<Vec<_>>>().with_context(fehler)?;
                    self.tunnel_gespraech.entry(ziel).or_default().1.push(TunnelSchritt { neu: kopf[2] == "neu", anfrage: bytes(teile[1]).with_context(fehler)?, antworten });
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

/// Kennungen 0x02E0–0x02EF: Bedeutung nicht bekannt, bei der Wegfahrsperre (Polo 6R)
/// und im Motor vorhanden, teils bei jedem Lesen anders. Zum Weitergeben vorsichtshalber
/// ganz auf 00 (Länge bleibt).
const UNBEKANNT_SCHWAERZEN: std::ops::RangeInclusive<u16> = 0x02E0..=0x02EF;

/// In Antworten auf `SERIEN_DIDS` alle Buchstaben und Ziffern durch „0“ ersetzen
/// (Länge und Trennzeichen bleiben), Antworten auf [`UNBEKANNT_SCHWAERZEN`] ganz auf 00.
fn seriennummer_schwaerzen(d: &mut [u8]) {
    if d.len() > 3 && d[0] == 0x62 && UNBEKANNT_SCHWAERZEN.contains(&u16::from_be_bytes([d[1], d[2]])) {
        d[3..].fill(0);
        return;
    }
    if d.len() > 3 && d[0] == 0x62 && SERIEN_DIDS.contains(&u16::from_be_bytes([d[1], d[2]])) {
        for b in &mut d[3..] {
            if b.is_ascii_alphanumeric() {
                *b = b'0';
            }
        }
    }
}

/// Ein K-Leitungs-Steuergerät hinter dem Gateway auf dem virtuellen Bus: antwortet
/// auf den Kanalaufbau mit der kurzen Tunnel-Antwort und spielt danach das
/// aufgenommene Gespräch der Reihe nach ab.
pub struct TunnelSim {
    f: std::sync::Arc<Fahrzeug>,
    ziel: u8,
    rx: u16,
    offen: bool,
    pos: usize,
    puffer: Vec<u8>,
}

impl TunnelSim {
    pub fn on_frame(&mut self, id: u16, d: &[u8]) -> Vec<(u16, Vec<u8>)> {
        if id == 0x200 && d.len() >= 2 && d[1] == 0xC0 {
            // Kanalaufbau (TP-2.0-Form oder Tunnel-Form); ein anderes Ziel schließt diesen
            self.offen = d[0] == self.ziel;
            self.puffer.clear();
            return if self.offen { vec![(0x200 + u16::from(self.ziel), vec![0x00, 0xD0, (self.rx & 0xFF) as u8])] } else { Vec::new() };
        }
        if !self.offen || id != 0x7A0 {
            return Vec::new();
        }
        let Some(&b0) = d.first() else { return Vec::new() };
        match b0 >> 4 {
            0xA if b0 == 0xA0 => return vec![(self.rx, vec![0xA1, 0x0F, 0x8A, 0xFF, 0x4A, 0xFF])],
            0xA if b0 == 0xA8 => self.offen = false,
            2 => self.puffer.extend_from_slice(&d[1..]),
            3 => {
                self.puffer.extend_from_slice(&d[1..]);
                let m = std::mem::take(&mut self.puffer);
                if !m.is_empty() {
                    return self.antwort(&m).iter().flat_map(|r| tunnel_frames(r)).map(|f| (self.rx, f)).collect();
                }
            }
            _ => {} // Quittungen
        }
        Vec::new()
    }

    /// Nächster passender Schritt ab der aktuellen Stelle (am Ende wieder von vorn).
    fn antwort(&mut self, m: &[u8]) -> Vec<Vec<u8>> {
        let schritte = &self.f.tunnel_gespraech[&self.ziel].1;
        let n = schritte.len();
        let norm = tunnel_norm(m);
        // Neue Anmeldung (5-Baud-Adresse): an einem Gesprächsanfang suchen
        let anfang = m.len() == 1 && schritte.iter().any(|s| s.neu && s.anfrage == norm);
        let treffer = (0..n).map(|i| (self.pos + i) % n).find(|&i| schritte[i].anfrage == norm && (!anfang || schritte[i].neu));
        match treffer {
            Some(i) => {
                self.pos = i + 1;
                schritte[i].antworten.clone()
            }
            None => {
                self.f.luecke(format!("Tunnel {:02X}: {} (keine Antwort)", self.ziel, hex(m)));
                Vec::new()
            }
        }
    }
}

/// Nachricht in Tunnel-Frames zerlegen (`2n` … `3n`, ohne Quittung).
fn tunnel_frames(m: &[u8]) -> Vec<Vec<u8>> {
    let teile: Vec<&[u8]> = if m.is_empty() { vec![&[][..]] } else { m.chunks(7).collect() };
    teile
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let op = if i + 1 == teile.len() { 0x30 } else { 0x20 };
            let mut f = vec![op | (i as u8 & 0x0F)];
            f.extend_from_slice(t);
            f
        })
        .collect()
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

    /// Tunnel zur Lenkhilfe (KW1281): Anmeldung, zwei Ident-Blöcke mit Quittung.
    const TUNNEL_LOG: &str = "\
(1.000) can0 200#09C0A0
(1.010) can0 209#00D0A9
(1.020) can0 7A0#A00F8AFF32FF
(1.030) can0 7A9#A10F8AFF4AFF
(1.040) can0 7A0#30C4
(1.050) can0 7A9#1055018A
(1.051) can0 7A0#B1
(1.060) can0 7A0#3075
(1.070) can0 7A9#100F01F6363230
(1.071) can0 7A0#B1
(1.080) can0 7A0#3003020903
(1.090) can0 7A9#10070346
(1.091) can0 7A0#B1
(1.100) can0 7A0#3003040903
(1.110) can0 7A9#1003050903
(1.120) can0 7A0#A8
";

    #[test]
    fn tunnel_wird_der_reihe_nach_nachgespielt() {
        let mut f = Fahrzeug::default();
        f.mitschnitt_einlesen(TUNNEL_LOG);
        f.fertig();
        assert!(f.tunnel.contains(&0x44), "Ziel 09 = Lenkhilfe 44");
        let (rx, g) = &f.tunnel_gespraech[&0x09];
        assert_eq!(*rx, 0x7A9);
        assert_eq!(g.len(), 4);
        assert!(g[0].neu && !g[1].neu);
        // Quittungs-Block mit Zähler 0 gespeichert
        assert_eq!(g[2].anfrage, vec![0x03, 0x00, 0x09, 0x03]);
        // Textform hin und zurück
        let mut h = Fahrzeug::default();
        h.text_einlesen(&f.als_text(false)).unwrap();
        assert_eq!(h.tunnel_gespraech, f.tunnel_gespraech);
        // Nachspielen: zwei gleiche Quittungen (anderer Zähler) liefern nacheinander
        // verschiedene Blöcke
        let f = std::sync::Arc::new(h);
        let mut t = f.tunnel_sims().pop().unwrap();
        assert_eq!(t.on_frame(0x200, &[0x09, 0xC0, 0xA0]), vec![(0x209, vec![0x00, 0xD0, 0xA9])]);
        assert_eq!(t.on_frame(0x7A0, &[0xA0, 0x0F, 0x8A, 0xFF, 0x32, 0xFF])[0].1[0], 0xA1);
        assert_eq!(t.on_frame(0x7A0, &[0x30, 0xC4]), vec![(0x7A9, vec![0x30, 0x55, 0x01, 0x8A])]);
        assert_eq!(t.on_frame(0x7A0, &[0x30, 0x75])[0].1, vec![0x30, 0x0F, 0x01, 0xF6, 0x36, 0x32, 0x30]);
        assert_eq!(t.on_frame(0x7A0, &[0x30, 0x03, 0x12, 0x09, 0x03])[0].1, vec![0x30, 0x07, 0x03, 0x46]);
        assert_eq!(t.on_frame(0x7A0, &[0x30, 0x03, 0x34, 0x09, 0x03])[0].1, vec![0x30, 0x03, 0x05, 0x09, 0x03]);
        // Unbekannte Nachricht: keine Antwort, als Lücke gemerkt
        assert!(t.on_frame(0x7A0, &[0x30, 0x04, 0x00, 0x29, 0x01, 0x03]).is_empty());
        assert!(f.luecken().iter().any(|l| l.starts_with("Tunnel 09")));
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

    /// Dateinamen tragen oft Kundenname oder Kennzeichen: im anonymen Export nicht.
    #[test]
    fn anonym_ohne_dateinamen_und_wieder_ladbar() {
        let dir = std::env::temp_dir().join(format!("ecuwb-anonym-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let name = "Erika_Musterfrau_XY-ZZ-999_Polo.log";
        let log = dir.join(name);
        std::fs::write(&log, "").unwrap();
        let a = Fahrzeug::laden(&log).unwrap();
        assert!(a.als_text(false).contains(name));
        let t = a.als_text(true);
        for teil in ["Erika", "Musterfrau", "XY-ZZ-999", name] {
            assert!(!t.contains(teil), "{teil} in {t}");
        }
        assert!(t.contains("# Quelle: Aufnahme 1"), "{t}");
        // der Export lässt sich wieder als virtuelle Aufnahme laden
        let export = dir.join("export.txt");
        std::fs::write(&export, &t).unwrap();
        let b = Fahrzeug::laden(&export).unwrap();
        assert_eq!(b.als_text(true).lines().skip(2).collect::<Vec<_>>(), t.lines().skip(2).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn anonym_behaelt_marke_und_ersetzt_alle_vins() {
        assert_eq!(anonym_vin("WVWZZZ6RZDY123456"), "WVWZZZ6RZDY000000");
        assert_eq!(anonym_vin("WF0XXXGCDX1234567"), "WF0XXXGCDXY000000");
        assert_eq!(anonym_vin("kaputt"), ANONYM_VIN);
        assert!(crate::marken::aus_vin(&anonym_vin("WF0XXXGCDX1234567")) == Some("Ford"));
        // Zwei verschiedene Nummern (z. B. Paket + Simulationslauf): beide müssen weg
        let mut f = Fahrzeug::default();
        let mut a = vec![0x49, 0x02, 0x01];
        a.extend_from_slice(ANONYM_VIN.as_bytes());
        let mut b = vec![0x49, 0x02, 0x01];
        b.extend_from_slice(b"WVWZZZ6RZDY123456");
        let mut c = vec![0x62, 0xF1, 0x90];
        c.extend_from_slice(b"WVWZZZ6RZDY654321");
        f.uds.insert(0x7E0, UdsGeraet { rx: 0x7E8, g: Geraet::default() });
        let g = &mut f.uds.get_mut(&0x7E0).unwrap().g;
        g.neu_eintrag(1, vec![0x09, 0x02], vec![a]);
        g.neu_eintrag(1, vec![0x09, 0x02], vec![b]);
        g.neu_eintrag(1, vec![0x22, 0xF1, 0x90], vec![c]);
        f.vin = Some(ANONYM_VIN.to_string());
        let t = f.als_text(true);
        assert!(!t.contains(&hex(b"DY123456")) && !t.contains(&hex(b"DY654321")), "{t}");
        f.vin_ersetzen();
        let t = f.als_text(false);
        assert!(!t.contains(&hex(b"DY123456")) && !t.contains(&hex(b"DY654321")), "{t}");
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
        assert!(t.contains(&hex(b"WVWZZZ6RZDY000000")));
        let mut g = Fahrzeug::default();
        g.text_einlesen(&f.als_text(false)).unwrap();
        g.fertig();
        g.vin_ersetzen();
        assert_eq!(g.vin.as_deref(), Some("WVWZZZ6RZDY000000"));
        assert_eq!(&g.uds_antwort(0x714, &[0x22, 0xF1, 0x90]).unwrap()[3..], b"WVWZZZ6RZDY000000");
        assert!(t.contains(&hex(b"VWZ00000000000")), "{t}");
        let mut serie = vec![0x62, 0xF1, 0x8C];
        serie.extend_from_slice(b"AB-12");
        seriennummer_schwaerzen(&mut serie);
        assert_eq!(&serie[3..], b"00-00");
        let mut unbekannt = vec![0x62, 0x02, 0xE4, 0x20, 0x68, 0x2E, 0x86];
        seriennummer_schwaerzen(&mut unbekannt);
        assert_eq!(&unbekannt[3..], &[0, 0, 0, 0]);
        let mut anderes = vec![0x62, 0x02, 0xF0, 0x12];
        seriennummer_schwaerzen(&mut anderes);
        assert_eq!(anderes[3], 0x12);
    }
}
