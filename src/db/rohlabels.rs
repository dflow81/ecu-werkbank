//! Rohlabels aus dem lokalen Textkatalog als Beschriftung.
//!
//! Der Klartext-Katalog ([`super::textkatalog`]) speichert die Zeilen der
//! Labeldateien unverändert (`text_catalog`, Art `LABEL`, je Zeile Datei
//! und Zeilennummer). Hier wird zu EINEM Steuergerät die passende Datei gesucht
//! und daraus Namen für Messwertfelder, Anpassungskanäle und Codier-Bits
//! gelesen — nur als Ergänzung: [`Db::anzeigenamen`](super::Db::anzeigenamen)
//! nimmt sie ausschließlich für Schlüssel, die weder eigene Labels noch
//! strukturierte Daten (Gesamtpaket) beschriften. Abgeleitete Namen werden nie
//! gespeichert (keine eigene Datenquelle, nichts im Export oder in der API).
//!
//! **Zuordnung** (Teilenummer normalisiert, einschließlich Index):
//! 0. *Bestätigt* — eine in der Datenbank-Ansicht ausdrücklich bestätigte Datei
//!    ([`super::labelwahl`]) geht allem anderen vor. Hat sich ihr Inhalt geändert
//!    oder fehlt sie, gibt es keinen Treffer, bis sie neu bestätigt wird.
//! 1. *Belegt* — ein Diagnosebericht der Datenbank (`ecu_diagnostic_reference`,
//!    Feld `labeldatei`) oder ein übernommenes Auto-Scan-Protokoll ([`super::protokoll`]) zu genau dieser Teilenummer und einer der möglichen
//!    Diagnoseadressen nennt die Datei (ein Beleg ohne Adresse zählt nicht).
//!    Ein vollständiger Katalogpfad gilt direkt und geht einem bloßen Namen
//!    derselben Datei vor; ein bloßer Dateiname trifft alle gleichnamigen Pfade,
//!    und nur wenn deren Inhalt übereinstimmt, ist das ein Treffer. Fehlt die
//!    Datei im Katalog, gibt es keinen Treffer (es wird dann nicht geraten).
//! 2. *Dateiname* — sonst nur vollständig erkannte Namensmuster
//!    ([`Muster`]): die ersten drei Gruppen sind die Grundnummer, `x` steht für
//!    genau eine Ziffer. Danach optional ein Index (1–2 Buchstaben, muss gleich
//!    sein), eine Diagnoseadresse (zwei Ziffern, `-09` = 0x09; verglichen mit den
//!    möglichen Diagnoseadressen nach den belegten Umsetzungen aus
//!    [`super::anzeigenamen`]) oder eine Motorkennung (3–4 Buchstaben, nur bei
//!    gleicher, vom Steuergerät gelesener Motorkennung). Eine Datei ohne Index
//!    trifft eine Teilenummer mit Index nur als Familienmuster: mit Platzhalter
//!    `x` oder über eine Weiterleitung, deren Bedingung für diesen Index gilt.
//!    Alles andere
//!    (`-V1`…`-V4`, `-CAX2`, `-6R`, `-EC1-V1` …) ist eine bekannte, aber
//!    ungeklärte Variante: gibt es sie zur Grundnummer, wird nichts per
//!    Dateiname zugeordnet. Unter den passenden Dateien gewinnt die genaueste
//!    (Index vor Zusatz vor weniger Platzhaltern); sind dort mehrere inhaltlich
//!    verschieden, ist der Treffer mehrdeutig — ohne Rückfall auf eine
//!    allgemeinere Datei.
//! 3. *Weiterleitung* — enthält eine Kandidatendatei `REDIRECT,<Ziel>,<Bedingungen>`,
//!    gilt das Ziel, wenn die Bedingungen erfüllt sind. Jeder Kandidat wird in
//!    seinem eigenen Ordner bis zum Ende aufgelöst; erst die Endinhalte werden
//!    verglichen (gleiche Weiterleitung, verschiedene Ziele = mehrdeutig). Verstanden werden nur
//!    Index-Buchstaben (`A`, `BE` …) und vollständige Teilenummern; unbekannte
//!    Bedingungen, fehlende Ziele, mehrdeutige Ziele und Zyklen ergeben keinen Treffer.
//!
//! **Zeilen** (Komma-getrennt, [`csv_felder`]):
//! * `BBB,F,Zeile1[,Zeile2[,Tooltip]]` — Messwertblock BBB, Feld F (1–4);
//!   Feld 0 ist die Blocküberschrift. Zeile1 und Zeile2 bilden den Namen
//!   („Kühlmittel-“ + „temperatur“ → „Kühlmittel-temperatur“, wie im Gesamtpaket).
//! * `Annn,0,Name` — Anpassungskanal nnn (weitere Felder sind Hilfetext).
//! * `LC,BB,b,Text` — langes Codieren, Byte BB (dezimal), Bit b (0–7).
//!
//! Alle anderen Zeilen (Grundeinstellung, kurze Codierung, Wertelisten wie
//! `LC,02,0~7,…`, Hilfetexte, Zeilen mit mehr Spalten als verstanden) liefern
//! keine Namen. Hat ein Schlüssel in derselben Datei verschiedene Namen, bleibt
//! er ohne Rohlabel-Namen.

use super::teile::{ist_platzhalter, norm};
use super::Db;
use anyhow::Result;
use rusqlite::params;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

/// Was in einer Labeldatei verstanden wurde.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rohnamen {
    /// (Block, Feld)
    pub felder: BTreeMap<(u16, u8), String>,
    pub kanaele: BTreeMap<u16, String>,
    /// (Byte, Bit)
    pub codierung: BTreeMap<(u16, Option<u8>), String>,
    /// Weiterleitungen: (Ziel, Bedingungen)
    weiterleitungen: Vec<(String, Vec<String>)>,
}

impl Rohnamen {
    pub fn anzahl(&self) -> usize {
        self.felder.len() + self.kanaele.len() + self.codierung.len()
    }
}

/// Wie die Datei gefunden wurde.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weg {
    Diagnosebericht,
    Dateiname,
    /// vom Nutzer ausdrücklich bestätigt ([`super::labelwahl`])
    Bestaetigt,
}

/// Ergebnis der Zuordnung.
#[derive(Debug, Clone, PartialEq)]
pub enum Rohtreffer {
    /// keine passende Datei (nichts zu melden)
    Keiner,
    /// genau eine Datei (gleichlautende Kopien zusammengefasst)
    Eindeutig {
        /// vollständiger Katalogpfad
        pfad: String,
        quelle_id: i64,
        /// Anzahl zusammengefasster Kopien (1 = nur diese)
        kopien: usize,
        weg: Weg,
        /// über eine Weiterleitung erreicht
        weitergeleitet: bool,
        namen: Rohnamen,
    },
    /// Kandidaten da, aber nicht eindeutig: keine Namen, nur ein Hinweis
    Offen(String),
}

