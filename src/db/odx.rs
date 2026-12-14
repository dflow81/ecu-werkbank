//! ODX/PDX-Import (ASAM MCD-2D) — nur für Daten, die der Nutzer rechtmäßig
//! besitzt (z. B. gekauft). Die Daten bleiben ausschließlich in der eigenen
//! Datenbank: Quelle `ODX`/`PDX`, nie exportiert ([`super::darf_weitergeben`]),
//! nie über die REST-Schnittstelle ausgegeben.
//!
//! Übernommen wird ein bewusst kleiner Teil:
//! - Diagnose-Schichten (`BASE-VARIANT`, `ECU-VARIANT`) → Steuergeräte
//! - `DTC` → Fehlercodes mit Text
//! - `DIAG-SERVICE` mit Anfrage `0x22 <DID>` (ReadDataByIdentifier) → DIDs mit Namen;
//!   Umrechnung `IDENTICAL`, `LINEAR`, `SCALE-LINEAR` mit überall gleichen
//!   Koeffizienten, `TEXTTABLE` als Wertetexte (Rohwert → Text, kleine Bereiche
//!   werden aufgezählt). Andere Arten (abschnittsweise verschieden, `RAT-FUNC`,
//!   `TAB-INTP`, `COMPUCODE` …) bleiben Rohwert, mit Hinweis.
//! - `DIAG-SERVICE` mit Anfrage `0x2E <DID>` (WriteDataByIdentifier) → Codierbits:
//!   Felder mit 1 Bit als Bit, mit 8 Bit als ganzes Byte (auch in `STRUCTURE`).
//!   Genommen wird Kennung 0x0600, sonst der einzige solche Dienst des Steuergeräts.
//!
//! PDX ist ein ZIP mit ODX-Dateien (gespeichert oder „deflate“).

use super::paket::{Datenpaket, PaketCodierung, PaketDid, PaketFehler, PaketHersteller, PaketQuelle, PaketSteuergeraet, PaketWerttext};
use anyhow::{bail, Context, Result};
use std::collections::HashMap;

/// Text eines direkten Kind-Elements.
pub(crate) fn kind_text<'a>(n: roxmltree::Node<'a, 'a>, name: &str) -> Option<&'a str> {
    n.children().find(|c| c.has_tag_name(name)).and_then(|c| c.text()).map(str::trim).filter(|t| !t.is_empty())
}

pub(crate) fn name(n: roxmltree::Node) -> String {
    kind_text(n, "LONG-NAME").or_else(|| kind_text(n, "SHORT-NAME")).unwrap_or("").to_string()
}

/// Zahl wie in ODX (dezimal, manchmal 0x…).
pub(crate) fn zahl(s: &str) -> Option<u32> {
    let s = s.trim();
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

/// Ergebnis einer ODX-Datei: Steuergeräte und Hinweise auf Teile, die nicht
/// übernommen werden konnten (z. B. eine Umrechnung, die sich nicht abbilden lässt).
#[derive(Debug, Default)]
pub struct OdxInhalt {
    pub steuergeraete: Vec<PaketSteuergeraet>,
    pub hinweise: Vec<String>,
}

/// Codierung steht bei VW-Steuergeräten unter dieser Kennung (Lang-Codierung).
const CODIER_KENNUNG_VW: u16 = 0x0600;

/// Eine ODX-Datei lesen → Steuergeräte mit Fehlern, DIDs (mit Umrechnung oder
/// Wertetexten) und Codierbits.
pub fn steuergeraete_aus_odx(xml: &str) -> Result<OdxInhalt> {
    let doc = roxmltree::Document::parse_with_options(xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).context("ODX ist kein gültiges XML")?;
    if !doc.root_element().has_tag_name("ODX") {
        bail!(crate::tr!("Keine ODX-Datei (Wurzel ist <{a}>)", a = doc.root_element().tag_name().name()));
    }
    // Anfragen: ID → (SID, DID) (SID + Parameter mit SEMANTIC="ID")
    let mut anfragen: HashMap<&str, (u32, u16, roxmltree::Node)> = HashMap::new();
    for req in doc.descendants().filter(|n| n.has_tag_name("REQUEST")) {
        let Some(id) = req.attribute("ID") else { continue };
        let mut sid = None;
        let mut did = None;
        for p in req.descendants().filter(|n| n.has_tag_name("PARAM")) {
            let wert = kind_text(p, "CODED-VALUE").and_then(zahl);
            match p.attribute("SEMANTIC") {
                Some("SERVICE-ID") => sid = wert,
                Some("ID") | Some("DATA-ID") => did = did.or(wert),
                _ => {}
            }
        }
        if let (Some(s), Some(d)) = (sid, did.and_then(|d| u16::try_from(d).ok())) {
            anfragen.insert(id, (s, d, req));
        }
    }
    let skalierung = Skalierung::aus(&doc);
    let mut inhalt = OdxInhalt::default();
    for schicht in doc.descendants().filter(|n| n.has_tag_name("BASE-VARIANT") || n.has_tag_name("ECU-VARIANT")) {
        let mut sg = PaketSteuergeraet { name: name(schicht), protokoll: "UDS".into(), ..Default::default() };
        if sg.name.is_empty() {
            continue;
        }
        for d in schicht.descendants().filter(|n| n.has_tag_name("DTC")) {
            let code = kind_text(d, "DISPLAY-TROUBLE-CODE")
                .map(str::to_string)
                .or_else(|| kind_text(d, "TROUBLE-CODE").and_then(zahl).map(|c| format!("{c:06X}")));
            let text = kind_text(d, "TEXT").unwrap_or("").to_string();
            if let Some(code) = code {
                sg.fehler.push(PaketFehler { code, text });
            }
        }
        // Schreibdienste (0x2E) mit Bitfeldern: Kandidaten für die Codierung
        let mut codier_kandidaten: Vec<(u16, Vec<PaketCodierung>, Vec<String>)> = Vec::new();
        for dienst in schicht.descendants().filter(|n| n.has_tag_name("DIAG-SERVICE")) {
            let Some(r) = dienst.children().find(|c| c.has_tag_name("REQUEST-REF")).and_then(|r| r.attribute("ID-REF")) else { continue };
            let Some(&(sid, did, anfrage)) = anfragen.get(r) else { continue };
            match sid {
                0x22 if !sg.dids.iter().any(|d| d.did == did) => {
                    // Umrechnung aus der positiven Antwort (erster Datenparameter)
                    let antwort = dienst.descendants().find(|c| c.has_tag_name("POS-RESPONSE-REF")).and_then(|r| r.attribute("ID-REF"));
                    let (umrechnung, einheit) = antwort.and_then(|a| skalierung.fuer_antwort(a)).unwrap_or((Umrechnung::Linear(1.0, 0.0), String::new()));
                    let mut d = PaketDid { did, name: name(dienst), einheit, faktor: 1.0, offset: 0.0, texte: Vec::new() };
                    match umrechnung {
                        Umrechnung::Linear(f, o) => (d.faktor, d.offset) = (f, o),
                        Umrechnung::Texte(t) => d.texte = t.into_iter().map(|(wert, text)| PaketWerttext { wert, text }).collect(),
                        Umrechnung::Nicht(grund) => inhalt.hinweise.push(crate::tr!(
                            "{s}: Kennung {d} „{n}“ — {g}; übernommen ohne Umrechnung (Rohwert).",
                            s = &sg.name,
                            d = format!("{did:04X}"),
                            n = &d.name,
                            g = grund
                        )),
                    }
                    sg.dids.push(d);
                }
                0x2E => {
                    let (bits, ausgelassen) = skalierung.codierfelder(anfrage);
                    if !bits.is_empty() || !ausgelassen.is_empty() {
                        codier_kandidaten.push((did, bits, ausgelassen));
                    }
                }
                _ => {}
            }
        }
        // Codierung: Kennung 0x0600, sonst der einzige Schreibdienst mit Bitfeldern
        let gewaehlt = match codier_kandidaten.iter().position(|(d, _, _)| *d == CODIER_KENNUNG_VW) {
            Some(i) => Some(i),
            None if codier_kandidaten.len() == 1 => Some(0),
            None => {
                if codier_kandidaten.len() > 1 {
                    let liste = codier_kandidaten.iter().map(|(d, _, _)| format!("{d:04X}")).collect::<Vec<_>>().join(", ");
                    inhalt.hinweise.push(crate::tr!("{s}: mehrere Schreibdienste mit Bitfeldern ({l}) — welcher die Codierung ist, ist unklar; nicht übernommen.", s = &sg.name, l = liste));
                }
                None
            }
        };
        if let Some(i) = gewaehlt {
            let (did, bits, ausgelassen) = codier_kandidaten.swap_remove(i);
            if !ausgelassen.is_empty() {
                inhalt.hinweise.push(crate::tr!("{s}: Codierfelder nicht übernommen: {l}", s = &sg.name, l = ausgelassen.join("; ")));
            }
            sg.codier_kennung = Some(did);
            sg.codierung = bits;
        }
        // ODX nennt weder Teilenummer, Adresse noch CAN-IDs: Codierbits zeigt die Diagnose
        // erst mit Teilenummer und Adresse, Wertetexte dieses Geräts erst mit der Anfrage-ID
        // (ohne sie nur, wenn alle Geräte dieselben Texte haben)
        let hat_texte = sg.dids.iter().any(|d| !d.texte.is_empty());
        let codier_fehlt = !sg.codierung.is_empty() && (sg.teilenummer.is_empty() || sg.adresse.is_none());
        if codier_fehlt || (hat_texte && sg.tx.is_none()) {
            inhalt.hinweise.push(crate::tr!(
                "{s}: Teilenummer, Diagnoseadresse und CAN-Anfrage-ID stehen nicht im ODX — bitte im Datenbank-Editor nachtragen. Codierbits zeigt die Diagnose erst mit Teilenummer und Adresse, die Wertetexte dieses Geräts erst mit der Anfrage-ID.",
                s = &sg.name
            ));
        }
        inhalt.steuergeraete.push(sg);
    }
    Ok(inhalt)
}

/// Umrechnung eines Datenobjekts, wie sie sich in die Fahrzeug-Datenbank übernehmen lässt.
#[derive(Debug, Clone, PartialEq)]
enum Umrechnung {
    /// physikalisch = faktor · roh + offset
    Linear(f64, f64),
    /// Rohwert → Text (Texttabelle)
    Texte(Vec<(u64, String)>),
    /// nicht abbildbar (Grund)
    Nicht(String),
}

/// Höchstens so viele Einträge entstehen aus den Bereichen einer Texttabelle.
const TEXTE_HOECHSTENS: u64 = 1024;

/// Umrechnungen aus ODX: Antwort → Datenobjekt (DOP) → COMPU-METHOD und Einheit.
struct Skalierung<'a, 'i> {
    /// Antwort-ID → Datenfelder (DOP-ID, Bitposition): Parameter mit DOP-REF
    /// je Antwort die Datenfelder: (Datenobjekt, Byteposition falls angegeben, Bitposition)
    antwort_dop: HashMap<&'a str, Vec<(&'a str, Option<u32>, u32)>>,
    /// DOP-ID → (Umrechnung, Einheiten-ID, Bitlänge)
    dop: HashMap<&'a str, (Umrechnung, Option<&'a str>, Option<u32>)>,
    /// STRUCTURE-ID → Knoten (Parameter mit eigenen Bytepositionen)
    struktur: HashMap<&'a str, roxmltree::Node<'a, 'i>>,
    /// Einheiten-ID → Anzeigename
    einheit: HashMap<&'a str, String>,
}