// ---------------------------------------------------------------- Zeilen lesen

/// Felder einer Komma-getrennten Zeile. Ein Feld, das mit `"` beginnt, reicht
/// bis zum schließenden `"` (`""` = ein Anführungszeichen); sonst steht ein `"`
/// für sich (die Labeldateien schreiben z. B. `bei "Klemme 15 EIN" aktiv` ohne Maskierung).
pub fn csv_felder(z: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut f = String::new();
    let mut zeichen = z.chars().peekable();
    let mut am_anfang = true;
    let mut in_anf = false;
    while let Some(c) = zeichen.next() {
        if in_anf {
            if c == '"' {
                if zeichen.peek() == Some(&'"') {
                    f.push('"');
                    zeichen.next();
                } else {
                    in_anf = false;
                }
            } else {
                f.push(c);
            }
            continue;
        }
        match c {
            ',' => {
                v.push(std::mem::take(&mut f));
                am_anfang = true;
                continue;
            }
            '"' if am_anfang => in_anf = true,
            _ => f.push(c),
        }
        am_anfang = false;
    }
    v.push(f);
    v
}

/// Leere oder nichtssagende Namen (zusätzlich zu [`ist_platzhalter`]).
fn generisch(n: &str) -> bool {
    let t = n.trim();
    ist_platzhalter(t)
        || !t.chars().any(char::is_alphanumeric)
        || ["n.v.", "n. v.", "nicht belegt", "unbelegt", "frei", "reserviert", "reserve"].iter().any(|g| t.eq_ignore_ascii_case(g))
}

/// Name aus zwei Zeilen wie im Gesamtpaket: „Kühlmittel-“ + „temperatur“ →
/// „Kühlmittel-temperatur“, sonst mit Leerzeichen.
fn zeilen_name(z1: &str, z2: &str) -> String {
    let (a, b) = (z1.trim(), z2.trim());
    match (a.is_empty(), b.is_empty()) {
        (true, _) => String::new(),
        (false, true) => a.to_string(),
        (false, false) if a.ends_with('-') => format!("{a}{b}"),
        _ => format!("{a} {b}"),
    }
}

fn zahl<T: std::str::FromStr>(s: &str, stellen: std::ops::RangeInclusive<usize>) -> Option<T> {
    let s = s.trim();
    (stellen.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

/// Zeilen einer Labeldatei auswerten (siehe Modulbeschreibung).
pub fn auswerten(zeilen: &[String]) -> Rohnamen {
    let mut felder: BTreeMap<(u16, u8), BTreeSet<String>> = BTreeMap::new();
    let mut kanaele: BTreeMap<u16, BTreeSet<String>> = BTreeMap::new();
    let mut codierung: BTreeMap<(u16, Option<u8>), BTreeSet<String>> = BTreeMap::new();
    let mut weiterleitungen = Vec::new();
    for z in zeilen {
        let f = csv_felder(z.trim_end_matches(['\r', '\n']));
        let kopf = f[0].trim();
        if kopf.eq_ignore_ascii_case("REDIRECT") {
            if let Some(ziel) = f.get(1).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                weiterleitungen.push((ziel.to_string(), f[2..].iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()));
            }
            continue;
        }
        // Messwertblock: BBB,F,Zeile1[,Zeile2[,Tooltip]]
        if let (Some(block), Some(feld)) = (zahl::<u16>(kopf, 1..=3), f.get(1).and_then(|s| zahl::<u8>(s, 1..=2))) {
            if (1..=4).contains(&feld) && (3..=5).contains(&f.len()) {
                let n = zeilen_name(&f[2], f.get(3).map(String::as_str).unwrap_or(""));
                if !generisch(&n) {
                    felder.entry((block, feld)).or_default().insert(n);
                }
            }
            continue;
        }
        // Anpassung: Annn,0,Name (der Rest der Zeile ist der Name)
        if let Some(k) = kopf.strip_prefix(['A', 'a']).and_then(|k| zahl::<u16>(k, 1..=3)) {
            if f.len() >= 3 && f[1].trim() == "0" {
                let n = f[2..].join(",").trim().to_string();
                if !generisch(&n) {
                    kanaele.entry(k).or_default().insert(n);
                }
            }
            continue;
        }
        // langes Codieren: LC,BB,b,Text (Wertelisten „0~7“/„7=“ sind kein Bit)
        if kopf.eq_ignore_ascii_case("LC") && f.len() >= 4 {
            if let (Some(byte), Some(bit)) = (zahl::<u16>(&f[1], 1..=2), zahl::<u8>(&f[2], 1..=1)) {
                let n = f[3..].join(",").trim().to_string();
                if bit <= 7 && !generisch(&n) {
                    codierung.entry((byte, Some(bit))).or_default().insert(n);
                }
            }
        }
    }
    // widersprüchliche Namen je Schlüssel: kein Rohlabel-Name
    fn eindeutig<K: Ord>(m: BTreeMap<K, BTreeSet<String>>) -> BTreeMap<K, String> {
        m.into_iter().filter(|(_, v)| v.len() == 1).map(|(k, v)| (k, v.into_iter().next().expect("eins"))).collect()
    }
    Rohnamen { felder: eindeutig(felder), kanaele: eindeutig(kanaele), codierung: eindeutig(codierung), weiterleitungen }
}

// ---------------------------------------------------------------- Dateinamen

/// Zusatz hinter der Grundnummer im Dateinamen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Zusatz {
    Keiner,
    /// `-09` = Diagnoseadresse 0x09
    Adresse(u16),
    /// `-CAX` = Motorkennung
    Motor(String),
    /// alles andere (`-V1`, `-CAX2`, `-6R`, `-EC1-V1` …): ungeklärte Variante
    Unbekannt(String),
}

/// Erkanntes Dateinamensmuster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Muster {
    /// 9 Zeichen, groß; `X` = eine Ziffer
    pub grund: String,
    /// Index (1–2 Buchstaben), falls im Namen
    pub index: Option<String>,
    pub zusatz: Zusatz,
}

impl Muster {
    /// „6R0-937-08x-09.clb“ → Grundnummer 6R0937 08X, Adresse 0x09.
    /// None: kein Teilenummern-Muster (z. B. „MFAXPSW04.lbl“).
    pub fn aus_dateiname(name: &str) -> Option<Muster> {
        let stamm = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let stamm = match stamm.rsplit_once('.') {
            Some((s, e)) if e.eq_ignore_ascii_case("clb") || e.eq_ignore_ascii_case("lbl") => s,
            _ => stamm,
        };
        let teile: Vec<String> = stamm.split('-').map(|s| s.trim().to_ascii_uppercase()).collect();
        if teile.len() < 3 || teile[..3].iter().any(|t| t.len() != 3 || !t.bytes().all(|b| b.is_ascii_alphanumeric())) {
            return None;
        }
        // Gruppen 2 und 3 sind Ziffern (oder x)
        if teile[1..3].iter().any(|t| !t.bytes().all(|b| b.is_ascii_digit() || b == b'X')) {
            return None;
        }
        let grund = teile[..3].concat();
        let rest = &teile[3..];
        let buchstaben = |s: &str, n: std::ops::RangeInclusive<usize>| n.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_uppercase());
        let adresse = |s: &str| (s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| u16::from_str_radix(s, 16).ok()).flatten();
        let mut i = 0;
        let index = match rest.first() {
            Some(s) if buchstaben(s, 1..=2) => {
                i = 1;
                Some(s.clone())
            }
            _ => None,
        };
        let zusatz = match &rest[i..] {
            [] => Zusatz::Keiner,
            [s] => match adresse(s) {
                Some(a) => Zusatz::Adresse(a),
                None if index.is_none() && buchstaben(s, 3..=4) => Zusatz::Motor(s.clone()),
                None => Zusatz::Unbekannt(s.clone()),
            },
            r => Zusatz::Unbekannt(r.join("-")),
        };
        Some(Muster { grund, index, zusatz })
    }

    /// Passt die Grundnummer (`x` = genau eine Ziffer)?
    pub(super) fn grund_passt(&self, grund: &str) -> bool {
        grund.len() == 9 && self.grund.bytes().zip(grund.bytes()).all(|(m, g)| if m == b'X' { g.is_ascii_digit() } else { m == g })
    }

    /// Wie genau (Index, Zusatz, weniger Platzhalter) — größer ist genauer.
    fn genauigkeit(&self) -> (bool, bool, usize) {
        (self.index.is_some(), self.zusatz != Zusatz::Keiner, self.grund.bytes().filter(|b| *b != b'X').count())
    }
}

// ---------------------------------------------------------------- Katalog-Index

/// Dateinamensindex der Labelzeilen (je Datenbank und Katalogstand einmal gebaut).
#[derive(Debug, Default)]
pub(super) struct Index {
    /// (Quelle, vollständiger Pfad)
    pub(super) dateien: Vec<(i64, String)>,
    /// Dateiname (groß) → Positionen in `dateien`
    pub(super) je_name: HashMap<String, Vec<usize>>,
    /// erkannte Dateinamensmuster: (Muster, Dateiname groß)
    pub(super) muster: Vec<(Muster, String)>,
    pub(super) quellen: HashMap<i64, String>,
}

pub(super) fn dateiname(pfad: &str) -> String {
    pfad.rsplit(['/', '\\']).next().unwrap_or(pfad).to_ascii_uppercase()
}

static INDEX: Mutex<Option<(String, Arc<Index>)>> = Mutex::new(None);

impl Db {
    /// Stand des Katalogs: ändert sich bei jedem Import, Ersetzen oder Entfernen einer
    /// Quelle. Der Importstempel deckt das Ersetzen durch einen gleich großen Katalog
    /// ab (Quell- und Zeilennummern werden dabei wieder vergeben).
    fn katalog_stand(&self) -> Result<String> {
        // ohne count(*): das durchliefe bei jeder Zuordnung den ganzen Katalog
        let (q, st, max): (Option<String>, Option<String>, Option<i64>) = self.con.query_row(
            "SELECT (SELECT group_concat(id || ':' || source_name || ':' || imported_at || ':' || version, ';') FROM (SELECT * FROM data_source ORDER BY id)),
                    (SELECT group_concat(source_id || ':' || value, ';') FROM (SELECT * FROM text_catalog_info WHERE key = ?1 ORDER BY source_id)),
                    (SELECT max(id) FROM text_catalog)",
            [super::textkatalog::STEMPEL],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        Ok(format!("{}|{}|{}|{}", self.con.path().unwrap_or(""), q.unwrap_or_default(), st.unwrap_or_default(), max.unwrap_or(0)))
    }

    pub(super) fn label_index(&self) -> Result<Arc<Index>> {
        let stand = self.katalog_stand()?;
        // Datenbanken im Speicher (Tests, Probeläufe) haben keinen Pfad: nur in der
        // eigenen Verbindung zwischenspeichern, nie im gemeinsamen
        let merken = self.con.path().is_some_and(|p| !p.is_empty());
        if merken {
            if let Some((s, i)) = INDEX.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                if *s == stand {
                    return Ok(i.clone());
                }
            }
        } else if let Some((s, i)) = self.ix.borrow().as_ref() {
            if *s == stand {
                return Ok(i.clone());
            }
        }
        let mut ix = Index::default();
        let mut st = self.con.prepare("SELECT source_id, file FROM text_catalog WHERE kind = 'LABEL' GROUP BY source_id, file ORDER BY source_id, file")?;
        ix.dateien = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut namen: BTreeSet<String> = BTreeSet::new();
        for (i, (_, p)) in ix.dateien.iter().enumerate() {
            let n = dateiname(p);
            ix.je_name.entry(n.clone()).or_default().push(i);
            namen.insert(n);
        }
        for n in namen {
            if let Some(m) = Muster::aus_dateiname(&n) {
                ix.muster.push((m, n));
            }
        }
        let mut st = self.con.prepare("SELECT id, source_name FROM data_source")?;
        ix.quellen = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let ix = Arc::new(ix);
        if merken {
            *INDEX.lock().unwrap_or_else(|e| e.into_inner()) = Some((stand, ix.clone()));
        } else {
            *self.ix.borrow_mut() = Some((stand, ix.clone()));
        }
        Ok(ix)
    }