impl<'a, 'i> Skalierung<'a, 'i> {
    fn aus(doc: &'a roxmltree::Document<'i>) -> Self {
        let mut s = Skalierung { antwort_dop: HashMap::new(), dop: HashMap::new(), struktur: HashMap::new(), einheit: HashMap::new() };
        for u in doc.descendants().filter(|n| n.has_tag_name("UNIT")) {
            if let (Some(id), Some(t)) = (u.attribute("ID"), kind_text(u, "DISPLAY-NAME")) {
                s.einheit.insert(id, t.trim().to_string());
            }
        }
        for a in doc.descendants().filter(|n| n.has_tag_name("POS-RESPONSE")) {
            let Some(id) = a.attribute("ID") else { continue };
            let felder: Vec<(&str, Option<u32>, u32)> = a
                .children()
                .filter(|c| c.has_tag_name("PARAMS"))
                .flat_map(|ps| ps.children().filter(|p| p.has_tag_name("PARAM") && p.attribute("SEMANTIC").is_none_or(|x| x == "DATA")))
                .filter_map(|p| {
                    let d = p.children().find(|c| c.has_tag_name("DOP-REF")).and_then(|r| r.attribute("ID-REF"))?;
                    Some((d, kind_text(p, "BYTE-POSITION").and_then(zahl), kind_text(p, "BIT-POSITION").and_then(zahl).unwrap_or(0)))
                })
                .collect();
            s.antwort_dop.insert(id, felder);
        }
        for d in doc.descendants().filter(|n| n.has_tag_name("DATA-OBJECT-PROP")) {
            let Some(id) = d.attribute("ID") else { continue };
            let einheit = d.descendants().find(|c| c.has_tag_name("UNIT-REF")).and_then(|r| r.attribute("ID-REF"));
            let umrechnung = d.descendants().find(|c| c.has_tag_name("COMPU-METHOD")).map(umrechnung).unwrap_or(Umrechnung::Linear(1.0, 0.0));
            let bits = d.descendants().find(|c| c.has_tag_name("DIAG-CODED-TYPE")).and_then(|c| kind_text(c, "BIT-LENGTH")).and_then(zahl);
            s.dop.insert(id, (umrechnung, einheit, bits));
        }
        for st in doc.descendants().filter(|n| n.has_tag_name("STRUCTURE")) {
            if let Some(id) = st.attribute("ID") {
                s.struktur.insert(id, st);
            }
        }
        s
    }

    /// Umrechnung und Einheit der Antwort. Die Anzeige wertet die ganze Antwort aus;
    /// darum nur bei genau einem Datenfeld aus ganzen Bytes — sonst ein Grund.
    fn fuer_antwort(&self, antwort: &str) -> Option<(Umrechnung, String)> {
        let nicht = |g: String| Some((Umrechnung::Nicht(g), String::new()));
        let felder = self.antwort_dop.get(antwort)?;
        let &(dop, bytepos, bitpos) = match felder.as_slice() {
            [f] => f,
            [] => return nicht(crate::tr!("Antwort ohne Datenfeld")),
            v => return nicht(crate::tr!("Antwort mit {n} Feldern (die Anzeige liest die ganze Antwort)", n = v.len())),
        };
        if self.struktur.contains_key(dop) {
            return nicht(crate::tr!("Antwort ist eine Struktur aus mehreren Feldern"));
        }
        // Byte 0 ist die Dienstkennung, 1–2 die DID: die Daten beginnen bei Byte 3
        if let Some(b) = bytepos.filter(|&b| b != 3) {
            return nicht(crate::tr!("Feld beginnt erst bei Byte {b} (die Anzeige liest ab Byte 3)", b = b));
        }
        let (u, e, bits) = self.dop.get(dop)?;
        if bitpos != 0 || bits.is_some_and(|b| b % 8 != 0) {
            return nicht(crate::tr!("Feld mit {b} Bit ab Bit {p} (keine ganzen Bytes)", b = bits.map(|b| b.to_string()).unwrap_or_else(|| "?".into()), p = bitpos));
        }
        let einheit = match u {
            Umrechnung::Texte(_) => String::new(),
            _ => e.and_then(|e| self.einheit.get(e)).cloned().unwrap_or_default(),
        };
        Some((u.clone(), einheit))
    }