    /// Zeilen einer Katalogdatei in Zeilenfolge.
    pub(super) fn label_zeilen(&self, quelle: i64, pfad: &str) -> Result<Vec<String>> {
        let mut st = self.con.prepare_cached("SELECT text FROM text_catalog WHERE source_id = ?1 AND kind = 'LABEL' AND file = ?2 ORDER BY line_no, id")?;
        let v = st.query_map(params![quelle, pfad], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Name der Quelle (für die Herkunft).
    pub(super) fn rohlabel_quelle(&self, quelle_id: i64) -> String {
        self.label_index().ok().and_then(|i| i.quellen.get(&quelle_id).cloned()).unwrap_or_default()
    }

    /// Labeldateien, die ein Diagnosebericht zu genau dieser Teilenummer und Adresse nennt.
    pub(super) fn belegte_labeldateien(&self, teil: &str, adressen: &[u16]) -> Result<Vec<String>> {
        let mut st = self.con.prepare_cached("SELECT id, software_number, diagnostic_address FROM ecu WHERE software_number <> ''")?;
        let ecus: Vec<(i64, String, Option<u16>)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut v: Vec<String> = Vec::new();
        for (id, sw, adr) in ecus {
            // ein Beleg ohne Diagnoseadresse wählt keine Datei für ein Gerät an einer bestimmten Adresse
            if norm(&sw) != teil || !adr.is_some_and(|a| adressen.contains(&a)) {
                continue;
            }
            let d = super::diagnosedaten::ecu_laden(&self.con, id)?;
            for l in d.messwertfelder.iter().map(|m| &m.labeldatei).chain(d.sollbereiche.iter().map(|s| &s.labeldatei)) {
                let l = l.trim().replace('\\', "/");
                if !l.is_empty() && !v.iter().any(|x| x.eq_ignore_ascii_case(&l)) {
                    v.push(l);
                }
            }
        }
        Ok(v)
    }

    /// Dateien zu einem Verweis: vollständiger Pfad zuerst, sonst alle mit dieser Endung.
    pub(super) fn verweis_dateien(&self, ix: &Index, verweis: &str, neben: Option<&str>) -> Vec<usize> {
        let v = verweis.replace('\\', "/");
        let genau: Vec<usize> = ix.dateien.iter().enumerate().filter(|(_, (_, p))| p.eq_ignore_ascii_case(&v)).map(|(i, _)| i).collect();
        if !genau.is_empty() {
            return genau;
        }
        // Weiterleitung: Ziel im selben Ordner wie die weiterleitende Datei
        if let Some(ordner) = neben.and_then(|p| p.rsplit_once('/')).map(|(o, _)| o) {
            let p = format!("{ordner}/{v}");
            let im_ordner: Vec<usize> = ix.dateien.iter().enumerate().filter(|(_, (_, x))| x.eq_ignore_ascii_case(&p)).map(|(i, _)| i).collect();
            if !im_ordner.is_empty() {
                return im_ordner;
            }
        }
        let endung = format!("/{}", v.to_ascii_lowercase());
        ix.je_name
            .get(&dateiname(&v))
            .map(|l| l.iter().copied().filter(|i| !v.contains('/') || ix.dateien[*i].1.to_ascii_lowercase().ends_with(&endung)).collect())
            .unwrap_or_default()
    }

    /// Eine Datei bis zum Ende ihrer Weiterleitungen auflösen. Relative Ziele gelten
    /// im Ordner der weiterleitenden Datei; trifft ein Ziel mehrere Dateien, müssen
    /// alle zum selben Inhalt führen. `Err(Grund)`: kein Treffer.
    pub(super) fn aufloesen(&self, ix: &Index, datei: usize, teil: &str, index: &str, besucht: &[String]) -> Result<std::result::Result<Aufgeloest, String>> {
        let (q, pfad) = &ix.dateien[datei];
        let klein = pfad.to_ascii_lowercase();
        if besucht.contains(&klein) || besucht.len() > 8 {
            return Ok(Err(crate::tr!("Weiterleitung im Kreis ({a})", a = pfad)));
        }
        let namen = auswerten(&self.label_zeilen(*q, pfad)?);
        let mut ziel: Option<(String, bool)> = None;
        for (z, bed) in &namen.weiterleitungen {
            match weiterleitung_gilt(bed, teil, index) {
                Some(true) if ziel.is_none() => ziel = Some((z.clone(), !bed.is_empty())),
                Some(true) => return Ok(Err(crate::tr!("mehrere Weiterleitungen treffen zu"))),
                Some(false) => {}
                None => return Ok(Err(crate::tr!("Weiterleitung mit unbekannter Bedingung ({a})", a = bed.join(",")))),
            }
        }
        let Some((z, bedingt)) = ziel else { return Ok(Ok(Aufgeloest { datei, namen, weitergeleitet: false, bedingt: false })) };
        let mut weiter = besucht.to_vec();
        weiter.push(klein);
        let ziele = self.verweis_dateien(ix, &z, Some(pfad));
        if ziele.is_empty() {
            return Ok(Err(crate::tr!("Weiterleitung: {a}", a = crate::tr!("{a} fehlt im Katalog", a = &z))));
        }
        let mut erg: Vec<Aufgeloest> = Vec::new();
        for d in ziele {
            match self.aufloesen(ix, d, teil, index, &weiter)? {
                Ok(r) => erg.push(r),
                Err(g) => return Ok(Err(g)),
            }
        }
        if erg.iter().any(|r| r.namen != erg[0].namen) {
            let b = erg.iter().map(|r| ix.dateien[r.datei].1.as_str()).collect::<Vec<_>>().join(", ");
            return Ok(Err(crate::tr!("Weiterleitung: {a}", a = crate::tr!("{a}: {n} gleichnamige Dateien mit verschiedenem Inhalt ({b})", a = &z, n = erg.len(), b = b))));
        }
        let mut r = erg.swap_remove(0);
        r.weitergeleitet = true;
        r.bedingt |= bedingt;
        Ok(Ok(r))
    }

    /// Passende Rohlabel-Datei zu einem Steuergerät (siehe Modulbeschreibung).
    /// `adressen`: mögliche Diagnoseadressen nach den belegten Umsetzungen;
    /// `motor`: vom Steuergerät gelesene Motorkennung, falls bekannt.
    pub fn rohlabels(&self, teilenummer: &str, adressen: &[u16], motor: Option<&str>) -> Result<Rohtreffer> {
        let teil = norm(teilenummer);
        if teil.len() < 9 || !teil.is_char_boundary(9) {
            return Ok(Rohtreffer::Keiner);
        }
        let (grund, index) = teil.split_at(9);
        // 0. ausdrücklich bestätigt (geht allem anderen vor; ungültig = offen, kein Raten)
        if let Some(t) = self.bestaetigt_treffer(&teil, index, adressen, motor)? {
            return Ok(t);
        }
        let ix = self.label_index()?;
        if ix.dateien.is_empty() {
            return Ok(Rohtreffer::Keiner);
        }
        // 1. belegt durch einen Diagnosebericht (mit Adresse)
        let mut belegt = self.belegte_labeldateien(&teil, adressen)?;
        // … oder durch ein übernommenes Auto-Scan-Protokoll
        for l in self.protokoll_labeldateien(&teil, adressen)? {
            let l = l.trim().replace('\\', "/");
            if !l.is_empty() && !belegt.iter().any(|x| x.eq_ignore_ascii_case(&l)) {
                belegt.push(l);
            }
        }
        // vollständiger Pfad vor bloßem Dateinamen: nennt der Bericht beides, gilt der Pfad
        let mit_pfad: Vec<String> = belegt.iter().filter(|b| b.contains('/')).map(|b| dateiname(b)).collect();
        belegt.retain(|b| b.contains('/') || !mit_pfad.contains(&dateiname(b)));
        // Kandidaten: (Datei, gilt nur über eine bedingte Weiterleitung)
        let (kandidaten, weg, was): (Vec<(usize, bool)>, Weg, String) = if !belegt.is_empty() {
            let mut dateien: Vec<usize> = Vec::new();
            for b in &belegt {
                dateien.extend(self.verweis_dateien(&ix, b, None));
            }
            dateien.sort_unstable();
            dateien.dedup();
            let was = belegt.join(", ");
            if dateien.is_empty() {
                return Ok(Rohtreffer::Offen(crate::tr!("belegte Labeldatei: {a}", a = crate::tr!("{a} fehlt im Katalog", a = &was))));
            }
            (dateien.into_iter().map(|d| (d, false)).collect(), Weg::Diagnosebericht, crate::tr!("belegte Labeldatei: {a}", a = &was))
        } else {
            // 2. Dateiname
            let mut passend: Vec<(&Muster, &String, bool)> = Vec::new();
            let mut ungeklaert: Vec<&String> = Vec::new();
            for (m, name) in &ix.muster {
                if !m.grund_passt(grund) || m.index.as_deref().is_some_and(|i| i != index) {
                    continue;
                }
                // Datei ohne Index zu einer Teilenummer mit Index: nur als Familienmuster
                // (Platzhalter `x`) oder über eine zutreffende bedingte Weiterleitung
                let familie = m.index.is_none() && !index.is_empty() && !m.grund.contains('X');
                match &m.zusatz {
                    Zusatz::Keiner => passend.push((m, name, familie)),
                    Zusatz::Adresse(a) if adressen.contains(a) => passend.push((m, name, familie)),
                    Zusatz::Adresse(_) => {}
                    Zusatz::Motor(k) => match motor.map(|x| x.trim().to_ascii_uppercase()) {
                        Some(x) if x == *k => passend.push((m, name, familie)),
                        Some(_) => {}
                        None => ungeklaert.push(name),
                    },
                    Zusatz::Unbekannt(_) => ungeklaert.push(name),
                }
            }
            if !ungeklaert.is_empty() {
                ungeklaert.sort();
                return Ok(Rohtreffer::Offen(crate::tr!("ungeklärte Variante ({a})", a = ungeklaert.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))));
            }
            let Some(beste) = passend.iter().map(|(m, ..)| m.genauigkeit()).max() else { return Ok(Rohtreffer::Keiner) };
            let gewaehlt: Vec<&(&Muster, &String, bool)> = passend.iter().filter(|(m, ..)| m.genauigkeit() == beste).collect();
            let was = gewaehlt.iter().map(|(_, n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
            let dateien = gewaehlt.iter().flat_map(|(_, n, f)| ix.je_name.get(*n).cloned().unwrap_or_default().into_iter().map(move |d| (d, *f))).collect();
            (dateien, Weg::Dateiname, was)
        };
        // 3. jeden Kandidaten in seinem Ordner auflösen, dann vergleichen
        let mut erg: Vec<Aufgeloest> = Vec::new();
        for (d, familie) in kandidaten {
            match self.aufloesen(&ix, d, &teil, index, &[])? {
                Ok(r) if familie && !r.bedingt => {}
                Ok(r) => erg.push(r),
                Err(g) => return Ok(Rohtreffer::Offen(g)),
            }
        }
        if erg.is_empty() {
            return Ok(Rohtreffer::Keiner);
        }
        let mut gruppen: Vec<(Aufgeloest, usize)> = Vec::new();
        for r in erg {
            match gruppen.iter_mut().find(|(g, _)| g.namen == r.namen) {
                Some(g) => g.1 += 1,
                None => gruppen.push((r, 1)),
            }
        }
        if gruppen.len() > 1 {
            let b = gruppen.iter().map(|(r, _)| ix.dateien[r.datei].1.as_str()).collect::<Vec<_>>().join(", ");
            return Ok(Rohtreffer::Offen(crate::tr!("{a}: {n} gleichnamige Dateien mit verschiedenem Inhalt ({b})", a = was, n = gruppen.len(), b = b)));
        }
        let (r, kopien) = gruppen.pop().expect("eine Gruppe");
        let (quelle_id, pfad) = ix.dateien[r.datei].clone();
        Ok(Rohtreffer::Eindeutig { pfad, quelle_id, kopien, weg, weitergeleitet: r.weitergeleitet, namen: r.namen })
    }
}

/// Eine bis zum Ende aufgelöste Labeldatei.
pub(super) struct Aufgeloest {
    pub(super) datei: usize,
    pub(super) namen: Rohnamen,
    pub(super) weitergeleitet: bool,
    /// über eine Weiterleitung mit zutreffender Bedingung erreicht
    bedingt: bool,
}

/// Gilt eine Weiterleitung? Bedingungen: Index-Buchstaben oder vollständige
/// Teilenummern, eine davon muss passen; ohne Bedingung gilt sie immer.
/// None = eine Bedingung ist nicht verstanden.
fn weiterleitung_gilt(bed: &[String], teil: &str, index: &str) -> Option<bool> {
    let mut gilt = bed.is_empty();
    for b in bed {
        let b = b.trim().to_ascii_uppercase();
        if (1..=3).contains(&b.len()) && b.bytes().all(|c| c.is_ascii_uppercase()) {
            gilt |= b == index;
        } else if crate::uds::vw_teilenummer(&b.replace(['-', ' '], "")) {
            gilt |= norm(&b) == teil;
        } else {
            return None;
        }
    }
    Some(gilt)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::db::QuellArt;

    fn z(t: &[&str]) -> Vec<String> {
        t.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn zeilen_verstehen() {
        let r = auswerten(&z(&[
            "001,0,Synthetische Gruppe",
            "001,1,Drehzahl,(Geber 1),Wertebereich: 0...9000",
            "001,2,Temperatur-,fühler",
            "001,3, , ,",
            "001,4,Kanal 7",
            "002,1,a,b,c,d,e",
            "003,9,Hilfetext",
            "A012,0,Testkanal, mit Komma",
            "A012,5,Testkanal",
            "A013,0, ",
            "A014,2,Wert,Anzeige",
            "LC,03,2,Testfunktion \"aktiv\"",
            "LC,04,0~7,1D,Werteliste",
            "LC,05,7=,Hinweis",
            "LC,06,1,Erst",
            "LC,06,1,Zweit",
            "B001,1,Grundeinstellung",
            "C05,0 = kurz",
        ]));
        assert_eq!(r.felder.get(&(1, 1)).map(String::as_str), Some("Drehzahl (Geber 1)"));
        assert_eq!(r.felder.get(&(1, 2)).map(String::as_str), Some("Temperatur-fühler"));
        assert!(!r.felder.contains_key(&(1, 0)), "Blocküberschrift");
        assert!(!r.felder.contains_key(&(1, 3)), "leer");
        assert!(!r.felder.contains_key(&(1, 4)), "generisch");
        assert!(!r.felder.contains_key(&(2, 1)), "zu viele Spalten");
        assert!(!r.felder.contains_key(&(3, 9)));
        assert_eq!(r.kanaele.get(&12).map(String::as_str), Some("Testkanal, mit Komma"));
        assert_eq!(r.kanaele.len(), 1);
        assert_eq!(r.codierung.get(&(3, Some(2))).map(String::as_str), Some("Testfunktion \"aktiv\""));
        assert!(!r.codierung.contains_key(&(6, Some(1))), "Widerspruch");
        assert_eq!(r.codierung.len(), 1);
        assert_eq!(csv_felder("\"a,b\",c"), ["a,b", "c"]);
    }

    #[test]
    fn dateinamen_verstehen() {
        let m = |s| Muster::aus_dateiname(s).unwrap();
        assert_eq!(m("Labels/DRV/9Z9-937-08x-09.clb"), Muster { grund: "9Z993708X".into(), index: None, zusatz: Zusatz::Adresse(0x09) });
        assert_eq!(m("9Z9-907-111-AB.lbl"), Muster { grund: "9Z9907111".into(), index: Some("AB".into()), zusatz: Zusatz::Keiner });
        assert_eq!(m("9Z9-906-016-QQX.clb").zusatz, Zusatz::Motor("QQX".into()));
        assert_eq!(m("9Z9-906-016-QQX2.clb").zusatz, Zusatz::Unbekannt("QQX2".into()));
        assert_eq!(m("9Z9-907-530-V3.clb").zusatz, Zusatz::Unbekannt("V3".into()));
        assert_eq!(m("9Z9-909-901-6R.clb").zusatz, Zusatz::Unbekannt("6R".into()));
        assert_eq!(m("9Z9-937-049-23-H.lbl").zusatz, Zusatz::Unbekannt("23-H".into()));
        assert!(Muster::aus_dateiname("SYNTHLBL04.lbl").is_none());
        assert!(Muster::aus_dateiname("9Z9-920-KOM-V1.clb").is_none());
        assert!(m("9Z9-937-08x-09.clb").grund_passt("9Z9937085"));
        assert!(!m("9Z9-937-08x-09.clb").grund_passt("9Z993708A"));
        assert!(!m("9Z9-937-08x-09.clb").grund_passt("9Z9937185"));
    }

    /// Temporäre Datenbank mit synthetischem Katalog: (Pfad, Zeilen).
    pub(crate) fn katalog_db(dateien: &[(&str, &[&str])]) -> (Db, std::path::PathBuf) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("ecuwb-roh-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        let db = Db::oeffnen(&dir.join("t.sqlite")).unwrap();
        let q = db.quelle_anlegen(QuellArt::User, "Synthetischer Katalog", "1", "", "").unwrap();
        katalog_fuellen(&db, q, dateien);
        (db, dir)
    }

    pub(crate) fn katalog_fuellen(db: &Db, q: i64, dateien: &[(&str, &[&str])]) {
        for (pfad, zeilen) in dateien {
            for (i, t) in zeilen.iter().enumerate() {
                db.con
                    .execute(
                        "INSERT INTO text_catalog (source_id, kind, file, category, ident, ident_key, line_no, text, text_key) VALUES (?1, 'LABEL', ?2, 'Labeltext', '', '', ?3, ?4, lower(?4))",
                        params![q, pfad, i as i64 + 1, t],
                    )
                    .unwrap();
            }
        }
    }

    fn treffer(db: &Db, teil: &str, adressen: &[u16], motor: Option<&str>) -> Rohtreffer {
        db.rohlabels(teil, adressen, motor).unwrap()
    }

    fn pfad(t: &Rohtreffer) -> Option<&str> {
        match t {
            Rohtreffer::Eindeutig { pfad, .. } => Some(pfad),
            _ => None,
        }
    }

    const A: &[&str] = &["001,1,Feld A", "A005,0,Kanal A", "LC,00,1,Bit A"];
    const B: &[&str] = &["001,1,Feld B"];

    #[test]
    fn zuordnung_nach_dateiname() {
        let (db, dir) = katalog_db(&[
            ("Labels/9Z9-937-08x-09.clb", A),
            ("Labels/9Z9-907-111-AB.lbl", A),
            ("Labels/9Z9-907-111.lbl", B),
            ("Labels/9Z9-906-016-QQX.clb", A),
            ("Labels/9Z9-907-530-V1.clb", A),
            ("Labels/9Z9-907-530-V2.clb", B),
            ("Labels/9Z9-919-475.clb", A),
            ("Labels/DRV/9Z9-919-475.clb", A),
            ("Labels/9Z9-920-860.clb", A),
            ("Labels/DRV/9Z9-920-860.clb", B),
        ]);
        // x = eine Ziffer, Adresse 09 muss passen
        assert_eq!(pfad(&treffer(&db, "9Z9937085E", &[0x09], None)), Some("Labels/9Z9-937-08x-09.clb"));
        assert_eq!(treffer(&db, "9Z9937085E", &[0x46], None), Rohtreffer::Keiner);
        assert_eq!(treffer(&db, "9Z9937085E", &[], None), Rohtreffer::Keiner);
        // Index: gleicher Index genauer als die Datei ohne Index; anderer Index → nichts
        // (Datei ohne Index und ohne Platzhalter ist kein Familienmuster)
        assert_eq!(pfad(&treffer(&db, "9Z9907111AB", &[0x01], None)), Some("Labels/9Z9-907-111-AB.lbl"));
        assert_eq!(treffer(&db, "9Z9907111AC", &[0x01], None), Rohtreffer::Keiner);
        assert_eq!(pfad(&treffer(&db, "9Z9907111", &[0x01], None)), Some("Labels/9Z9-907-111.lbl"));
        // Motorkennung: nur bestätigt
        assert_eq!(pfad(&treffer(&db, "9Z9906016", &[0x01], Some("qqx"))), Some("Labels/9Z9-906-016-QQX.clb"));
        assert_eq!(treffer(&db, "9Z9906016", &[0x01], Some("QQY")), Rohtreffer::Keiner);
        assert!(matches!(treffer(&db, "9Z9906016", &[0x01], None), Rohtreffer::Offen(_)));
        // V1–V4: ungeklärt
        assert!(matches!(treffer(&db, "9Z9907530", &[0x19], None), Rohtreffer::Offen(_)));
        // gleichlautende Kopien: ein Treffer; verschiedene: offen
        match treffer(&db, "9Z9919475", &[0x10], None) {
            Rohtreffer::Eindeutig { kopien, namen, .. } => assert_eq!((kopien, namen.anzahl()), (2, 3)),
            t => panic!("{t:?}"),
        }
        assert!(matches!(treffer(&db, "9Z9920860", &[0x17], None), Rohtreffer::Offen(_)));
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ungeklaerte_variante_wird_nicht_umgangen() {
        let (db, dir) = katalog_db(&[("Labels/9Z9-906-016-QQX.clb", A), ("Labels/9Z9-906-016-QQX2.clb", B), ("Labels/9Z9-906-016.clb", A)]);
        // QQX bestätigt, aber QQX2 ist eine ungeklärte Variante derselben Grundnummer
        assert!(matches!(treffer(&db, "9Z9906016", &[0x01], Some("QQX")), Rohtreffer::Offen(_)));
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn belegte_zuordnung_und_weiterleitung() {
        let (db, dir) = katalog_db(&[
            ("Labels/9Z9-907-530-V1.clb", A),
            ("Labels/9Z9-907-530-V2.clb", B),
            ("Labels/9Z9-937-08x-09.clb", A),
            ("Labels/DRV/9Z9-937-08x-09.clb", B),
            ("Labels/9Z9-907-487.lbl", &["REDIRECT,9Z9-907-487-A.LBL,A,B", "001,1,Grunddatei"]),
            ("Labels/9Z9-907-487-A.LBL", A),
            ("Labels/9Z9-907-488.lbl", &["REDIRECT,9Z9-907-488-X1.LBL,irgendwas!"]),
            ("Labels/9Z9-907-489.lbl", &["REDIRECT,9Z9-907-489-X1.LBL"]),
            ("Labels/9Z9-907-490.lbl", &["REDIRECT,9Z9-907-491.lbl"]),
            ("Labels/9Z9-907-491.lbl", &["REDIRECT,9Z9-907-490.lbl"]),
        ]);
        let q: i64 = db.con.query_row("SELECT id FROM data_source WHERE source_name = 'Synthetischer Katalog'", [], |r| r.get(0)).unwrap();
        let ecu = |teil: &str, adr: u16, datei: &str| {
            let h = db.hersteller("Volkswagen", &[], None).unwrap();
            db.con.execute("INSERT INTO ecu (manufacturer_id, ecu_name, software_number, diagnostic_address, source_id) VALUES (?1, 'SG', ?2, ?3, ?4)", params![h, teil, adr, q]).unwrap();
            let id = db.con.last_insert_rowid();
            let inhalt = serde_json::json!({ "messwertfelder": [{ "block": 1, "feld": 1, "name": "x", "labeldatei": datei }] }).to_string();
            db.con.execute("INSERT INTO ecu_diagnostic_reference (ecu_id, content) VALUES (?1, ?2)", params![id, inhalt]).unwrap();
        };
        ecu("9Z9907530AA", 0x19, "9Z9-907-530-V2.clb");
        ecu("9Z9937085E", 0x09, "DRV/9Z9-937-08x-09.clb");
        ecu("9Z9937086", 0x09, "9Z9-937-08x-09.clb");
        ecu("9Z9937087", 0x09, "9Z9-937-08x-09.clb");
        ecu("9Z9937087", 0x09, "DRV/9Z9-937-08x-09.clb");
        // belegte Variante trotz V1/V2
        match treffer(&db, "9Z9907530AA", &[0x19], None) {
            Rohtreffer::Eindeutig { pfad, weg, .. } => assert_eq!((pfad.as_str(), weg), ("Labels/9Z9-907-530-V2.clb", Weg::Diagnosebericht)),
            t => panic!("{t:?}"),
        }
        // Beleg nur für Adresse 0x19
        assert!(matches!(treffer(&db, "9Z9907530AA", &[0x46], None), Rohtreffer::Offen(_)));
        // eindeutiger Pfad trotz gleichnamiger Dateien
        assert_eq!(pfad(&treffer(&db, "9Z9937085E", &[0x09], None)), Some("Labels/DRV/9Z9-937-08x-09.clb"));
        // bloßer Dateiname bei verschiedenen Kandidaten: offen
        assert!(matches!(treffer(&db, "9Z9937086", &[0x09], None), Rohtreffer::Offen(_)));
        // Bericht nennt bloßen Namen und Pfad derselben Datei: der Pfad gilt
        assert_eq!(pfad(&treffer(&db, "9Z9937087", &[0x09], None)), Some("Labels/DRV/9Z9-937-08x-09.clb"));
        // Index A: die Datei mit Index direkt; Index B: über die bedingte Weiterleitung
        match treffer(&db, "9Z9907487A", &[0x01], None) {
            Rohtreffer::Eindeutig { pfad, weitergeleitet, .. } => assert_eq!((pfad.as_str(), weitergeleitet), ("Labels/9Z9-907-487-A.LBL", false)),
            t => panic!("{t:?}"),
        }
        match treffer(&db, "9Z9907487B", &[0x01], None) {
            Rohtreffer::Eindeutig { pfad, weitergeleitet, .. } => assert_eq!((pfad.as_str(), weitergeleitet), ("Labels/9Z9-907-487-A.LBL", true)),
            t => panic!("{t:?}"),
        }
        // Index C: keine Bedingung trifft zu, die Datei ohne Index ist kein Familienmuster
        assert_eq!(treffer(&db, "9Z9907487C", &[0x01], None), Rohtreffer::Keiner);
        // ohne Index: die Datei selbst
        match treffer(&db, "9Z9907487", &[0x01], None) {
            Rohtreffer::Eindeutig { pfad, namen, .. } => assert_eq!((pfad.as_str(), namen.felder[&(1, 1)].as_str()), ("Labels/9Z9-907-487.lbl", "Grunddatei")),
            t => panic!("{t:?}"),
        }
        // unbekannte Bedingung, fehlendes Ziel, Zyklus: kein Treffer
        assert!(matches!(treffer(&db, "9Z9907488", &[0x01], None), Rohtreffer::Offen(_)));
        assert!(matches!(treffer(&db, "9Z9907489", &[0x01], None), Rohtreffer::Offen(_)));
        assert!(matches!(treffer(&db, "9Z9907490", &[0x01], None), Rohtreffer::Offen(_)));
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Der zwischengespeicherte Labelindex folgt Import, Ersetzen (gleich groß,
    /// anderer Inhalt) und Entfernen der Katalogquelle.
    #[test]
    fn labelindex_folgt_import_ersetzen_entfernen() {
        use crate::db::textkatalog::{KatalogQuelle, QuellDatei, Textkatalog};
        let dir = std::env::temp_dir().join(format!("ecuwb-roh-stand-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = Db::oeffnen(&dir.join("t.sqlite")).unwrap();
        let katalog = |datei: &str, feld: &str| Textkatalog {
            quelle: KatalogQuelle { name: "Stand".into(), ..Default::default() },
            quelle_datei: vec![QuellDatei { datei: datei.into(), kategorie: "Labeltext".into(), zeilen: vec![format!("001,1,{feld}")] }],
            ..Default::default()
        };
        let namen = |db: &Db| match db.rohlabels("9Z9937081", &[0x09], None).unwrap() {
            Rohtreffer::Eindeutig { pfad, namen, .. } => Some((pfad, namen.felder.get(&(1, 1)).cloned())),
            _ => None,
        };
        assert_eq!(namen(&db), None);
        db.textkatalog_importieren(&katalog("Labels/9Z9-937-081.clb", "Feld A")).unwrap();
        let a = namen(&db).expect("nach dem Import gefunden");
        assert_eq!(a, ("Labels/9Z9-937-081.clb".to_string(), Some("Feld A".to_string())));
        assert_eq!(namen(&db), Some(a.clone()), "aus dem Speicher dasselbe");
        // gleich groß ersetzen: andere Zeile, gleiche Zeilenzahl
        db.textkatalog_importieren(&katalog("Labels/9Z9-937-081.clb", "Feld B")).unwrap();
        assert_eq!(namen(&db).unwrap().1.as_deref(), Some("Feld B"));
        // durch eine andere Datei ersetzen
        db.textkatalog_importieren(&katalog("Andere/9Z9-937-081.clb", "Feld C")).unwrap();
        assert_eq!(namen(&db).unwrap().0, "Andere/9Z9-937-081.clb");
        let q: i64 = db.con.query_row("SELECT id FROM data_source WHERE source_name = 'Stand'", [], |r| r.get(0)).unwrap();
        assert!(db.quelle_entfernen(q).unwrap());
        assert_eq!(namen(&db), None, "nach dem Entfernen keine Zuordnung mehr");
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Zeitmessung mit einem synthetischen Katalog (~400 000 Labelzeilen):
    /// `cargo test --release --lib rohlabel_zeitmessung -- --ignored --nocapture`
    #[test]
    #[ignore = "Zeitmessung, dauert"]
    fn rohlabel_zeitmessung() {
        use crate::db::textkatalog::{KatalogQuelle, QuellDatei, Textkatalog};
        let dir = std::env::temp_dir().join(format!("ecuwb-roh-zeit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = Db::oeffnen(&dir.join("t.sqlite")).unwrap();
        // 1600 Dateien à 250 Zeilen = 400 000 Zeilen
        let dateien: Vec<QuellDatei> = (0..1600)
            .map(|i| QuellDatei {
                datei: format!("Labels/{}9Z-{:03}-{:03}.clb", i % 10, i / 10 % 1000, i),
                kategorie: "Labeltext".into(),
                zeilen: (0..250).map(|z| if z < 200 { format!("{:03},{},Feld {z}", z / 4 + 1, z % 4 + 1) } else { format!("A{:03},0,Kanal {z}", z) }).collect(),
            })
            .collect();
        let k = Textkatalog { quelle: KatalogQuelle { name: "Zeit".into(), ..Default::default() }, quelle_datei: dateien, ..Default::default() };
        let mess = |was: &str, f: &mut dyn FnMut()| {
            let t = std::time::Instant::now();
            f();
            eprintln!("{was:<45} {:>8.1} ms", t.elapsed().as_secs_f64() * 1e3);
        };
        mess("Import (400 000 Zeilen)", &mut || {
            db.textkatalog_importieren(&k).unwrap();
        });
        for sql in [
            "SELECT source_id, file FROM text_catalog WHERE kind = 'LABEL' GROUP BY source_id, file ORDER BY source_id, file",
            "SELECT text FROM text_catalog WHERE source_id = 1 AND kind = 'LABEL' AND file = 'x' ORDER BY line_no, id",
        ] {
            let mut st = db.con.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let plan: Vec<String> = st.query_map([], |r| r.get::<_, String>(3)).unwrap().map(|r| r.unwrap()).collect();
            eprintln!("Plan: {}", plan.join(" | "));
        }
        mess("Katalogstand (je Abfrage)", &mut || {
            db.katalog_stand().unwrap();
        });
        mess("Labelindex Erstaufbau", &mut || {
            db.label_index().unwrap();
        });
        mess("Labelindex aus dem Speicher", &mut || {
            db.label_index().unwrap();
        });
        mess("100 Zuordnungen (Teilenummern)", &mut || {
            for i in 0..100 {
                let _ = db.rohlabels(&format!("{}9Z{:03}{:03}", i % 10, i / 10 % 1000, i), &[0x01], None).unwrap();
            }
        });
        mess("Zeilen einer Datei", &mut || {
            db.label_zeilen(1, "Labels/09Z-000-000.clb").unwrap();
        });
        // Drag-and-drop desselben Umfangs als Datei: Typ, Hintergrundprüfung, Übernahme
        let pfad = dir.join("gross.toml");
        let mut t = String::from("[quelle]\nname = \"Abgelegt\"\n");
        for d in &k.quelle_datei {
            t.push_str(&format!("\n[[quelle_datei]]\ndatei = \"{}\"\nkategorie = \"Labeltext\"\nzeilen = [\n", d.datei));
            for z in &d.zeilen {
                t.push_str(&format!("  \"{z}\",\n"));
            }
            t.push_str("]\n");
        }
        std::fs::write(&pfad, &t).unwrap();
        eprintln!("Ablagedatei {:.1} MB, {} Zeilen", t.len() as f64 / 1e6, t.lines().count());
        mess("Ablegen: Art erkennen", &mut || {
            crate::db::import::erkennen(&pfad).unwrap();
        });
        let mut g = None;
        mess("Ablegen: Prüfung im Hintergrundauftrag", &mut || {
            g = Some(crate::db::import::pruefen(&pfad, "", "", &|_| {}).unwrap());
        });
        let mut fp = 0;
        mess("Ablegen: Abgleich mit der Datenbank", &mut || {
            fp = crate::db::import::abgleichen(&db, g.take().unwrap()).unwrap().fingerabdruck;
        });
        mess("Ablegen: Übernahme (gleicher Inhalt)", &mut || {
            crate::db::import::datei_wie_geprueft(&db, &pfad, "", "", fp).unwrap();
        });
        mess("Labelindex nach der Übernahme", &mut || {
            db.label_index().unwrap();
        });
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