    /// Bitfelder einer Schreib-Anfrage (0x2E) als Codiereinträge. Bytepositionen
    /// zählen in ODX ab der Dienstkennung; die Codierung beginnt nach SID und
    /// 2 Byte Kennung. Felder in einer STRUCTURE liegen relativ zu deren Parameter.
    /// Liefert (Einträge, nicht übernommene Felder als „Name (Grund)“).
    fn codierfelder(&self, anfrage: roxmltree::Node) -> (Vec<PaketCodierung>, Vec<String>) {
        let mut out = Vec::new();
        let mut ausgelassen = Vec::new();
        if let Some(params) = anfrage.children().find(|c| c.has_tag_name("PARAMS")) {
            self.felder(params, 0, 0, &mut out, &mut ausgelassen);
        }
        (out, ausgelassen)
    }

    fn felder(&self, params: roxmltree::Node, basis: u32, tiefe: u8, out: &mut Vec<PaketCodierung>, ausgelassen: &mut Vec<String>) {
        for p in params.children().filter(|c| c.has_tag_name("PARAM")) {
            if p.attribute("SEMANTIC").is_some_and(|s| s != "DATA") || p.children().any(|c| c.has_tag_name("CODED-VALUE")) {
                continue; // Dienstkennung, Kennung, feste Werte
            }
            let Some(dop) = p.children().find(|c| c.has_tag_name("DOP-REF")).and_then(|r| r.attribute("ID-REF")) else { continue };
            let n = name(p);
            let mut weg = |grund: String| ausgelassen.push(format!("{} ({grund})", if n.is_empty() { "?" } else { &n }));
            let Some(byte) = kind_text(p, "BYTE-POSITION").and_then(zahl).map(|b| basis + b) else {
                weg(crate::tr!("ohne Byteposition"));
                continue;
            };
            let bit = kind_text(p, "BIT-POSITION").and_then(zahl).unwrap_or(0);
            if let Some(st) = self.struktur.get(dop) {
                if let (Some(innen), true) = (st.children().find(|c| c.has_tag_name("PARAMS")), tiefe < 4) {
                    self.felder(innen, byte, tiefe + 1, out, ausgelassen);
                }
                continue;
            }
            let Some(&(_, _, laenge)) = self.dop.get(dop) else {
                weg(crate::tr!("Datenobjekt {d} fehlt", d = dop));
                continue;
            };
            // Bytes vor der Codierung: SID + 2 Byte Kennung (`byte` ist schon absolut)
            let Some(cbyte) = byte.checked_sub(3).and_then(|b| u16::try_from(b).ok()) else {
                weg(crate::tr!("liegt vor der Codierung"));
                continue;
            };
            if n.is_empty() {
                weg(crate::tr!("ohne Namen"));
                continue;
            }
            match (laenge, bit) {
                (Some(1), b) if b < 8 => out.push(PaketCodierung { byte: cbyte, bit: Some(b as u8), name: n, benoetigt: Vec::new(), schliesst_aus: Vec::new() }),
                (Some(8), 0) => out.push(PaketCodierung { byte: cbyte, bit: None, name: n, benoetigt: Vec::new(), schliesst_aus: Vec::new() }),
                (Some(l), b) => weg(crate::tr!("{l} Bit ab Bit {b} — nur 1 Bit oder ein ganzes Byte lässt sich eintragen", l = l, b = b)),
                (None, _) => weg(crate::tr!("Bitlänge unbekannt")),
            }
        }
    }
}

/// Umrechnung einer COMPU-METHOD.
fn umrechnung(m: roxmltree::Node) -> Umrechnung {
    let kategorie = kind_text(m, "CATEGORY").unwrap_or("").trim().to_string();
    let skalen: Vec<roxmltree::Node> = m
        .children()
        .find(|c| c.has_tag_name("COMPU-INTERNAL-TO-PHYS"))
        .and_then(|i| i.children().find(|c| c.has_tag_name("COMPU-SCALES")))
        .map(|s| s.children().filter(|c| c.has_tag_name("COMPU-SCALE")).collect())
        .unwrap_or_default();
    match kategorie.as_str() {
        "IDENTICAL" => Umrechnung::Linear(1.0, 0.0),
        "LINEAR" | "SCALE-LINEAR" => {
            let koeffizienten: Vec<Option<(f64, f64)>> = skalen.iter().map(|s| linear(*s)).collect();
            match koeffizienten.first() {
                Some(Some(erste)) if koeffizienten.iter().all(|k| k.is_some_and(|k| nah(k, *erste))) => Umrechnung::Linear(erste.0, erste.1),
                Some(_) if koeffizienten.len() > 1 => Umrechnung::Nicht(crate::tr!("abschnittsweise Umrechnung mit {n} verschiedenen Abschnitten", n = koeffizienten.len())),
                _ => Umrechnung::Nicht(crate::tr!("lineare Umrechnung ohne lesbare Koeffizienten")),
            }
        }
        "TEXTTABLE" => texttabelle(&skalen),
        "" => Umrechnung::Nicht(crate::tr!("Umrechnung ohne Kategorie")),
        k => Umrechnung::Nicht(crate::tr!("Umrechnungsart {k} wird nicht unterstützt", k = k)),
    }
}

fn nah(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() <= 1e-12 * a.0.abs().max(1.0) && (a.1 - b.1).abs() <= 1e-12 * a.1.abs().max(1.0)
}

/// Koeffizienten einer Skala: `physikalisch = (V0 + V1 · roh) / D` → (V1/D, V0/D).
fn linear(skala: roxmltree::Node) -> Option<(f64, f64)> {
    let werte = |tag: &str| -> Vec<f64> {
        skala
            .descendants()
            .find(|c| c.has_tag_name(tag))
            .map(|n| n.children().filter(|c| c.has_tag_name("V")).filter_map(|v| v.text()?.trim().parse().ok()).collect())
            .unwrap_or_default()
    };
    let zaehler = werte("COMPU-NUMERATOR");
    let nenner = werte("COMPU-DENOMINATOR").first().copied().unwrap_or(1.0);
    let (v0, v1) = (*zaehler.first()?, *zaehler.get(1)?);
    (nenner != 0.0).then(|| (v1 / nenner, v0 / nenner))
}

/// Grenze einer Texttabellen-Skala.
#[derive(Debug, PartialEq)]
enum Grenze {
    /// nicht angegeben
    Fehlt,
    /// ganzzahliger Rohwert (eingeschlossen)
    Wert(u64),
    /// offene Grenze unter 0: der Bereich ist leer
    Leer,
    /// unendlich, keine ganze Zahl, negativ oder zu groß
    Ungueltig,
}

/// Größter Rohwert, den eine Texttabelle nennen darf (exakt als f64 darstellbar).
const GRENZE_HOECHSTENS: f64 = 9_007_199_254_740_992.0; // 2^53

/// Grenze einer Skala; „OPEN“ schließt den Wert aus (`schritt` +1 unten, −1 oben).
fn grenze(skala: roxmltree::Node, tag: &str, schritt: i64) -> Grenze {
    let Some(n) = skala.children().find(|c| c.has_tag_name(tag)) else { return Grenze::Fehlt };
    let art = n.attribute("INTERVAL-TYPE").unwrap_or("CLOSED");
    let Some(w) = n.text().and_then(|t| t.trim().parse::<f64>().ok()) else { return Grenze::Ungueltig };
    if art == "INFINITE" || w.fract() != 0.0 || !(0.0..GRENZE_HOECHSTENS).contains(&w) {
        return Grenze::Ungueltig;
    }
    let w = w as i64 + if art == "OPEN" { schritt } else { 0 };
    u64::try_from(w).map(Grenze::Wert).unwrap_or(Grenze::Leer)
}

/// Texttabelle: je Skala ein Rohwert oder ein kleiner Bereich mit Text (COMPU-CONST/VT).
fn texttabelle(skalen: &[roxmltree::Node]) -> Umrechnung {
    let mut out: Vec<(u64, String)> = Vec::new();
    for s in skalen {
        let Some(text) = s.descendants().find(|c| c.has_tag_name("COMPU-CONST")).and_then(|c| kind_text(c, "VT")) else { continue };
        let ungueltig = || Umrechnung::Nicht(crate::tr!("Texttabelle mit offenem oder nicht ganzzahligem Bereich"));
        let Grenze::Wert(von) = grenze(*s, "LOWER-LIMIT", 1) else { return ungueltig() };
        let bis = match grenze(*s, "UPPER-LIMIT", -1) {
            Grenze::Fehlt => von,
            Grenze::Wert(b) => b,
            Grenze::Leer => continue,
            Grenze::Ungueltig => return ungueltig(),
        };
        if bis < von {
            continue;
        }
        if out.len() as u64 + (bis - von + 1) > TEXTE_HOECHSTENS {
            return Umrechnung::Nicht(crate::tr!("Texttabelle mit mehr als {n} Werten", n = TEXTE_HOECHSTENS));
        }
        for w in von..=bis {
            out.retain(|(x, _)| *x != w); // bei Überschneidung gilt die spätere Skala
            out.push((w, text.to_string()));
        }
    }
    if out.is_empty() {
        return Umrechnung::Nicht(crate::tr!("Texttabelle ohne Texte"));
    }
    out.sort_by_key(|(w, _)| *w);
    Umrechnung::Texte(out)
}

/// Dateien aus einem ZIP (PDX) lesen: (Name, Inhalt). Unterstützt „stored“ und „deflate“.
pub fn zip_eintraege(daten: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let u16le = |i: usize| -> Result<u16> { Ok(u16::from_le_bytes(daten.get(i..i + 2).context("ZIP zu kurz")?.try_into()?)) };
    let u32le = |i: usize| -> Result<u32> { Ok(u32::from_le_bytes(daten.get(i..i + 4).context("ZIP zu kurz")?.try_into()?)) };
    // Zentralverzeichnis über den End-Datensatz finden (Größen stimmen dort immer)
    let ende = (0..daten.len().saturating_sub(21)).rev().find(|&i| daten[i..].starts_with(b"PK\x05\x06")).context(crate::tr!("Kein ZIP (PDX) — Ende-Kennung fehlt"))?;
    let anzahl = usize::from(u16le(ende + 10)?);
    let mut pos = u32le(ende + 16)? as usize;
    let mut out = Vec::new();
    for _ in 0..anzahl {
        if !daten.get(pos..).is_some_and(|d| d.starts_with(b"PK\x01\x02")) {
            bail!(crate::tr!("ZIP-Verzeichnis beschädigt"));
        }
        let methode = u16le(pos + 10)?;
        let gepackt = u32le(pos + 20)? as usize;
        let groesse = u32le(pos + 24)? as usize;
        let (nl, el, kl) = (usize::from(u16le(pos + 28)?), usize::from(u16le(pos + 30)?), usize::from(u16le(pos + 32)?));
        let lokal = u32le(pos + 42)? as usize;
        let name = String::from_utf8_lossy(daten.get(pos + 46..pos + 46 + nl).context("ZIP-Name")?).to_string();
        pos += 46 + nl + el + kl;
        if name.ends_with('/') {
            continue;
        }
        if !daten.get(lokal..).is_some_and(|d| d.starts_with(b"PK\x03\x04")) {
            bail!(crate::tr!("ZIP-Eintrag {a} beschädigt", a = name));
        }
        let start = lokal + 30 + usize::from(u16le(lokal + 26)?) + usize::from(u16le(lokal + 28)?);
        let roh = daten.get(start..start + gepackt).context(crate::tr!("ZIP-Eintrag {a} abgeschnitten", a = name))?;
        let inhalt = match methode {
            0 => roh.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(roh, groesse.max(1) * 2 + 1024).map_err(|e| anyhow::anyhow!(crate::tr!("ZIP-Eintrag {a} entpacken: {e:?}", a = name, e = e)))?,
            m => bail!(crate::tr!("ZIP-Eintrag {a}: Packverfahren {m} wird nicht unterstützt", a = name, m = m)),
        };
        out.push((name, inhalt));
    }
    Ok(out)
}

/// ODX- oder PDX-Datei lesen und als Datenpaket aufbereiten (für [`super::Db::paket_importieren_lokal`]).
/// Dazu Hinweise auf Teile, die nicht übernommen werden konnten.
pub fn lesen(pfad: &std::path::Path, hersteller: &str) -> Result<(Datenpaket, super::QuellArt, Vec<String>)> {
    let daten = std::fs::read(pfad).with_context(|| crate::tr!("{a} lesen", a = pfad.display()))?;
    let pdx = daten.starts_with(b"PK");
    let mut steuergeraete = Vec::new();
    let mut hinweise = Vec::new();
    if pdx {
        for (name, inhalt) in zip_eintraege(&daten)? {
            let n = name.to_ascii_lowercase();
            if n.ends_with(".odx") || n.contains(".odx-") {
                let i = steuergeraete_aus_odx(&String::from_utf8_lossy(&inhalt)).with_context(|| crate::tr!("in {a}", a = name))?;
                steuergeraete.extend(i.steuergeraete);
                hinweise.extend(i.hinweise);
            }
        }
    } else {
        let i = steuergeraete_aus_odx(&String::from_utf8_lossy(&daten))?;
        steuergeraete = i.steuergeraete;
        hinweise = i.hinweise;
    }
    if steuergeraete.is_empty() {
        bail!(crate::tr!("Keine Steuergeräte (BASE-VARIANT/ECU-VARIANT) in {a} gefunden.", a = pfad.display()));
    }
    let dateiname = pfad.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let p = Datenpaket {
        quelle: PaketQuelle { name: dateiname, version: String::new(), lizenz: crate::tr!("eigene Lizenz des Nutzers — nicht weitergeben"), herkunft: pfad.display().to_string(), nur_lokal: false },
        hersteller: vec![PaketHersteller { name: hersteller.to_string(), wmi: Vec::new(), steuergeraete }],
        ..Default::default()
    };
    Ok((p, if pdx { super::QuellArt::Pdx } else { super::QuellArt::Odx }, hinweise))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Erfundenes Mini-ODX im Aufbau der Norm (keine echten Herstellerdaten).
    const BEISPIEL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ODX MODEL-VERSION="2.2.0">
  <DIAG-LAYER-CONTAINER ID="DLC_Test">
    <SHORT-NAME>DLC_Test</SHORT-NAME>
    <BASE-VARIANTS>
      <BASE-VARIANT ID="BV_Testgeraet">
        <SHORT-NAME>BV_Testgeraet</SHORT-NAME>
        <LONG-NAME>Teststeuergerät</LONG-NAME>
        <DIAG-DATA-DICTIONARY-SPEC>
          <DTC-DOPS>
            <DTC-DOP ID="DOP_DTC">
              <SHORT-NAME>DOP_DTC</SHORT-NAME>
              <DTCS>
                <DTC ID="DTC_1"><SHORT-NAME>DTC_1</SHORT-NAME><TROUBLE-CODE>1234</TROUBLE-CODE><DISPLAY-TROUBLE-CODE>P04D2</DISPLAY-TROUBLE-CODE><TEXT>Erfundener Fehler</TEXT></DTC>
                <DTC ID="DTC_2"><SHORT-NAME>DTC_2</SHORT-NAME><TROUBLE-CODE>0x9A0B11</TROUBLE-CODE><TEXT>Ohne Anzeigecode</TEXT></DTC>
              </DTCS>
            </DTC-DOP>
          </DTC-DOPS>
          <DATA-OBJECT-PROPS>
            <DATA-OBJECT-PROP ID="DOP_Temp">
              <SHORT-NAME>DOP_Temp</SHORT-NAME>
              <COMPU-METHOD><CATEGORY>LINEAR</CATEGORY><COMPU-INTERNAL-TO-PHYS><COMPU-SCALES><COMPU-SCALE>
                <COMPU-RATIONAL-COEFFS><COMPU-NUMERATOR><V>-400</V><V>1</V></COMPU-NUMERATOR><COMPU-DENOMINATOR><V>10</V></COMPU-DENOMINATOR></COMPU-RATIONAL-COEFFS>
              </COMPU-SCALE></COMPU-SCALES></COMPU-INTERNAL-TO-PHYS></COMPU-METHOD>
              <UNIT-REF ID-REF="U_Grad"/>
            </DATA-OBJECT-PROP>
          </DATA-OBJECT-PROPS>
          <UNIT-SPEC><UNITS><UNIT ID="U_Grad"><SHORT-NAME>degC</SHORT-NAME><DISPLAY-NAME>°C</DISPLAY-NAME></UNIT></UNITS></UNIT-SPEC>
        </DIAG-DATA-DICTIONARY-SPEC>
        <DIAG-COMMS>
          <DIAG-SERVICE ID="DS_Lesen_Test" SEMANTIC="DATA">
            <SHORT-NAME>DS_Lesen_Test</SHORT-NAME>
            <LONG-NAME>Testwert lesen</LONG-NAME>
            <REQUEST-REF ID-REF="RQ_Lesen_Test"/>
            <POS-RESPONSE-REFS><POS-RESPONSE-REF ID-REF="PR_Lesen_Test"/></POS-RESPONSE-REFS>
          </DIAG-SERVICE>
          <DIAG-SERVICE ID="DS_Reset">
            <SHORT-NAME>DS_Reset</SHORT-NAME>
            <REQUEST-REF ID-REF="RQ_Reset"/>
          </DIAG-SERVICE>
        </DIAG-COMMS>
        <REQUESTS>
          <REQUEST ID="RQ_Lesen_Test">
            <SHORT-NAME>RQ_Lesen_Test</SHORT-NAME>
            <PARAMS>
              <PARAM SEMANTIC="SERVICE-ID" xsi:type="CODED-CONST" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><SHORT-NAME>SID</SHORT-NAME><BYTE-POSITION>0</BYTE-POSITION><CODED-VALUE>34</CODED-VALUE></PARAM>
              <PARAM SEMANTIC="ID" xsi:type="CODED-CONST" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><SHORT-NAME>DID</SHORT-NAME><BYTE-POSITION>1</BYTE-POSITION><CODED-VALUE>61708</CODED-VALUE></PARAM>
            </PARAMS>
          </REQUEST>
          <REQUEST ID="RQ_Reset">
            <SHORT-NAME>RQ_Reset</SHORT-NAME>
            <PARAMS>
              <PARAM SEMANTIC="SERVICE-ID"><SHORT-NAME>SID</SHORT-NAME><CODED-VALUE>17</CODED-VALUE></PARAM>
            </PARAMS>
          </REQUEST>
        </REQUESTS>
        <POS-RESPONSES>
          <POS-RESPONSE ID="PR_Lesen_Test">
            <SHORT-NAME>PR_Lesen_Test</SHORT-NAME>
            <PARAMS>
              <PARAM SEMANTIC="SERVICE-ID"><SHORT-NAME>SID</SHORT-NAME><CODED-VALUE>98</CODED-VALUE></PARAM>
              <PARAM SEMANTIC="DATA"><SHORT-NAME>Wert</SHORT-NAME><BYTE-POSITION>3</BYTE-POSITION><DOP-REF ID-REF="DOP_Temp"/></PARAM>
            </PARAMS>
          </POS-RESPONSE>
        </POS-RESPONSES>
      </BASE-VARIANT>
    </BASE-VARIANTS>
  </DIAG-LAYER-CONTAINER>
</ODX>"#;

    #[test]
    fn odx_lesen() {
        let i = steuergeraete_aus_odx(BEISPIEL).unwrap();
        assert!(i.hinweise.is_empty(), "{:?}", i.hinweise);
        let s = i.steuergeraete;
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].name, "Teststeuergerät");
        assert_eq!(s[0].fehler.len(), 2);
        assert_eq!(s[0].fehler[0].code, "P04D2");
        assert_eq!(s[0].fehler[1].code, "9A0B11");
        assert_eq!(s[0].dids.len(), 1, "nur 0x22-Dienste");
        assert_eq!((s[0].dids[0].did, s[0].dids[0].name.as_str()), (0xF10C, "Testwert lesen"));
        // lineare Umrechnung (−400 + 1·roh) / 10 und Einheit
        assert_eq!((s[0].dids[0].faktor, s[0].dids[0].offset, s[0].dids[0].einheit.as_str()), (0.1, -40.0, "°C"));
        assert!(steuergeraete_aus_odx("<kein/>").is_err());
        assert!(steuergeraete_aus_odx("kaputt <").is_err());
    }

    /// Kleines ODX-Gerüst: DOPs, Dienste, Anfragen und Antworten werden eingesetzt.
    fn odx(dops: &str, dienste: &str, anfragen: &str, antworten: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<ODX MODEL-VERSION="2.2.0"><DIAG-LAYER-CONTAINER ID="DLC"><SHORT-NAME>DLC</SHORT-NAME><BASE-VARIANTS>
<BASE-VARIANT ID="BV"><SHORT-NAME>BV_Probe</SHORT-NAME><LONG-NAME>Probegerät</LONG-NAME>
<DIAG-DATA-DICTIONARY-SPEC><DATA-OBJECT-PROPS>{dops}</DATA-OBJECT-PROPS>
<STRUCTURES><STRUCTURE ID="ST_Licht"><SHORT-NAME>ST_Licht</SHORT-NAME><PARAMS>
  <PARAM SEMANTIC="DATA"><SHORT-NAME>Nebel</SHORT-NAME><LONG-NAME>Nebelscheinwerfer</LONG-NAME><BYTE-POSITION>0</BYTE-POSITION><BIT-POSITION>4</BIT-POSITION><DOP-REF ID-REF="DOP_Bit"/></PARAM>
  <PARAM SEMANTIC="DATA"><SHORT-NAME>Helligkeit</SHORT-NAME><BYTE-POSITION>1</BYTE-POSITION><DOP-REF ID-REF="DOP_Byte"/></PARAM>
</PARAMS></STRUCTURE></STRUCTURES>
<UNIT-SPEC><UNITS><UNIT ID="U_V"><SHORT-NAME>V</SHORT-NAME><DISPLAY-NAME>V</DISPLAY-NAME></UNIT></UNITS></UNIT-SPEC>
</DIAG-DATA-DICTIONARY-SPEC>
<DIAG-COMMS>{dienste}</DIAG-COMMS><REQUESTS>{anfragen}</REQUESTS><POS-RESPONSES>{antworten}</POS-RESPONSES>
</BASE-VARIANT></BASE-VARIANTS></DIAG-LAYER-CONTAINER></ODX>"#
        )
    }

    fn lese_dienst(n: u16, name: &str, dop: &str) -> (String, String, String) {
        (
            format!(r#"<DIAG-SERVICE ID="DS_{n}"><SHORT-NAME>DS_{n}</SHORT-NAME><LONG-NAME>{name}</LONG-NAME><REQUEST-REF ID-REF="RQ_{n}"/><POS-RESPONSE-REFS><POS-RESPONSE-REF ID-REF="PR_{n}"/></POS-RESPONSE-REFS></DIAG-SERVICE>"#),
            format!(r#"<REQUEST ID="RQ_{n}"><SHORT-NAME>RQ_{n}</SHORT-NAME><PARAMS><PARAM SEMANTIC="SERVICE-ID"><SHORT-NAME>SID</SHORT-NAME><CODED-VALUE>0x22</CODED-VALUE></PARAM><PARAM SEMANTIC="ID"><SHORT-NAME>DID</SHORT-NAME><CODED-VALUE>{n}</CODED-VALUE></PARAM></PARAMS></REQUEST>"#),
            format!(r#"<POS-RESPONSE ID="PR_{n}"><SHORT-NAME>PR_{n}</SHORT-NAME><PARAMS><PARAM SEMANTIC="DATA"><SHORT-NAME>W</SHORT-NAME><BYTE-POSITION>3</BYTE-POSITION><DOP-REF ID-REF="{dop}"/></PARAM></PARAMS></POS-RESPONSE>"#),
        )
    }

    fn schreib_dienst(n: u16, felder: &str) -> (String, String) {
        (
            format!(r#"<DIAG-SERVICE ID="DW_{n}"><SHORT-NAME>DW_{n}</SHORT-NAME><REQUEST-REF ID-REF="RW_{n}"/></DIAG-SERVICE>"#),
            format!(r#"<REQUEST ID="RW_{n}"><SHORT-NAME>RW_{n}</SHORT-NAME><PARAMS><PARAM SEMANTIC="SERVICE-ID"><SHORT-NAME>SID</SHORT-NAME><CODED-VALUE>46</CODED-VALUE></PARAM><PARAM SEMANTIC="ID"><SHORT-NAME>DID</SHORT-NAME><CODED-VALUE>{n}</CODED-VALUE></PARAM>{felder}</PARAMS></REQUEST>"#),
        )
    }

    fn dop(id: &str, bits: u8, methode: &str) -> String {
        format!(r#"<DATA-OBJECT-PROP ID="{id}"><SHORT-NAME>{id}</SHORT-NAME><COMPU-METHOD>{methode}</COMPU-METHOD><DIAG-CODED-TYPE BASE-DATA-TYPE="A_UINT32" xsi:type="STANDARD-LENGTH-TYPE" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><BIT-LENGTH>{bits}</BIT-LENGTH></DIAG-CODED-TYPE><UNIT-REF ID-REF="U_V"/></DATA-OBJECT-PROP>"#)
    }

    fn skala(von: &str, bis: &str, inhalt: &str) -> String {
        format!("<COMPU-SCALE>{von}{bis}{inhalt}</COMPU-SCALE>")
    }

    fn koeff(v0: f64, v1: f64, d: f64) -> String {
        format!("<COMPU-RATIONAL-COEFFS><COMPU-NUMERATOR><V>{v0}</V><V>{v1}</V></COMPU-NUMERATOR><COMPU-DENOMINATOR><V>{d}</V></COMPU-DENOMINATOR></COMPU-RATIONAL-COEFFS>")
    }

    fn methode(kat: &str, skalen: &[String]) -> String {
        format!("<CATEGORY>{kat}</CATEGORY><COMPU-INTERNAL-TO-PHYS><COMPU-SCALES>{}</COMPU-SCALES></COMPU-INTERNAL-TO-PHYS>", skalen.join(""))
    }

    fn vt(t: &str) -> String {
        format!("<COMPU-CONST><VT>{t}</VT></COMPU-CONST>")
    }

    fn probe_odx(mit_0600: bool) -> String {
        let tt = methode(
            "TEXTTABLE",
            &[
                skala("<LOWER-LIMIT>0</LOWER-LIMIT>", "<UPPER-LIMIT>0</UPPER-LIMIT>", &vt("aus")),
                skala("<LOWER-LIMIT>1</LOWER-LIMIT>", "", &vt("ein")),
                // Bereich 2 < x ≤ 4 (offen unten): 3 und 4
                skala(r#"<LOWER-LIMIT INTERVAL-TYPE="OPEN">2</LOWER-LIMIT>"#, "<UPPER-LIMIT>4</UPPER-LIMIT>", &vt("Fehler")),
            ],
        );
        let gleich = methode("SCALE-LINEAR", &[skala("<LOWER-LIMIT>0</LOWER-LIMIT>", "<UPPER-LIMIT>99</UPPER-LIMIT>", &koeff(0.0, 1.0, 10.0)), skala("<LOWER-LIMIT>100</LOWER-LIMIT>", "<UPPER-LIMIT>255</UPPER-LIMIT>", &koeff(0.0, 1.0, 10.0))]);
        let verschieden = methode("SCALE-LINEAR", &[skala("<LOWER-LIMIT>0</LOWER-LIMIT>", "<UPPER-LIMIT>99</UPPER-LIMIT>", &koeff(0.0, 1.0, 1.0)), skala("<LOWER-LIMIT>100</LOWER-LIMIT>", "<UPPER-LIMIT>255</UPPER-LIMIT>", &koeff(-100.0, 2.0, 1.0))]);
        let dops = [
            dop("DOP_TT", 8, &tt),
            dop("DOP_Gleich", 8, &gleich),
            dop("DOP_Versch", 8, &verschieden),
            dop("DOP_Rat", 8, "<CATEGORY>RAT-FUNC</CATEGORY>"),
            dop("DOP_Bit", 1, "<CATEGORY>IDENTICAL</CATEGORY>"),
            dop("DOP_Byte", 8, "<CATEGORY>IDENTICAL</CATEGORY>"),
            dop("DOP_Drei", 3, &methode("TEXTTABLE", &[skala("<LOWER-LIMIT>0</LOWER-LIMIT>", "", &vt("Variante A"))])),
        ]
        .join("");
        let mut dienste = String::new();
        let mut anfragen = String::new();
        let mut antworten = String::new();
        for (n, name, d) in [(0x1001u16, "Schalter", "DOP_TT"), (0x1002, "Spannung", "DOP_Gleich"), (0x1003, "Kennlinie", "DOP_Versch"), (0x1004, "Rational", "DOP_Rat")] {
            let (a, b, c) = lese_dienst(n, name, d);
            dienste += &a;
            anfragen += &b;
            antworten += &c;
        }
        let codier = r#"<PARAM SEMANTIC="DATA"><SHORT-NAME>TFL</SHORT-NAME><LONG-NAME>Tagfahrlicht</LONG-NAME><BYTE-POSITION>3</BYTE-POSITION><BIT-POSITION>1</BIT-POSITION><DOP-REF ID-REF="DOP_Bit"/></PARAM>
            <PARAM SEMANTIC="DATA"><SHORT-NAME>Land</SHORT-NAME><LONG-NAME>Länderausführung</LONG-NAME><BYTE-POSITION>4</BYTE-POSITION><DOP-REF ID-REF="DOP_Byte"/></PARAM>
            <PARAM SEMANTIC="DATA"><SHORT-NAME>Var</SHORT-NAME><BYTE-POSITION>5</BYTE-POSITION><BIT-POSITION>2</BIT-POSITION><DOP-REF ID-REF="DOP_Drei"/></PARAM>
            <PARAM SEMANTIC="DATA"><SHORT-NAME>Licht</SHORT-NAME><BYTE-POSITION>6</BYTE-POSITION><DOP-REF ID-REF="ST_Licht"/></PARAM>"#;
        let kennungen: &[u16] = if mit_0600 { &[0x0600, 0x0700] } else { &[0x0700, 0x0701] };
        for &n in kennungen {
            let (a, b) = schreib_dienst(n, codier);
            dienste += &a;
            anfragen += &b;
        }
        odx(&dops, &dienste, &anfragen, &antworten)
    }

    #[test]
    fn odx_texttabelle_abschnitte_und_codierung() {
        let i = steuergeraete_aus_odx(&probe_odx(true)).unwrap();
        let s = &i.steuergeraete[0];
        let did = |n: u16| s.dids.iter().find(|d| d.did == n).unwrap();
        // Texttabelle: Werte mit Text, Bereich aufgezählt, keine Einheit
        let tt = did(0x1001);
        let texte: Vec<(u64, &str)> = tt.texte.iter().map(|w| (w.wert, w.text.as_str())).collect();
        assert_eq!(texte, [(0, "aus"), (1, "ein"), (3, "Fehler"), (4, "Fehler")]);
        assert_eq!((tt.faktor, tt.offset, tt.einheit.as_str()), (1.0, 0.0, ""));
        // abschnittsweise mit gleichen Koeffizienten = linear
        assert_eq!((did(0x1002).faktor, did(0x1002).offset, did(0x1002).einheit.as_str()), (0.1, 0.0, "V"));
        // verschiedene Abschnitte und RAT-FUNC: Rohwert, mit Hinweis
        assert_eq!((did(0x1003).faktor, did(0x1003).offset), (1.0, 0.0));
        assert_eq!((did(0x1004).faktor, did(0x1004).offset), (1.0, 0.0));
        assert_eq!(i.hinweise.iter().filter(|h| h.contains("1003") && h.contains("abschnittsweise")).count(), 1, "{:?}", i.hinweise);
        assert_eq!(i.hinweise.iter().filter(|h| h.contains("1004") && h.contains("RAT-FUNC")).count(), 1, "{:?}", i.hinweise);
        // Codierung aus 0x0600 (nicht 0x0700): Bit, ganzes Byte, Bits aus der STRUCTURE
        assert_eq!(s.codier_kennung, Some(0x0600));
        let c: Vec<(u16, Option<u8>, &str)> = s.codierung.iter().map(|c| (c.byte, c.bit, c.name.as_str())).collect();
        assert_eq!(c, [(0, Some(1), "Tagfahrlicht"), (1, None, "Länderausführung"), (3, Some(4), "Nebelscheinwerfer"), (4, None, "Helligkeit")]);
        assert!(i.hinweise.iter().any(|h| h.contains("Var (3 Bit")), "3-Bit-Feld gemeldet: {:?}", i.hinweise);
        // ohne 0x0600 und mit zwei Schreibdiensten: unklar → keine Codierung, Hinweis
        let i = steuergeraete_aus_odx(&probe_odx(false)).unwrap();
        assert!(i.steuergeraete[0].codierung.is_empty() && i.steuergeraete[0].codier_kennung.is_none());
        assert!(i.hinweise.iter().any(|h| h.contains("0700, 0701")), "{:?}", i.hinweise);
    }

    /// Texte und Umrechnung gehören zu einem Feld der Antwort; die Anzeige wertet aber die
    /// ganze Antwort aus. Darum nur bei genau einem Datenfeld aus ganzen Bytes.
    #[test]
    fn umrechnung_nur_bei_einem_ganzen_datenfeld() {
        let tt = methode("TEXTTABLE", &[skala("<LOWER-LIMIT>0</LOWER-LIMIT>", "", &vt("aus")), skala("<LOWER-LIMIT>1</LOWER-LIMIT>", "", &vt("ein"))]);
        let dops = [dop("DOP_TT", 8, &tt), dop("DOP_Lin", 8, &methode("LINEAR", &[skala("", "", &koeff(0.0, 1.0, 10.0))])), dop("DOP_Halb", 4, &tt)].join("");
        let (d1, a1, _) = lese_dienst(0x2001, "Zwei Felder", "DOP_TT");
        let (d2, a2, r2) = lese_dienst(0x2002, "Halbes Byte", "DOP_Halb");
        let (d3, a3, r3) = lese_dienst(0x2003, "Ein Feld", "DOP_Lin");
        let r1 = r#"<POS-RESPONSE ID="PR_8193"><SHORT-NAME>PR</SHORT-NAME><PARAMS>
            <PARAM SEMANTIC="SERVICE-ID"><SHORT-NAME>SID</SHORT-NAME><CODED-VALUE>98</CODED-VALUE></PARAM>
            <PARAM SEMANTIC="DATA"><SHORT-NAME>A</SHORT-NAME><BYTE-POSITION>3</BYTE-POSITION><DOP-REF ID-REF="DOP_TT"/></PARAM>
            <PARAM SEMANTIC="DATA"><SHORT-NAME>B</SHORT-NAME><BYTE-POSITION>4</BYTE-POSITION><DOP-REF ID-REF="DOP_Lin"/></PARAM>
        </PARAMS></POS-RESPONSE>"#;
        // ein Feld, aber nicht direkt nach SID und DID (davor z. B. ein reserviertes Byte)
        let (d4, a4, r4) = lese_dienst(0x2004, "Versetzt", "DOP_TT");
        let r4 = r4.replace("<BYTE-POSITION>3<", "<BYTE-POSITION>5<");
        let x = odx(&dops, &format!("{d1}{d2}{d3}{d4}"), &format!("{a1}{a2}{a3}{a4}"), &format!("{r1}{r2}{r3}{r4}"));
        let i = steuergeraete_aus_odx(&x).unwrap();
        let s = &i.steuergeraete[0];
        let did = |n: u16| s.dids.iter().find(|d| d.did == n).unwrap();
        assert!(did(0x2001).texte.is_empty(), "zwei Felder: keine Texte für die ganze Antwort");
        assert!(did(0x2002).texte.is_empty(), "Feld kürzer als ein Byte");
        assert_eq!((did(0x2003).faktor, did(0x2003).einheit.as_str()), (0.1, "V"), "ein ganzes Feld: wie bisher");
        assert!(i.hinweise.iter().any(|h| h.contains("2001") && h.contains("Felder")), "{:?}", i.hinweise);
        assert!(i.hinweise.iter().any(|h| h.contains("2002") && h.contains("Bit")), "{:?}", i.hinweise);
        assert!(did(0x2004).texte.is_empty(), "Feld beginnt nicht am Anfang der Daten");
        assert!(i.hinweise.iter().any(|h| h.contains("2004") && h.contains("Byte 5")), "{:?}", i.hinweise);
    }

    /// ODX nennt weder Teilenummer, Diagnoseadresse noch Anfrage-ID; ohne sie zeigt die
    /// Diagnose die Codierbits nicht an und Wertetexte nur ohne Gerätebezug. Der Import sagt das.
    #[test]
    fn hinweis_teilenummer_und_adresse_nachtragen() {
        let i = steuergeraete_aus_odx(&probe_odx(true)).unwrap();
        let h: Vec<&String> = i.hinweise.iter().filter(|h| h.contains("Probegerät") && h.contains("Teilenummer") && h.contains("Anfrage-ID") && h.contains("Datenbank-Editor")).collect();
        assert_eq!(h.len(), 1, "genau ein Hinweis je Gerät: {:?}", i.hinweise);
        // nur Fehlertexte und lineare Messwerte: kein Hinweis nötig
        let i = steuergeraete_aus_odx(BEISPIEL).unwrap();
        assert!(i.hinweise.is_empty(), "{:?}", i.hinweise);
    }

    /// Nicht übernommene Codierfelder werden mit Namen und Grund genannt, nicht still verworfen.
    #[test]
    fn nicht_uebernommene_codierfelder_einzeln_genannt() {
        let dops = [dop("DOP_Bit", 1, "<CATEGORY>IDENTICAL</CATEGORY>"), dop("DOP_Byte", 8, "<CATEGORY>IDENTICAL</CATEGORY>"), dop("DOP_Drei", 3, "<CATEGORY>IDENTICAL</CATEGORY>"), dop("DOP_Wort", 16, "<CATEGORY>IDENTICAL</CATEGORY>")].join("");
        let feld = |name: &str, pos: &str, dop: &str| format!(r#"<PARAM SEMANTIC="DATA"><SHORT-NAME>{name}</SHORT-NAME>{pos}<DOP-REF ID-REF="{dop}"/></PARAM>"#);
        let felder = [
            feld("Gut", "<BYTE-POSITION>3</BYTE-POSITION><BIT-POSITION>0</BIT-POSITION>", "DOP_Bit"),
            feld("Dreibit", "<BYTE-POSITION>4</BYTE-POSITION>", "DOP_Drei"),
            feld("Ohneposition", "", "DOP_Bit"),
            feld("Breit", "<BYTE-POSITION>5</BYTE-POSITION>", "DOP_Wort"),
            feld("Versetzt", "<BYTE-POSITION>7</BYTE-POSITION><BIT-POSITION>2</BIT-POSITION>", "DOP_Byte"),
        ]
        .join("");
        let (d, a) = schreib_dienst(0x0600, &felder);
        let i = steuergeraete_aus_odx(&odx(&dops, &d, &a, "")).unwrap();
        assert_eq!(i.steuergeraete[0].codierung.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Gut"]);
        for n in ["Dreibit", "Ohneposition", "Breit", "Versetzt"] {
            assert!(i.hinweise.iter().any(|h| h.contains(n)), "{n} fehlt in {:?}", i.hinweise);
        }
    }

    #[test]
    fn texttabelle_leerer_bereich_und_ueberlauf() {
        let lesen = |skalen: &[String]| {
            let x = format!("<COMPU-METHOD>{}</COMPU-METHOD>", methode("TEXTTABLE", skalen));
            let d = roxmltree::Document::parse(&x).unwrap();
            umrechnung(d.root_element())
        };
        // 0 ≤ x < 0 ist leer: kein Text für 0
        let u = lesen(&[skala("<LOWER-LIMIT>0</LOWER-LIMIT>", r#"<UPPER-LIMIT INTERVAL-TYPE="OPEN">0</UPPER-LIMIT>"#, &vt("nie")), skala("<LOWER-LIMIT>1</LOWER-LIMIT>", "", &vt("eins"))]);
        assert_eq!(u, Umrechnung::Texte(vec![(1, "eins".into())]));
        // riesige Grenze: kein Überlauf, nicht abbildbar
        let u = lesen(&[skala(r#"<LOWER-LIMIT INTERVAL-TYPE="OPEN">9223372036854775807</LOWER-LIMIT>"#, "", &vt("x"))]);
        assert!(matches!(u, Umrechnung::Nicht(_)), "{u:?}");
    }

    #[test]
    fn texttabelle_grenzen() {
        let doc = |skalen: &[String]| format!("<COMPU-METHOD>{}</COMPU-METHOD>", methode("TEXTTABLE", skalen));
        let lesen = |x: &str| {
            let d = roxmltree::Document::parse(x).unwrap();
            umrechnung(d.root_element())
        };
        // unendlich oder Bruchzahl: nicht abbildbar
        assert!(matches!(lesen(&doc(&[skala(r#"<LOWER-LIMIT INTERVAL-TYPE="INFINITE"/>"#, "", &vt("x"))])), Umrechnung::Nicht(_)));
        assert!(matches!(lesen(&doc(&[skala("<LOWER-LIMIT>0.5</LOWER-LIMIT>", "", &vt("x"))])), Umrechnung::Nicht(_)));
        // zu großer Bereich
        assert!(matches!(lesen(&doc(&[skala("<LOWER-LIMIT>0</LOWER-LIMIT>", "<UPPER-LIMIT>70000</UPPER-LIMIT>", &vt("x"))])), Umrechnung::Nicht(_)));
        // Überschneidung: die spätere Skala gilt
        let u = lesen(&doc(&[skala("<LOWER-LIMIT>0</LOWER-LIMIT>", "<UPPER-LIMIT>2</UPPER-LIMIT>", &vt("a")), skala("<LOWER-LIMIT>1</LOWER-LIMIT>", "", &vt("b"))]));
        assert_eq!(u, Umrechnung::Texte(vec![(0, "a".into()), (1, "b".into()), (2, "a".into())]));
    }

    /// Minimales ZIP mit einem Eintrag bauen (gespeichert oder deflate).
    fn zip(name: &str, inhalt: &[u8], deflate: bool) -> Vec<u8> {
        let gepackt = if deflate { miniz_oxide::deflate::compress_to_vec(inhalt, 6) } else { inhalt.to_vec() };
        let methode: u16 = if deflate { 8 } else { 0 };
        let mut z = Vec::new();
        z.extend(b"PK\x03\x04");
        z.extend(20u16.to_le_bytes());
        z.extend(0u16.to_le_bytes());
        z.extend(methode.to_le_bytes());
        z.extend([0u8; 8]); // Zeit, Datum, CRC (nicht geprüft)
        z.extend((gepackt.len() as u32).to_le_bytes());
        z.extend((inhalt.len() as u32).to_le_bytes());
        z.extend((name.len() as u16).to_le_bytes());
        z.extend(0u16.to_le_bytes());
        z.extend(name.as_bytes());
        z.extend(&gepackt);
        let zv = z.len();
        z.extend(b"PK\x01\x02");
        z.extend(20u16.to_le_bytes());
        z.extend(20u16.to_le_bytes());
        z.extend(0u16.to_le_bytes());
        z.extend(methode.to_le_bytes());
        z.extend([0u8; 8]);
        z.extend((gepackt.len() as u32).to_le_bytes());
        z.extend((inhalt.len() as u32).to_le_bytes());
        z.extend((name.len() as u16).to_le_bytes());
        z.extend([0u8; 12]); // Extra, Kommentar, Disk, Attribute
        z.extend(0u32.to_le_bytes()); // Offset lokaler Kopf
        z.extend(name.as_bytes());
        let zv_len = z.len() - zv;
        z.extend(b"PK\x05\x06");
        z.extend([0u8; 4]);
        z.extend(1u16.to_le_bytes());
        z.extend(1u16.to_le_bytes());
        z.extend((zv_len as u32).to_le_bytes());
        z.extend((zv as u32).to_le_bytes());
        z.extend(0u16.to_le_bytes());
        z
    }

    #[test]
    fn pdx_gespeichert_und_gepackt() {
        for deflate in [false, true] {
            let z = zip("daten/test.odx-d", BEISPIEL.as_bytes(), deflate);
            let e = zip_eintraege(&z).unwrap();
            assert_eq!(e[0].0, "daten/test.odx-d");
            assert_eq!(e[0].1, BEISPIEL.as_bytes());
        }
        assert!(zip_eintraege(b"kein zip").is_err());
    }

    #[test]
    fn import_bleibt_lokal() {
        let dir = std::env::temp_dir().join(format!("ecuwb-odx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("paket.pdx");
        std::fs::write(&p, zip("a.odx-d", BEISPIEL.as_bytes(), true)).unwrap();
        let (paket, art, hinweise) = lesen(&p, "Testmarke").unwrap();
        assert!(hinweise.is_empty());
        assert_eq!(art, super::super::QuellArt::Pdx);
        let db = super::super::Db::im_speicher().unwrap();
        let e = db.paket_importieren_lokal(&paket, art).unwrap();
        assert_eq!((e.steuergeraete, e.fehler, e.messwerte), (1, 2, 1));
        assert_eq!(db.fehlertext("P04D2").unwrap().as_deref(), Some("Erfundener Fehler"), "lokal nutzbar");
        let (export, weg) = db.paket_exportieren("x", "CC0-1.0").unwrap();
        assert!(export.hersteller.is_empty() && export.fehler.is_empty(), "nie im Export");
        assert!(weg.iter().any(|w| w.contains("paket.pdx")));
        assert_eq!(super::super::api::antworten(&db, "GET", "/api/v1/fehler/P04D2").0, 404, "nie über die Schnittstelle");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
