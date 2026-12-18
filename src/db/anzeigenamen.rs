//! Anzeigenamen für EIN Steuergerät: Namen der Anpassungskanäle, Beschreibungen
//! der Codier-Bytes/-Bits und Namen der Messwertfelder (Block/Feld).
//!
//! Strenger als [`Db::wissen_zur_teilenummer_an`], und NUR für diese Namen
//! (Fehlertexte, Kennungen, Sollbereiche, Service-Rückstellung usw. nehmen
//! weiter den bisherigen Weg):
//!
//! **Automatisch beschriftet wird nur bei**
//! 1. gleicher normalisierter Teilenummer einschließlich Index ([`norm`]) und
//! 2. passender Diagnoseadresse. Die Adresse des gewählten Geräts wird vorher
//!    umgesetzt, wenn sie eine TP-2.0-Kanaladresse ist und eine belegte
//!    Umsetzung kennt ([`TP20_BELEGT`], dazu die Verbauliste des Gateways).
//!    Einträge ohne Adresse in der Datenbank gelten für jede Adresse.
//!
//! Passt die Teilenummer an MEHREREN der möglichen Diagnoseadressen, ist der
//! Treffer uneindeutig: keine automatischen Namen (die Anzeige bleibt bei
//! ihrer bisherigen Beschriftung), nur Hinweise. Schwächere Treffer (anderer
//! oder fehlender Index, gleiche Grundnummer, andere Adresse) werden nie
//! automatisch genommen, sondern als [`Hinweis`] gemeldet — für die
//! Teileansicht (`db teil`, Werkzeuge → Fahrzeug-Datenbank).
//!
//! **Priorität je Schlüssel** (Kanal, Byte/Bit, Block/Feld), wenn mehrere
//! Quellen einen Namen haben:
//! 1. eigene Texte — gelten immer zuerst; das prüft der Abnehmer selbst
//!    (Messwert-Texte, Codiertexte), sie stehen nicht in den Quellen;
//! 2. die Quelle „Eigene Labels“ (von Hand eingetragen);
//! 3. die vom Nutzer bevorzugte Quelle ([`bevorzugte_quelle_setzen`]);
//! 4. sonst die zuletzt übernommene Quelle (höchste Quellnummer — ein Neuimport
//!    ersetzt eine Quelle und macht sie damit zur neuesten).
//!
//! Abweichende Namen anderer passender Quellen gehen nicht verloren: sie stehen
//! in [`Eintrag::andere`] (gleichlautende Belege zählen als ein Name).
//!
//! **Zuletzt** ergänzen Rohlabels aus dem lokalen Textkatalog Schlüssel, die
//! sonst keinen Namen hätten ([`super::rohlabels`], eigene strenge Zuordnung);
//! sie ersetzen nie einen vorhandenen Namen. Was dabei passiert ist, steht einmal
//! je Steuergerät in [`Anzeigenamen::rohlabel`].

use super::teile::{ist_platzhalter, norm, passt};
use super::Db;
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use std::collections::BTreeMap;

/// Belegte Umsetzungen TP-2.0-Kanaladresse → Diagnoseadresse, gelesen aus der
/// Verbauliste des Gateways am Golf 6 (Aufnahme in `sim.rs`, Test
/// `kwp::tests::gateway_verbauliste_und_codierung_wie_am_golf6`):
/// Gateway 0x19 an Kanal 0x1F, Bordnetz 0x09 an Kanal 0x20. Ohne belegte
/// Umsetzung gilt die Kanaladresse als Diagnoseadresse (Motor 0x01, ABS 0x03 …).
pub const TP20_BELEGT: &[(u8, u8)] = &[(0x1F, 0x19), (0x20, 0x09)];

/// Welche Adresse das gewählte Gerät hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Geraeteadresse {
    /// Diagnoseadresse (UDS, K-Leitung, Label-Dateien): 0x17 = Kombi
    Diagnose(u16),
    /// logische TP-2.0-Kanaladresse (TP-2.0-Reiter, `kwp-…`): 0x20 = Bordnetz am Golf 6
    Tp20(u8),
}

impl Geraeteadresse {
    /// Mögliche Diagnoseadressen. `verbau`: Umsetzungen (TP-2.0-Kanal, Diagnoseadresse)
    /// aus der Verbauliste des Gateways dieses Autos, falls gelesen — sie gehen vor.
    pub fn diagnoseadressen(self, verbau: &[(u8, u8)]) -> Vec<u16> {
        match self {
            Geraeteadresse::Diagnose(a) => vec![a],
            Geraeteadresse::Tp20(k) => {
                let mut v: Vec<u16> = verbau.iter().filter(|(t, _)| *t == k).map(|(_, d)| u16::from(*d)).collect();
                if v.is_empty() {
                    v = TP20_BELEGT.iter().filter(|(t, _)| *t == k).map(|(_, d)| u16::from(*d)).collect();
                }
                if v.is_empty() {
                    v.push(u16::from(k));
                }
                v.sort_unstable();
                v.dedup();
                v
            }
        }
    }

    /// „09“ bzw. „TP 20“ für Meldungen.
    pub fn text(self) -> String {
        match self {
            Geraeteadresse::Diagnose(a) => format!("{a:02X}"),
            Geraeteadresse::Tp20(k) => format!("TP {k:02X}"),
        }
    }
}

/// Ein Name aus einer Quelle.
#[derive(Debug, Clone, PartialEq)]
pub struct Beleg {
    pub name: String,
    /// Name der Quelle („Labelsammlung 1.0“)
    pub quelle: String,
    pub quelle_id: i64,
    /// Art der Quelle (USER, COMMUNITY …)
    pub art: String,
    /// Herkunft innerhalb der Quelle (bei Messwertfeldern die Labeldatei), sonst leer
    pub herkunft: String,
}

/// Der gewählte Name zu einem Schlüssel und abweichende Namen anderer Quellen.
#[derive(Debug, Clone, PartialEq)]
pub struct Eintrag {
    pub name: String,
    pub quelle: String,
    pub herkunft: String,
    /// abweichende Namen anderer passender Quellen (je Name einmal)
    pub andere: Vec<Beleg>,
}

impl Eintrag {
    /// Widersprechen sich passende Quellen?
    pub fn widerspruch(&self) -> bool {
        !self.andere.is_empty()
    }

    /// „aus Labelsammlung 1.0 (03C-906-016.lbl)“ — für Tooltips/Detailbereiche.
    pub fn herkunft_text(&self) -> String {
        if self.herkunft.is_empty() {
            crate::tr!("aus {a}", a = self.quelle)
        } else {
            crate::tr!("aus {a} ({b})", a = self.quelle, b = self.herkunft)
        }
    }

    /// Zeilen „anders in …“ für abweichende Belege.
    pub fn andere_text(&self) -> Vec<String> {
        self.andere.iter().map(|b| crate::tr!("anders in {a}: {b}", a = b.quelle, b = b.name)).collect()
    }
}

/// Warum ein Treffer nur ein Hinweis ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grund {
    /// gleiche Teilenummer, aber eine andere Diagnoseadresse
    AndereAdresse,
    /// Index fehlt oder ist zusätzlich da (5K0937086 ↔ 5K0937086B)
    Index,
    /// gleiche Grundnummer, anderer Index (5K0937086B ↔ 5K0937086C)
    Grundnummer,
    /// gleiche Teilenummer an mehreren der möglichen Adressen
    Uneindeutig,
}

/// Schwächerer Treffer — wird nicht automatisch als Name genommen.
#[derive(Debug, Clone, PartialEq)]
pub struct Hinweis {
    pub teilenummer: String,
    pub adresse: Option<u16>,
    pub quelle: String,
    pub grund: Grund,
    /// Anzahl Namen (Kanäle + Codier-Einträge + Messwertfelder)
    pub anzahl: usize,
}

impl Hinweis {
    pub fn text(&self) -> String {
        let a = self.adresse.map(|a| format!("{a:02X}")).unwrap_or_else(|| "–".into());
        let g = match self.grund {
            Grund::AndereAdresse => crate::tr!("andere Adresse"),
            Grund::Index => crate::tr!("Index abweichend"),
            Grund::Grundnummer => crate::tr!("nur gleiche Grundnummer"),
            Grund::Uneindeutig => crate::tr!("mehrere passende Adressen"),
        };
        crate::tr!("Hinweis: {t} an Adresse {a} in „{q}“ ({n} Namen) — {g}, nicht automatisch verwendet", t = self.teilenummer, a = a, q = self.quelle, n = self.anzahl, g = g)
    }
}

/// Anzeigenamen eines Steuergeräts (siehe Modulbeschreibung).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Anzeigenamen {
    /// gesuchte Teilenummer, normalisiert
    pub teilenummer: String,
    /// Diagnoseadresse, deren Einträge genommen wurden (None: nur Einträge ohne Adresse)
    pub adresse: Option<u16>,
    pub kanaele: BTreeMap<u16, Eintrag>,
    /// (Byte, Bit) — Bit None = ganzes Byte
    pub codierung: BTreeMap<(u16, Option<u8>), Eintrag>,
    /// (Block, Feld)
    pub felder: BTreeMap<(u16, u8), Eintrag>,
    pub hinweise: Vec<Hinweis>,
    /// Rohlabels: verwendet (mit Datei) oder bewusst nicht (mit Grund)
    pub rohlabel: Option<Rohstand>,
}

/// Was die Rohlabels zu diesem Steuergerät beigetragen haben.
#[derive(Debug, Clone, PartialEq)]
pub enum Rohstand {
    Verwendet {
        /// vollständiger Katalogpfad
        pfad: String,
        quelle: String,
        weg: super::rohlabels::Weg,
        weitergeleitet: bool,
        /// ergänzte Namen
        ergaenzt: usize,
    },
    /// passende Labeldateien gefunden, aber nicht eindeutig: keine Namen daraus
    Offen(String),
}

impl Rohstand {
    /// Eine Zeile für den Diagnose-/Quellenbereich.
    pub fn text(&self) -> String {
        match self {
            Rohstand::Verwendet { pfad, quelle, weg, weitergeleitet, ergaenzt } => {
                let wie = match (weg, weitergeleitet) {
                    (super::rohlabels::Weg::Diagnosebericht, false) => crate::tr!("laut Diagnosebericht"),
                    (super::rohlabels::Weg::Diagnosebericht, true) => crate::tr!("laut Diagnosebericht, weitergeleitet"),
                    (super::rohlabels::Weg::Dateiname, false) => crate::tr!("nach Dateiname"),
                    (super::rohlabels::Weg::Dateiname, true) => crate::tr!("nach Dateiname, weitergeleitet"),
                    (super::rohlabels::Weg::Bestaetigt, false) => crate::tr!("bestätigt"),
                    (super::rohlabels::Weg::Bestaetigt, true) => crate::tr!("bestätigt, weitergeleitet"),
                };
                crate::tr!("Rohlabel {p} ({w}, „{q}“): {n} fehlende Namen ergänzt", p = pfad, w = wie, q = quelle, n = ergaenzt)
            }
            Rohstand::Offen(g) => crate::tr!("Rohlabels nicht verwendet: {g}", g = g),
        }
    }
}

impl Anzeigenamen {
    pub fn ist_leer(&self) -> bool {
        self.kanaele.is_empty() && self.codierung.is_empty() && self.felder.is_empty()
    }

    pub fn kanal(&self, k: u16) -> Option<&str> {
        self.kanaele.get(&k).map(|e| e.name.as_str())
    }

    /// Anzahl Schlüssel mit widersprüchlichen Namen.
    pub fn widersprueche(&self) -> usize {
        self.kanaele.values().chain(self.codierung.values()).chain(self.felder.values()).filter(|e| e.widerspruch()).count()
    }

    /// Codier-Namen als Label-Einträge (nur Beschriftung, ohne Abhängigkeiten).
    pub fn codier_labels(&self) -> Vec<crate::labels::Coding> {
        self.codierung
            .iter()
            .map(|((byte, bit), e)| crate::labels::Coding { byte: *byte, bit: *bit, name: e.name.clone(), benoetigt: Vec::new(), schliesst_aus: Vec::new() })
            .collect()
    }
}

/// Bereich/Schlüssel in `eigener_text` für die bevorzugte Quelle (keine Migration nötig;
/// der Bereich gehört nicht zu den Text-Dateien der Sicherung und nicht zum Export).
const WAHL_BEREICH: &str = "quellwahl";
const WAHL_SCHLUESSEL: &str = "anzeigenamen";

impl Db {
    /// Bevorzugte Quelle für Anzeigenamen merken (Art und Name, übersteht einen
    /// Neuimport der Quelle); None = keine Vorgabe (neueste Quelle gewinnt).
    pub fn bevorzugte_quelle_setzen(&self, q: Option<&super::Quelle>) -> Result<()> {
        match q {
            Some(q) => self.con.execute(
                "INSERT OR REPLACE INTO eigener_text (bereich, schluessel, text, geaendert) VALUES (?1, ?2, ?3, ?4)",
                params![WAHL_BEREICH, WAHL_SCHLUESSEL, format!("{}|{}", q.art.text(), q.name), crate::report::now_local()],
            )?,
            None => self.con.execute("DELETE FROM eigener_text WHERE bereich = ?1 AND schluessel = ?2", params![WAHL_BEREICH, WAHL_SCHLUESSEL])?,
        };
        Ok(())
    }

    /// Bevorzugte Quelle für Anzeigenamen: (Art, Name), falls gesetzt.
    pub fn bevorzugte_quelle(&self) -> Result<Option<(String, String)>> {
        let t: Option<String> = self
            .con
            .query_row("SELECT text FROM eigener_text WHERE bereich = ?1 AND schluessel = ?2", params![WAHL_BEREICH, WAHL_SCHLUESSEL], |r| r.get(0))
            .optional()?;
        Ok(t.and_then(|t| t.split_once('|').map(|(a, n)| (a.to_string(), n.to_string()))))
    }

    /// Anzeigenamen für das Gerät mit `teilenummer` an `adresse` (siehe Modulbeschreibung).
    /// `verbau`: Umsetzungen (TP-2.0-Kanal, Diagnoseadresse) aus der Verbauliste, falls bekannt.
    pub fn anzeigenamen(&self, teilenummer: &str, adresse: Geraeteadresse, verbau: &[(u8, u8)]) -> Result<Anzeigenamen> {
        self.anzeigenamen_mit(teilenummer, adresse, verbau, None)
    }

    /// Wie [`Db::anzeigenamen`], dazu die vom Steuergerät gelesene Motorkennung
    /// (nur für die Wahl der Rohlabels, z. B. „…-CAX.clb“).
    pub fn anzeigenamen_mit(&self, teilenummer: &str, adresse: Geraeteadresse, verbau: &[(u8, u8)], motor: Option<&str>) -> Result<Anzeigenamen> {
        let adressen = self.diagnoseadressen_fuer(teilenummer, adresse, verbau)?;
        let mut a = self.anzeigenamen_an(teilenummer, &adressen)?;
        self.rohlabels_ergaenzen(&mut a, &adressen, motor)?;
        Ok(a)
    }

    /// Diagnoseadressen eines Geräts. Ein TP-2.0-Kanal, den weder die Verbauliste
    /// noch [`TP20_BELEGT`] umsetzt, ist meist nicht die Diagnoseadresse (Tür
    /// Fahrer: Kanal 22, Adresse 42): dann gilt die Adresse, an der die
    /// Teilenummer in der Datenbank steht, falls eindeutig
    /// ([`Db::diagnoseadresse_zur_teilenummer`]); sonst der Kanal selbst.
    pub fn diagnoseadressen_fuer(&self, teilenummer: &str, adresse: Geraeteadresse, verbau: &[(u8, u8)]) -> Result<Vec<u16>> {
        if let Geraeteadresse::Tp20(k) = adresse {
            let umgesetzt = verbau.iter().chain(TP20_BELEGT).any(|(t, _)| *t == k);
            if !umgesetzt {
                if let Some(a) = self.diagnoseadresse_zur_teilenummer(teilenummer, "", Some(u16::from(k)))? {
                    return Ok(vec![a]);
                }
            }
        }
        Ok(adresse.diagnoseadressen(verbau))
    }

    /// Diagnoseadresse zu Teilenummer + Anfrage-CAN-ID (`can_tx`), wenn genau
    /// ein Gerät beides zusammen hat — sonst `None` (kein Treffer oder
    /// mehrdeutig, keine Erfindung, gleiche Zurückhaltung wie der Rest dieses
    /// Moduls). Für Abnehmer, die nur die CAN-ID kennen, keine Diagnoseadresse
    /// (z. B. [`crate::anpassung::Geraet`] ohne Live-Scan).
    pub fn diagnoseadresse_zur_can_id(&self, teilenummer: &str, can_tx: u16) -> Result<Option<u16>> {
        let gesucht = norm(teilenummer);
        if gesucht.is_empty() {
            return Ok(None);
        }
        // Vergleich über `norm` wie in `diagnoseadresse_zur_teilenummer` (SQL-Ersatz
        // würde z. B. Unterstriche anders behandeln als `norm`).
        let mut st = self.con.prepare(
            "SELECT software_number, diagnostic_address FROM ecu
             WHERE can_tx = ?1 AND diagnostic_address IS NOT NULL AND software_number <> ''",
        )?;
        let mut adressen: Vec<u16> = st
            .query_map(params![can_tx], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u16>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter(|(t, _)| norm(t) == gesucht)
            .map(|(_, a)| a)
            .collect();
        adressen.sort_unstable();
        adressen.dedup();
        Ok(match adressen.as_slice() {
            [a] => Some(*a),
            _ => None,
        })
    }

    /// Fehlende Namen aus den Rohlabels ergänzen (nie vorhandene ersetzen).
    fn rohlabels_ergaenzen(&self, a: &mut Anzeigenamen, adressen: &[u16], motor: Option<&str>) -> Result<()> {
        use super::rohlabels::Rohtreffer;
        a.rohlabel = match self.rohlabels(&a.teilenummer, adressen, motor)? {
            Rohtreffer::Keiner => None,
            Rohtreffer::Offen(g) => Some(Rohstand::Offen(g)),
            Rohtreffer::Eindeutig { pfad, quelle_id, weg, weitergeleitet, namen, .. } => {
                let quelle = self.rohlabel_quelle(quelle_id);
                let eintrag = |name: String| Eintrag { name, quelle: quelle.clone(), herkunft: crate::tr!("Rohlabel {a}", a = &pfad), andere: Vec::new() };
                let mut ergaenzt = 0;
                for (k, n) in namen.kanaele {
                    if let std::collections::btree_map::Entry::Vacant(e) = a.kanaele.entry(k) {
                        e.insert(eintrag(n));
                        ergaenzt += 1;
                    }
                }
                for (k, n) in namen.codierung {
                    if let std::collections::btree_map::Entry::Vacant(e) = a.codierung.entry(k) {
                        e.insert(eintrag(n));
                        ergaenzt += 1;
                    }
                }
                for (k, n) in namen.felder {
                    if let std::collections::btree_map::Entry::Vacant(e) = a.felder.entry(k) {
                        e.insert(eintrag(n));
                        ergaenzt += 1;
                    }
                }
                if ergaenzt > 0 && a.adresse.is_none() {
                    // die Zuordnung galt für die (einzige) Diagnoseadresse des Geräts
                    a.adresse = match adressen {
                        [x] => Some(*x),
                        _ => None,
                    };
                }
                (ergaenzt > 0).then_some(Rohstand::Verwendet { pfad, quelle, weg, weitergeleitet, ergaenzt })
            }
        };
        Ok(())
    }

    /// Anzeigenamen je Diagnoseadresse, an der die Teilenummer genau steht (für die
    /// Teileansicht ohne Adresse: gleiche Teilenummer an zwei Adressen getrennt).
    pub fn anzeigenamen_je_adresse(&self, teilenummer: &str) -> Result<Vec<Anzeigenamen>> {
        let gesucht = norm(teilenummer);
        let mut adressen: Vec<Option<u16>> = self.geraete()?.into_iter().filter(|g| norm(&g.teil) == gesucht).map(|g| g.adresse).collect();
        adressen.sort_unstable();
        adressen.dedup();
        let mut v = Vec::new();
        for a in adressen.into_iter().flatten() {
            v.push(self.anzeigenamen_an(teilenummer, &[a])?);
        }
        if v.is_empty() {
            // nur Einträge ohne Adresse (oder gar nichts): Hinweise trotzdem zeigen
            v.push(self.anzeigenamen_an(teilenummer, &[])?);
        }
        Ok(v)
    }

    fn geraete(&self) -> Result<Vec<Geraet>> {
        let mut st = self.con.prepare(
            "SELECT e.id, e.software_number, e.diagnostic_address, e.source_id, s.source_name, s.source_type
             FROM ecu e JOIN data_source s ON s.id = e.source_id WHERE e.software_number <> '' ORDER BY e.source_id, e.id",
        )?;
        let v = st
            .query_map([], |r| Ok(Geraet { id: r.get(0)?, teil: r.get(1)?, adresse: r.get(2)?, quelle_id: r.get(3)?, quelle: r.get(4)?, art: r.get(5)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Belege eines Geräts: Kanäle, Codierung, Felder.
    fn belege(&self, g: &Geraet) -> Result<Belege> {
        let mut b = Belege::default();
        let beleg = |name: String, herkunft: String| Beleg { name: name.trim().to_string(), quelle: g.quelle.clone(), quelle_id: g.quelle_id, art: g.art.clone(), herkunft: herkunft.trim().to_string() };
        let mut st = self.con.prepare_cached("SELECT channel, name FROM adaptation WHERE ecu_id = ?1 ORDER BY id")?;
        for r in st.query_map(params![g.id], |r| Ok((r.get::<_, u16>(0)?, r.get::<_, String>(1)?)))? {
            let (k, n) = r?;
            if !ist_platzhalter(&n) {
                b.kanaele.push((k, beleg(n, String::new())));
            }
        }
        let mut st = self.con.prepare_cached("SELECT byte_index, bit_index, label FROM coding_item WHERE ecu_id = ?1 ORDER BY id")?;
        for r in st.query_map(params![g.id], |r| Ok((r.get::<_, u16>(0)?, r.get::<_, Option<u8>>(1)?, r.get::<_, String>(2)?)))? {
            let (byte, bit, n) = r?;
            if !n.trim().is_empty() {
                b.codierung.push(((byte, bit), beleg(n, String::new())));
            }
        }
        let d = super::diagnosedaten::ecu_laden(&self.con, g.id)?;
        for m in d.messwertfelder {
            if !m.name.trim().is_empty() {
                b.felder.push(((m.block, m.feld), beleg(m.name, m.labeldatei)));
            }
        }
        // Name eines Sollbereichs beschriftet das Feld, wenn es sonst keinen Namen hat
        for s in d.sollbereiche {
            if !s.name.trim().is_empty() && !b.felder.iter().any(|(k, x)| *k == (s.block, s.feld) && x.quelle_id == g.quelle_id) {
                b.felder.push(((s.block, s.feld), beleg(s.name, s.labeldatei)));
            }
        }
        Ok(b)
    }

    /// Anzeigenamen für eine der Diagnoseadressen `adressen` (leer: nur Einträge ohne Adresse).
    fn anzeigenamen_an(&self, teilenummer: &str, adressen: &[u16]) -> Result<Anzeigenamen> {
        let gesucht = norm(teilenummer);
        let mut a = Anzeigenamen { teilenummer: gesucht.clone(), ..Default::default() };
        if gesucht.len() < 9 {
            return Ok(a);
        }
        let geraete = self.geraete()?;
        let genau: Vec<&Geraet> = geraete.iter().filter(|g| norm(&g.teil) == gesucht).collect();
        let mut passende: Vec<u16> = genau.iter().filter_map(|g| g.adresse).filter(|x| adressen.contains(x)).collect();
        passende.sort_unstable();
        passende.dedup();
        let gewaehlt = match passende.as_slice() {
            [x] => Some(*x),
            _ => None,
        };
        let uneindeutig = passende.len() > 1;
        a.adresse = gewaehlt;
        let mut belege = Belege::default();
        for g in &genau {
            let nimmt = !uneindeutig && (g.adresse.is_none() || g.adresse == gewaehlt);
            let b = self.belege(g)?;
            if nimmt {
                belege.anhaengen(b);
            } else if !b.ist_leer() {
                let grund = if uneindeutig && g.adresse.is_some_and(|x| adressen.contains(&x)) { Grund::Uneindeutig } else { Grund::AndereAdresse };
                a.hinweise.push(Hinweis { teilenummer: norm(&g.teil), adresse: g.adresse, quelle: g.quelle.clone(), grund, anzahl: b.anzahl() });
            }
        }
        // schwächere Teilenummern-Treffer nur als Hinweis
        for g in geraete.iter().filter(|g| norm(&g.teil) != gesucht) {
            let grund = match passt(&gesucht, &norm(&g.teil)) {
                2 => Grund::Index,
                1 => Grund::Grundnummer,
                _ => continue,
            };
            let b = self.belege(g)?;
            if !b.ist_leer() {
                a.hinweise.push(Hinweis { teilenummer: norm(&g.teil), adresse: g.adresse, quelle: g.quelle.clone(), grund, anzahl: b.anzahl() });
            }
        }
        let wahl = self.bevorzugte_quelle()?;
        let rang = |b: &Beleg| -> (u8, i64) {
            let klasse = if b.art == super::QuellArt::User.text() && b.quelle == super::labels::QUELLE {
                2
            } else if wahl.as_ref().is_some_and(|(wa, wn)| *wa == b.art && *wn == b.quelle) {
                1
            } else {
                0
            };
            (klasse, b.quelle_id)
        };
        a.kanaele = waehlen(belege.kanaele, &rang);
        a.codierung = waehlen(belege.codierung, &rang);
        a.felder = waehlen(belege.felder, &rang);
        Ok(a)
    }
}

struct Geraet {
    id: i64,
    teil: String,
    adresse: Option<u16>,
    quelle_id: i64,
    quelle: String,
    /// Art der Quelle (USER, COMMUNITY …)
    art: String,
}

#[derive(Default)]
struct Belege {
    kanaele: Vec<(u16, Beleg)>,
    codierung: Vec<((u16, Option<u8>), Beleg)>,
    felder: Vec<((u16, u8), Beleg)>,
}

impl Belege {
    fn ist_leer(&self) -> bool {
        self.kanaele.is_empty() && self.codierung.is_empty() && self.felder.is_empty()
    }

    fn anzahl(&self) -> usize {
        self.kanaele.len() + self.codierung.len() + self.felder.len()
    }

    fn anhaengen(&mut self, b: Belege) {
        self.kanaele.extend(b.kanaele);
        self.codierung.extend(b.codierung);
        self.felder.extend(b.felder);
    }
}

/// Gleichlautend? (Leerzeichen und Groß/klein zählen nicht)
fn gleich(a: &str, b: &str) -> bool {
    let n = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    n(a) == n(b)
}

/// Je Schlüssel den Beleg mit dem höchsten Rang wählen; abweichende Namen als `andere`.
fn waehlen<K: Ord + Copy>(liste: Vec<(K, Beleg)>, rang: &dyn Fn(&Beleg) -> (u8, i64)) -> BTreeMap<K, Eintrag> {
    let mut je: BTreeMap<K, Vec<Beleg>> = BTreeMap::new();
    for (k, b) in liste {
        je.entry(k).or_default().push(b);
    }
    je.into_iter()
        .map(|(k, mut v)| {
            // stabil: bei gleichem Rang gewinnt der spätere Eintrag (neuere Zeile derselben Quelle)
            let beste = (0..v.len()).max_by_key(|i| (rang(&v[*i]), *i)).expect("nicht leer");
            let b = v.remove(beste);
            let mut andere: Vec<Beleg> = Vec::new();
            for x in v {
                if !gleich(&x.name, &b.name) && !andere.iter().any(|y| gleich(&y.name, &x.name)) {
                    andere.push(x);
                }
            }
            (k, Eintrag { name: b.name, quelle: b.quelle, herkunft: b.herkunft, andere })
        })
        .collect()
}

impl Db {
    /// Teileansicht als Textzeilen (Terminal `db teil`, GUI „🔎 Teilenummer“):
    /// Namen von Kanälen, Codierung und Messwertfeldern nur bei genau gleicher
    /// Teilenummer und Adresse (ohne Adresse je Adresse getrennt), mit Quelle und
    /// abweichenden Namen; das übrige Wissen wie bisher; schwächere Treffer als Hinweis.
    pub fn teileansicht(&self, teilenummer: &str, adresse: Option<u16>) -> Result<Vec<String>> {
        let mut z = Vec::new();
        let w = self.wissen_zur_teilenummer_an(teilenummer, adresse)?;
        let namen = match adresse {
            Some(a) => vec![self.anzeigenamen(teilenummer, Geraeteadresse::Diagnose(a), &[])?],
            None => self.anzeigenamen_je_adresse(teilenummer)?,
        };
        if w.is_none() && namen.iter().all(|n| n.ist_leer() && n.hinweise.is_empty()) {
            return Ok(vec![crate::tr!("Zu {a} steht nichts in der Datenbank.", a = teilenummer)]);
        }
        if let Some(w) = &w {
            z.push(format!("{}  {}", w.zusammenfassung(), w.name));
        }
        for n in &namen {
            if n.ist_leer() {
                if let Some(a) = adresse {
                    z.push(crate::tr!("  Keine Namen für Adresse {a} (Teilenummer und Adresse müssen genau passen).", a = format!("{a:02X}")));
                }
                if let Some(r) = &n.rohlabel {
                    z.push(format!("  {}", r.text()));
                }
                continue;
            }
            let wo = n.adresse.or(adresse).map(|a| format!("{a:02X}")).unwrap_or_else(|| "–".into());
            z.push(crate::tr!("  Namen für {t} an Adresse {a}:", t = n.teilenummer, a = wo));
            if let Some(r) = &n.rohlabel {
                z.push(format!("    {}", r.text()));
            }
            let mut zeile = |was: String, e: &Eintrag| {
                z.push(format!("    {was}: {}   [{}]", e.name, e.herkunft_text()));
                z.extend(e.andere_text().into_iter().map(|t| format!("      ⚠ {t}")));
            };
            for (k, e) in &n.kanaele {
                zeile(crate::tr!("Anpassung Kanal {a}", a = format!("{k:03}")), e);
            }
            for ((byte, bit), e) in &n.codierung {
                let wo = bit.map(|b| format!("{byte}.{b}")).unwrap_or_else(|| byte.to_string());
                zeile(crate::tr!("Codierung {a}", a = wo), e);
            }
            for ((b, f), e) in &n.felder {
                zeile(crate::tr!("Messwertblock {b}.{f}", b = format!("{b:03}"), f = f), e);
            }
        }
        if let Some(w) = &w {
            z.extend(w.dids.iter().map(|d| crate::tr!("  Messwert {a}: {b} {c}", a = format!("{:#06x}", d.did), b = d.name, c = d.einheit)));
            // Messwertfeld-Namen stehen oben (adressgebunden); hier der Rest der Referenz
            let asam_adresse = adresse.or(w.adresse);
            for d in &w.diagnose {
                let rest = super::diagnosedaten::DiagnoseReferenz { messwertfelder: Vec::new(), ..d.clone() };
                z.extend(rest.zeilen());
                // Textkatalog-Zuordnung (Task „Diagnosekataloge Steuergeräten zuordnen“):
                // eigene Textzeile je ASAM-Referenz, da `zeilen()` nur die reine
                // Referenz kennt (keine Datenbank). Ohne bekannte Adresse (mehrere
                // möglich, s. o.) wird nichts zugeordnet.
                if let Some(a) = asam_adresse {
                    for asam in &d.asam {
                        if let Some(zusatz) = self.asam_katalog_zuordnung(teilenummer, a, asam).ok().as_ref().and_then(super::asam_katalog::zusatztext) {
                            z.push(format!("    {zusatz}"));
                        }
                    }
                }
            }
            if let Some(c) = &w.service {
                z.push(crate::tr!("  Service-Rückstellung ({a} Kennung(en)):", a = c.werte.len()));
                z.extend(c.vorschau().into_iter().map(|v| format!("    {v}")));
            }
            z.extend(w.fehler.iter().map(|f| crate::tr!("  Fehler {a}: {b}", a = f.code, b = f.text)));
        }
        // schwächere Treffer (ohne Adresse sind alle Adressen oben schon getrennt gezeigt)
        let mut gezeigt: Vec<&Hinweis> = Vec::new();
        for h in namen.iter().flat_map(|n| &n.hinweise) {
            if (adresse.is_none() && h.grund == Grund::AndereAdresse) || gezeigt.contains(&h) {
                continue;
            }
            z.push(format!("  {}", h.text()));
            gezeigt.push(h);
        }
        Ok(z)
    }
}

impl Db {
    /// Diagnoseadresse eines Geräts, dessen Adresse das Programm nicht kennt
    /// (UDS nur mit CAN-ID, TP-2.0-Kanal ohne gelesene Verbauliste): die Adresse,
    /// an der genau diese Teilenummer in der Datenbank steht. Steht sie an
    /// mehreren (Kombi 17 und Wegfahrsperre 25), entscheidet der Name des Geräts
    /// (Datenbankname oder genormte Adressbezeichnung). Sonst `None` — nie raten.
    /// `kanal`: TP-2.0-Kanaladresse des Geräts. Steht die Teilenummer auch unter
    /// einer anderen Adresse, ist der Kanal selbst nicht gemeint (eigene Labels,
    /// die unter dem Kanal angelegt wurden).
    pub fn diagnoseadresse_zur_teilenummer(&self, teilenummer: &str, name: &str, kanal: Option<u16>) -> Result<Option<u16>> {
        let gesucht = norm(teilenummer);
        if gesucht.len() < 9 {
            return Ok(None);
        }
        let mut st = self.con.prepare("SELECT software_number, diagnostic_address, ecu_name FROM ecu WHERE software_number <> '' AND diagnostic_address IS NOT NULL")?;
        let treffer: Vec<(u16, String)> = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u16>(1)?, r.get::<_, Option<String>>(2)?.unwrap_or_default())))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .filter(|(t, ..)| norm(t) == gesucht)
            .map(|(_, a, n)| (a, n))
            .collect();
        let mut adressen: Vec<u16> = treffer.iter().map(|(a, _)| *a).collect();
        adressen.sort_unstable();
        adressen.dedup();
        if let Some(k) = kanal.filter(|_| adressen.len() > 1) {
            adressen.retain(|a| *a != k);
        }
        if let [a] = adressen.as_slice() {
            return Ok(Some(*a));
        }
        let passend: Vec<u16> = adressen
            .into_iter()
            .filter(|a| name_passt(name, crate::systems::name(*a)) || treffer.iter().any(|(x, n)| x == a && name_passt(name, n)))
            .collect();
        Ok(match passend.as_slice() {
            [a] => Some(*a),
            _ => None,
        })
    }
}

/// Beschreiben zwei Gerätenamen dasselbe Gerät? Ein bedeutungstragendes Wort
/// (ab 5 Buchstaben, nicht „Steuergerät“) des einen steckt im anderen.
fn name_passt(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let woerter = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 5 && !matches!(*w, "steuergerät" | "steuergeraet" | "elektronik")).map(str::to_string).collect()
    };
    woerter(&a).iter().any(|w| b.contains(w.as_str())) || woerter(&b).iter().any(|w| a.contains(w.as_str()))
}

/// Diagnoseadresse des TP-2.0-Kanals `kanal` für Abfragen, die eine Adresse
/// brauchen (Sollwerte, Fehlertexte, Regeln): wie bei den Anzeigenamen
/// ([`Db::diagnoseadressen_fuer`]); `None`, wenn sie nicht eindeutig ist.
pub fn tp20_diagnoseadresse(teilenummer: &str, kanal: u8, verbau: &[(u8, u8)]) -> Option<u16> {
    let p = super::standard_pfad();
    let v = if p.exists() {
        Db::nur_lesen(&p).and_then(|d| d.diagnoseadressen_fuer(teilenummer, Geraeteadresse::Tp20(kanal), verbau)).unwrap_or_default()
    } else {
        Geraeteadresse::Tp20(kanal).diagnoseadressen(verbau)
    };
    match v.as_slice() {
        [a] => Some(*a),
        _ => None,
    }
}

/// [`Db::diagnoseadresse_zur_teilenummer`] in der Nutzer-Datenbank (nur lesen).
pub fn diagnoseadresse_falls_vorhanden(teilenummer: &str, name: &str, kanal: Option<u16>) -> Option<u16> {
    let p = super::standard_pfad();
    if !p.exists() {
        return None;
    }
    Db::nur_lesen(&p).and_then(|d| d.diagnoseadresse_zur_teilenummer(teilenummer, name, kanal)).ok().flatten()
}

/// Anzeigenamen aus der Nutzer-Datenbank (nur lesen, eigene Verbindung — darf
/// auch aus Hintergrund-Arbeiten aufgerufen werden). Leer ohne Datenbank.
pub fn falls_vorhanden(teilenummer: &str, adresse: Geraeteadresse, verbau: &[(u8, u8)]) -> Anzeigenamen {
    falls_vorhanden_mit(teilenummer, adresse, verbau, None)
}

/// Wie [`falls_vorhanden`], mit vom Steuergerät gelesener Motorkennung (für die Rohlabels).
pub fn falls_vorhanden_mit(teilenummer: &str, adresse: Geraeteadresse, verbau: &[(u8, u8)], motor: Option<&str>) -> Anzeigenamen {
    let p = super::standard_pfad();
    if !p.exists() {
        return Anzeigenamen { teilenummer: norm(teilenummer), ..Default::default() };
    }
    Db::nur_lesen(&p).and_then(|d| d.anzeigenamen_mit(teilenummer, adresse, verbau, motor)).unwrap_or_default()
}

/// Kanalnamen für „Anpassungen vergleichen“ (siehe `gui/motor.rs`): die
/// gesicherte Anpassung kennt nur Teilenummer, Anfrage-CAN-ID und ggf. den
/// TP-2.0-Kanal — bei TP 2.0 ist das schon die Geräteadresse, bei UDS muss sie
/// erst über [`Db::diagnoseadresse_zur_can_id`] aufgelöst werden. Öffnet die
/// Fahrzeug-Datenbank kurzlebig; leer, wenn es sie nicht gibt oder keine
/// eindeutige Adresse gefunden wird.
pub fn anpassung_namen(teilenummer: &str, can_tx: u16, tp20: Option<u8>) -> Anzeigenamen {
    let p = super::standard_pfad();
    if !p.exists() {
        return Anzeigenamen::default();
    }
    let Ok(db) = Db::nur_lesen(&p) else { return Anzeigenamen::default() };
    let adresse = tp20.map(Geraeteadresse::Tp20).or_else(|| db.diagnoseadresse_zur_can_id(teilenummer, can_tx).ok().flatten().map(Geraeteadresse::Diagnose));
    adresse.and_then(|a| db.anzeigenamen_mit(teilenummer, a, &[], None).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::asam_katalog::AsamErgebnis;
    use crate::db::diagnosedaten::AsamZuordnung;
    use crate::db::paket::Datenpaket;
    use crate::db::QuellArt;

    /// Synthetisches Paket: ein Steuergerät mit Kanal 23, Codier-Bit 0.1 und Feld 002.1.
    fn paket(quelle: &str, adresse: u16, teil: &str, name: &str) -> Datenpaket {
        paket_mit(quelle, adresse, teil, name, &format!("{teil}.lbl"), "nur_lokal = true")
    }

    /// Wie [`paket`], mit belegter Labeldatei (leer: keine belegt) und eigenen Quellangaben.
    fn paket_mit(quelle: &str, adresse: u16, teil: &str, name: &str, labeldatei: &str, quellzeilen: &str) -> Datenpaket {
        let datei = format!(", labeldatei = \"{labeldatei}\"");
        Datenpaket::aus_text(
            &format!(
                "[quelle]\nname = \"{quelle}\"\n{quellzeilen}\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = {adresse}\nname = \"SG\"\nteilenummer = \"{teil}\"\n\
                 anpassung = [{{ kanal = 23, name = \"Kanal {name}\" }}]\ncodierung = [{{ byte = 0, bit = 1, name = \"Bit {name}\" }}]\n\
                 [hersteller.steuergeraet.diagnosereferenz]\nmesswertfelder = [{{ block = 2, feld = 1, name = \"Feld {name}\"{datei} }}]\n"
            ),
            false,
        )
        .unwrap()
    }

    fn feld(a: &Anzeigenamen) -> Option<&str> {
        a.felder.get(&(2, 1)).map(|e| e.name.as_str())
    }

    #[test]
    fn nur_bei_genauer_teilenummer_und_adresse() {
        let db = Db::im_speicher().unwrap();
        db.paket_importieren(&paket("Labels", 0x09, "4H0907063GH", "A"), QuellArt::User).unwrap();
        // exakter Treffer
        let a = db.anzeigenamen("4H0 907 063 GH 0010", Geraeteadresse::Diagnose(0x09), &[]).unwrap();
        assert_eq!((feld(&a), a.kanal(23), a.adresse), (Some("Feld A"), Some("Kanal A"), Some(0x09)));
        assert_eq!(a.codierung[&(0, Some(1))].name, "Bit A");
        assert_eq!(a.felder[&(2, 1)].herkunft_text(), "aus Labels (4H0907063GH.lbl)");
        assert!(a.hinweise.is_empty());
        // andere Adresse, obwohl die Teilenummer nur an einer Adresse steht: nichts automatisch
        let a = db.anzeigenamen("4H0907063GH", Geraeteadresse::Diagnose(0x46), &[]).unwrap();
        assert!(a.ist_leer() && a.adresse.is_none(), "{a:?}");
        assert_eq!(a.hinweise.len(), 1);
        assert_eq!((a.hinweise[0].grund, a.hinweise[0].adresse, a.hinweise[0].anzahl), (Grund::AndereAdresse, Some(0x09), 3));
        assert!(a.hinweise[0].text().contains("an Adresse 09"), "{}", a.hinweise[0].text());
        // abweichender Index / fehlender Index: nur Hinweis
        let a = db.anzeigenamen("4H0907063GJ", Geraeteadresse::Diagnose(0x09), &[]).unwrap();
        assert!(a.ist_leer());
        assert_eq!(a.hinweise[0].grund, Grund::Grundnummer);
        let a = db.anzeigenamen("4H0907063", Geraeteadresse::Diagnose(0x09), &[]).unwrap();
        assert!(a.ist_leer());
        assert_eq!(a.hinweise[0].grund, Grund::Index);
        // Teileansicht: an 46 keine Namen, aber der Hinweis auf 09
        let z = db.teileansicht("4H0907063GH", Some(0x46)).unwrap().join("\n");
        assert!(z.contains("Keine Namen für Adresse 46") && z.contains("an Adresse 09") && !z.contains("Feld A"), "{z}");
        let z = db.teileansicht("4H0907063GH", Some(0x09)).unwrap().join("\n");
        assert!(z.contains("Messwertblock 002.1: Feld A   [aus Labels (4H0907063GH.lbl)]"), "{z}");
        // der bisherige Teile-Lookup bleibt für andere Abnehmer, wie er war
        assert!(db.wissen_zur_teilenummer_an("4H0907063GH", Some(0x46)).unwrap().is_some_and(|w| w.kanal(23).is_some()));
    }

    /// Diagnosedaten-Zuordnung (Task „Diagnosekataloge Steuergeräten
    /// zuordnen“): `teileansicht` (CLI `db teil`) zeigt zur ASAM-Referenz den
    /// Textkatalog-Treffer — eindeutig mit Quelle/Sammlung/Datensatz-ID,
    /// mehrdeutig nur die Kandidatenzahl.
    #[test]
    fn teileansicht_zeigt_asam_katalog_zuordnung() {
        let db = Db::im_speicher().unwrap();
        let p = Datenpaket::aus_text(
            "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 1\nname = \"Motor\"\nteilenummer = \"1K0907530AA\"\n[hersteller.steuergeraet.diagnosereferenz]\nasam = [{ name = \"DEMO_Motor\", version = \"30.0.0\", rod = \"DEMO_Motor.rod\" }]\n",
            false,
        )
        .unwrap();
        db.paket_importieren(&p, QuellArt::User).unwrap();
        let eintrag = |quelle: &str, sammlung: &str, kennung: &str, id: &str| {
            let source_id = db.quelle_anlegen(QuellArt::Community, quelle, "1", "frei", "Test").unwrap();
            db.con
                .execute(
                    "INSERT INTO asam_katalog_eintrag (source_id, sammlung, dateiname, asam_kennung, datensatz_id, vorhanden, offen)
                     VALUES (?1, ?2, 'DEMO_Motor.rod', ?3, ?4, '', '')",
                    rusqlite::params![source_id, sammlung, kennung, id],
                )
                .unwrap();
        };
        eintrag("Testkatalog", "30.0.0", "DEMO_Motor", "123456");

        let z = db.teileansicht("1K0907530AA", Some(0x01)).unwrap().join("\n");
        assert!(z.contains("ASAM DEMO_Motor 30.0.0 · DEMO_Motor.rod"), "{z}");
        assert!(z.contains("Testkatalog") && z.contains("30.0.0") && z.contains("123456"), "{z}");
        // GUI/CLI-Parität: derselbe Resolver, direkt aufgerufen, liefert denselben Treffer
        let z2 = AsamZuordnung { name: "DEMO_Motor".into(), version: "30.0.0".into(), rod: "DEMO_Motor.rod".into() };
        match db.asam_katalog_zuordnung("1K0907530AA", 0x01, &z2).unwrap().ergebnis {
            AsamErgebnis::Eindeutig(k) => assert!(z.contains(&k.quelle) && z.contains(&k.datensatz_id)),
            other => panic!("erwartet Eindeutig, war {other:?}"),
        }

        // ein zweiter, ebenso passender Katalogeintrag macht es mehrdeutig
        eintrag("Anderer Katalog", "30.0.0", "DEMO_Motor", "999999");
        let z = db.teileansicht("1K0907530AA", Some(0x01)).unwrap().join("\n");
        assert!(z.contains("2 Kandidaten im Textkatalog"), "{z}");
    }

    #[test]
    fn gleiche_teilenummer_an_zwei_adressen_getrennt() {
        let db = Db::im_speicher().unwrap();
        db.paket_importieren(&paket("Kombi", 0x17, "5K0920860F", "Kombi"), QuellArt::User).unwrap();
        db.paket_importieren(&paket("WFS", 0x25, "5K0920860F", "WFS"), QuellArt::User).unwrap();
        let k = db.anzeigenamen("5K0920860F", Geraeteadresse::Diagnose(0x17), &[]).unwrap();
        let w = db.anzeigenamen("5K0920860F", Geraeteadresse::Diagnose(0x25), &[]).unwrap();
        assert_eq!((feld(&k), feld(&w)), (Some("Feld Kombi"), Some("Feld WFS")));
        assert!(!k.felder[&(2, 1)].widerspruch(), "die andere Adresse ist kein Widerspruch");
        assert_eq!(k.hinweise.iter().map(|h| (h.grund, h.adresse)).collect::<Vec<_>>(), [(Grund::AndereAdresse, Some(0x25))]);
        let je = db.anzeigenamen_je_adresse("5K0920860F").unwrap();
        let z = db.teileansicht("5K0920860F", None).unwrap().join("\n");
        assert!(z.contains("Namen für 5K0920860F an Adresse 17:") && z.contains("Namen für 5K0920860F an Adresse 25:"), "{z}");
        assert!(!z.contains("Hinweis"), "ohne Adresse sind beide schon getrennt gezeigt: {z}");
        assert_eq!(je.iter().map(|a| (a.adresse, feld(a))).collect::<Vec<_>>(), [(Some(0x17), Some("Feld Kombi")), (Some(0x25), Some("Feld WFS"))]);
        // TP-2.0-Kanal, der laut Verbauliste zu beiden Adressen passen könnte: uneindeutig → nichts
        let u = db.anzeigenamen("5K0920860F", Geraeteadresse::Tp20(0x07), &[(0x07, 0x17), (0x07, 0x25)]).unwrap();
        assert!(u.ist_leer() && u.adresse.is_none());
        assert!(u.hinweise.iter().all(|h| h.grund == Grund::Uneindeutig) && u.hinweise.len() == 2, "{:?}", u.hinweise);
    }

    /// Paket mit einem benannten Steuergerät und einem Codier-Bit.
    fn paket_sg(quelle: &str, adresse: u16, teil: &str, sg: &str) -> Datenpaket {
        Datenpaket::aus_text(
            &format!(
                "[quelle]\nname = \"{quelle}\"\nnur_lokal = true\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = {adresse}\nname = \"{sg}\"\nteilenummer = \"{teil}\"\n\
                 codierung = [{{ byte = 0, bit = 1, name = \"Bit {sg}\" }}]\n"
            ),
            false,
        )
        .unwrap()
    }

    /// Adresse unbekannt (UDS nur mit CAN-ID, TP-2.0-Kanal ohne Verbauliste):
    /// die Adresse, an der die Teilenummer steht; bei mehreren entscheidet der Name.
    #[test]
    fn diagnoseadresse_aus_teilenummer_und_name() {
        let db = Db::im_speicher().unwrap();
        db.paket_importieren(&paket_sg("A", 0x08, "5K0907044BD", "Klima-/Heizungsel."), QuellArt::User).unwrap();
        db.paket_importieren(&paket_sg("B", 0x17, "5K0920860F", "Schalttafeleinsatz"), QuellArt::User).unwrap();
        db.paket_importieren(&paket_sg("C", 0x25, "5K0920860F", "Wegfahrsperre"), QuellArt::User).unwrap();
        db.paket_importieren(&paket_sg("D", 0x10, "1K9919475", "Einparkhilfe 2"), QuellArt::User).unwrap();
        // eindeutig: Teilenummer steht nur an einer Adresse (Index und Schreibweise egal)
        assert_eq!(db.diagnoseadresse_zur_teilenummer("5K0 907 044 BD 0608", "Klimaanlage", None).unwrap(), Some(0x08));
        assert_eq!(db.diagnoseadresse_zur_teilenummer("1K9919475  0001", "Einparkhilfe", None).unwrap(), Some(0x10));
        // zwei Adressen: der Name entscheidet (Datenbankname oder genormte Adressbezeichnung)
        assert_eq!(db.diagnoseadresse_zur_teilenummer("5K0920860F", "Wegfahrsperre", None).unwrap(), Some(0x25));
        assert_eq!(db.diagnoseadresse_zur_teilenummer("5K0920860F", "Kombiinstrument", None).unwrap(), Some(0x17));
        // ohne passenden Namen: nicht raten
        assert_eq!(db.diagnoseadresse_zur_teilenummer("5K0920860F", "", None).unwrap(), None);
        assert_eq!(db.diagnoseadresse_zur_teilenummer("5K0920860F", "Steuergerät", None).unwrap(), None);
        // unbekannte oder nur ähnliche Teilenummer: nichts
        assert_eq!(db.diagnoseadresse_zur_teilenummer("5K0907044BE", "Klimaanlage", None).unwrap(), None);
        assert_eq!(db.diagnoseadresse_zur_teilenummer("", "Klimaanlage", None).unwrap(), None);
        // TP 2.0: eigene Labels unter der Kanaladresse (0x1D) neben der Diagnoseadresse 0x10 —
        // die Kanaladresse selbst ist dann nicht gemeint
        db.paket_importieren(&paket_sg("E", 0x1D, "1K9919475  0001", "Einparkhilfe"), QuellArt::User).unwrap();
        assert_eq!(db.diagnoseadresse_zur_teilenummer("1K9919475", "Einparkhilfe", Some(0x1D)).unwrap(), Some(0x10));
        assert_eq!(db.diagnoseadresse_zur_teilenummer("1K9919475", "Einparkhilfe", None).unwrap(), None, "ohne Kanal: zwei passende Adressen");
        // steht sie nur unter der Kanaladresse, bleibt es diese
        db.paket_importieren(&paket_sg("F", 0x01, "03C906016", "Motorsteuergerät"), QuellArt::User).unwrap();
        assert_eq!(db.diagnoseadresse_zur_teilenummer("03C906016", "Motor", Some(0x01)).unwrap(), Some(0x01));
        // die gefundene Adresse liefert dann die Namen
        let a = db.anzeigenamen("1K9919475", Geraeteadresse::Diagnose(0x10), &[]).unwrap();
        assert_eq!(a.codierung[&(0, Some(1))].name, "Bit Einparkhilfe 2");
    }

    /// TP-2.0-Kanal ohne Verbauliste und ohne belegte Umsetzung: Namen von der
    /// Adresse, an der die Teilenummer steht (Tür Fahrer: Kanal 22, Adresse 42) —
    /// auch wenn eigene Labels schon unter dem Kanal stehen. Mehrdeutig: nichts.
    #[test]
    fn tp20_kanal_ueber_teilenummer() {
        let db = Db::im_speicher().unwrap();
        db.paket_importieren(&paket("Tuer", 0x42, "1K0959701AE", "Tür"), QuellArt::User).unwrap();
        db.paket_importieren(&paket_sg("Eigen", 0x22, "1K0959701AE  1519", "Tür Fahrer"), QuellArt::User).unwrap();
        let a = db.anzeigenamen("1K0959701AE", Geraeteadresse::Tp20(0x22), &[]).unwrap();
        assert_eq!((a.adresse, feld(&a), a.kanal(23)), (Some(0x42), Some("Feld Tür"), Some("Kanal Tür")));
        // die Verbauliste des Autos geht weiter vor
        assert!(db.anzeigenamen("1K0959701AE", Geraeteadresse::Tp20(0x22), &[(0x22, 0x52)]).unwrap().ist_leer());
        // nur unter dem Kanal bekannt (Motor 01 = 01): bleibt so
        db.paket_importieren(&paket("Motor", 0x01, "03C906016", "Motor"), QuellArt::User).unwrap();
        assert_eq!(feld(&db.anzeigenamen("03C906016", Geraeteadresse::Tp20(0x01), &[]).unwrap()), Some("Feld Motor"));
        // an zwei anderen Adressen: nicht raten
        db.paket_importieren(&paket("K", 0x17, "5K0920860F", "Kombi"), QuellArt::User).unwrap();
        db.paket_importieren(&paket("W", 0x25, "5K0920860F", "WFS"), QuellArt::User).unwrap();
        assert!(db.anzeigenamen("5K0920860F", Geraeteadresse::Tp20(0x07), &[]).unwrap().ist_leer());
    }

    #[test]
    fn belegte_tp20_umsetzungen() {
        let db = Db::im_speicher().unwrap();
        db.paket_importieren(&paket("GW", 0x19, "1K0907530AA", "Gateway"), QuellArt::User).unwrap();
        db.paket_importieren(&paket("BN", 0x09, "5K0937086", "Bordnetz"), QuellArt::User).unwrap();
        // Gateway: Diagnoseadresse 0x19, TP-2.0-Kanal 0x1F
        assert_eq!(feld(&db.anzeigenamen("1K0907530AA", Geraeteadresse::Tp20(0x1F), &[]).unwrap()), Some("Feld Gateway"));
        assert_eq!(feld(&db.anzeigenamen("1K0907530AA", Geraeteadresse::Diagnose(0x19), &[]).unwrap()), Some("Feld Gateway"));
        assert!(db.anzeigenamen("1K0907530AA", Geraeteadresse::Diagnose(0x1F), &[]).unwrap().ist_leer(), "0x1F ist keine Diagnoseadresse des Gateways");
        // Bordnetz (Golf-6-Demo): Diagnoseadresse 0x09, TP-2.0-Kanal 0x20
        assert_eq!(db.anzeigenamen("5K0 937 086", Geraeteadresse::Tp20(0x20), &[]).unwrap().kanal(23), Some("Kanal Bordnetz"));
        // Verbauliste des Autos geht vor der Tabelle
        assert!(db.anzeigenamen("5K0937086", Geraeteadresse::Tp20(0x20), &[(0x20, 0x46)]).unwrap().ist_leer());
        assert_eq!(Geraeteadresse::Tp20(0x01).diagnoseadressen(&[]), [0x01]);
    }

    /// Priorität 2: zwei Quellen mit verschiedenen Namen desselben Felds.
    #[test]
    fn prioritaet_je_feld_und_widersprueche() {
        let db = Db::im_speicher().unwrap();
        // älterer Eintrag (wie „Logsammlung“), danach Paketversion 2
        db.paket_importieren(&paket("Logsammlung", 0x01, "03C906016", "alt"), QuellArt::User).unwrap();
        db.paket_importieren(&paket("Labelsammlung 1.0", 0x01, "03C906016", "neu"), QuellArt::User).unwrap();
        let a = db.anzeigenamen("03C906016", Geraeteadresse::Tp20(0x01), &[]).unwrap();
        let e = &a.felder[&(2, 1)];
        assert_eq!((e.name.as_str(), e.quelle.as_str()), ("Feld neu", "Labelsammlung 1.0"), "zuletzt übernommene Quelle gewinnt");
        assert_eq!(e.andere_text(), ["anders in Logsammlung: Feld alt"]);
        assert_eq!(a.widersprueche(), 3);
        // bevorzugte Quelle gewinnt, auch wenn sie älter ist
        let alt = db.quellen().unwrap().into_iter().find(|q| q.name == "Logsammlung").unwrap();
        db.bevorzugte_quelle_setzen(Some(&alt)).unwrap();
        assert_eq!(feld(&db.anzeigenamen("03C906016", Geraeteadresse::Tp20(0x01), &[]).unwrap()), Some("Feld alt"));
        // … und bleibt es nach einem Neuimport der anderen Quelle
        db.paket_importieren(&paket("Labelsammlung 1.0", 0x01, "03C906016", "neu"), QuellArt::User).unwrap();
        assert_eq!(feld(&db.anzeigenamen("03C906016", Geraeteadresse::Tp20(0x01), &[]).unwrap()), Some("Feld alt"));
        db.bevorzugte_quelle_setzen(None).unwrap();
        assert_eq!(feld(&db.anzeigenamen("03C906016", Geraeteadresse::Tp20(0x01), &[]).unwrap()), Some("Feld neu"));
        // Eigene Labels (von Hand) gehen allen Quellen vor
        let lf = crate::labels::LabelFile::parse("[ecu]\naddress = 0x01\nname = \"Motor\"\npart = \"03C906016\"\n[[adaptation]]\nchannel = 23\nname = \"Mein Kanal\"\n").unwrap();
        db.label_speichern(None, &lf).unwrap();
        let a = db.anzeigenamen("03C906016", Geraeteadresse::Tp20(0x01), &[]).unwrap();
        assert_eq!(a.kanaele[&23].name, "Mein Kanal");
        assert_eq!(a.kanaele[&23].andere.len(), 2, "beide Quellen bleiben als Widerspruch sichtbar");
        // gleichlautende Belege sind ein Name
        db.paket_importieren(&paket("Dritte", 0x01, "03C906016", "neu"), QuellArt::User).unwrap();
        let e = &db.anzeigenamen("03C906016", Geraeteadresse::Tp20(0x01), &[]).unwrap().felder[&(2, 1)];
        assert_eq!(e.name, "Feld neu");
        assert_eq!(e.andere.len(), 1, "„Feld neu“ aus zwei Quellen zählt einmal: {:?}", e.andere);
    }

    // ---- Rohlabels (synthetischer Katalog, temporäre Datenbank) ----

    use crate::db::rohlabels::Weg;
    use crate::db::textkatalog::{KatalogQuelle, QuellDatei, Textkatalog};

    fn katalog(name: &str, dateien: &[(&str, &[&str])]) -> Textkatalog {
        Textkatalog {
            quelle: KatalogQuelle { name: name.into(), version: "1".into(), ..Default::default() },
            quelle_datei: dateien.iter().map(|(d, z)| QuellDatei { datei: d.to_string(), kategorie: "Labeltext".into(), zeilen: z.iter().map(|s| s.to_string()).collect() }).collect(),
            ..Default::default()
        }
    }

    /// Datenbank als Datei (wie im Programm: der Rohlabel-Index wird zwischengespeichert).
    fn datei_db(name: &str) -> (Db, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("ecuwb-an-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (Db::oeffnen(&dir.join("t.sqlite")).unwrap(), dir)
    }

    const ROH: &[&str] = &["002,0,Synthetische Gruppe", "002,1,Roh Feld 1", "002,2,Roh Feld 2", "A023,0,Roh Kanal 23", "A024,0,Roh Kanal 24", "LC,00,1,Roh Bit 1", "LC,00,2,Roh Bit 2"];

    fn name<K: Ord>(m: &BTreeMap<K, Eintrag>, k: K) -> Option<&str> {
        m.get(&k).map(|e| e.name.as_str())
    }

    fn verwendet(a: &Anzeigenamen) -> Option<(&str, Weg, usize)> {
        match &a.rohlabel {
            Some(Rohstand::Verwendet { pfad, weg, ergaenzt, .. }) => Some((pfad.as_str(), *weg, *ergaenzt)),
            _ => None,
        }
    }

    #[test]
    fn rohlabels_ergaenzen_nur_fehlende_namen() {
        let (db, dir) = datei_db("prio");
        db.textkatalog_importieren(&katalog(
            "Syn-Katalog",
            &[
                ("Labels/9Z9-937-08x-09.clb", ROH),
                ("Labels/9Z9-937-087.clb", &["002,2,Falsche Datei"]),
                ("Labels/DRV/9Z9-937-087.clb", &["002,2,Belegte Datei"]),
            ],
        ))
        .unwrap();
        // unbeschriftetes Gerät, genaue Zuordnung: Feld, Kanal und Codier-Bit aus dem Rohlabel
        let a = db.anzeigenamen("9Z9 937 085 E", Geraeteadresse::Diagnose(0x09), &[]).unwrap();
        assert_eq!((name(&a.felder, (2, 1)), name(&a.kanaele, 23), name(&a.codierung, (0, Some(1)))), (Some("Roh Feld 1"), Some("Roh Kanal 23"), Some("Roh Bit 1")));
        assert_eq!(verwendet(&a), Some(("Labels/9Z9-937-08x-09.clb", Weg::Dateiname, 6)));
        assert_eq!(a.adresse, Some(0x09));
        assert!(!a.felder.contains_key(&(2, 0)), "Blocküberschrift ist kein Feldname");
        assert_eq!(a.felder[&(2, 1)].herkunft_text(), "aus Syn-Katalog (Rohlabel Labels/9Z9-937-08x-09.clb)");
        assert!(a.rohlabel.as_ref().unwrap().text().contains("6 fehlende Namen ergänzt"));
        // belegte TP-2.0-Umsetzung 0x20 → 0x09 passt, eine andere Adresse nicht
        assert_eq!(verwendet(&db.anzeigenamen("9Z9937085E", Geraeteadresse::Tp20(0x20), &[]).unwrap()).map(|v| v.2), Some(6));
        let b = db.anzeigenamen("9Z9937085E", Geraeteadresse::Diagnose(0x46), &[]).unwrap();
        assert!(b.ist_leer() && b.rohlabel.is_none(), "{b:?}");
        let z = db.teileansicht("9Z9937085E", Some(0x09)).unwrap().join("\n");
        assert!(z.contains("Rohlabel Labels/9Z9-937-08x-09.clb (nach Dateiname"), "{z}");

        // strukturierte Daten gehen vor, das Rohlabel füllt nur Lücken
        db.paket_importieren(&paket_mit("Struktur", 0x09, "9Z9937085E", "A", "", "nur_lokal = true"), QuellArt::User).unwrap();
        let a = db.anzeigenamen("9Z9937085E", Geraeteadresse::Diagnose(0x09), &[]).unwrap();
        assert_eq!((name(&a.felder, (2, 1)), name(&a.felder, (2, 2))), (Some("Feld A"), Some("Roh Feld 2")));
        assert_eq!((name(&a.kanaele, 23), name(&a.kanaele, 24)), (Some("Kanal A"), Some("Roh Kanal 24")));
        assert_eq!((name(&a.codierung, (0, Some(1))), name(&a.codierung, (0, Some(2)))), (Some("Bit A"), Some("Roh Bit 2")));
        assert!(a.felder[&(2, 1)].andere.is_empty(), "ein Rohlabel ist kein Widerspruch zu strukturierten Daten");
        assert_eq!(verwendet(&a).map(|v| v.2), Some(3));
        // eigene Labels gehen auch vor
        let lf = crate::labels::LabelFile::parse("[ecu]\naddress = 0x09\nname = \"BCM\"\npart = \"9Z9937085E\"\n[[adaptation]]\nchannel = 24\nname = \"Mein Kanal\"\n").unwrap();
        db.label_speichern(None, &lf).unwrap();
        let a = db.anzeigenamen("9Z9937085E", Geraeteadresse::Diagnose(0x09), &[]).unwrap();
        assert_eq!((name(&a.kanaele, 24), verwendet(&a).map(|v| v.2)), (Some("Mein Kanal"), Some(2)));

        // belegte Zuordnung (Diagnosebericht) vor gleichnamiger Datei an anderem Ort
        db.paket_importieren(&paket_mit("Bericht", 0x09, "9Z9937087", "B", "DRV/9Z9-937-087.clb", "nur_lokal = true"), QuellArt::User).unwrap();
        let a = db.anzeigenamen("9Z9937087", Geraeteadresse::Diagnose(0x09), &[]).unwrap();
        assert_eq!((name(&a.felder, (2, 1)), name(&a.felder, (2, 2))), (Some("Feld B"), Some("Belegte Datei")));
        assert_eq!(verwendet(&a), Some(("Labels/DRV/9Z9-937-087.clb", Weg::Diagnosebericht, 1)));
        // ohne Beleg: zwei gleichnamige Dateien mit verschiedenem Inhalt → keine Namen, ein Hinweis
        let a = db.anzeigenamen("9Z9937087", Geraeteadresse::Diagnose(0x46), &[]).unwrap();
        assert!(a.ist_leer() && matches!(a.rohlabel, Some(Rohstand::Offen(_))), "{a:?}");
        // andere Abnehmer behalten ihre Trefferlogik: der Teile-Lookup kennt keine Rohlabels
        assert!(db.wissen_zur_teilenummer_an("9Z9937085E", Some(0x09)).unwrap().is_some_and(|w| w.kanal(24).is_some_and(|n| !n.starts_with("Roh"))));
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn geraetewechsel_und_katalogersetzung_in_einer_sitzung() {
        let (db, dir) = datei_db("wechsel");
        let dateien = |x: &'static str| -> Vec<(&'static str, Vec<String>)> {
            vec![("Labels/9Z9-937-08x-09.clb", vec![format!("002,1,Feld {x}")]), ("Labels/9Z9-907-111.lbl", vec![format!("002,1,Gerät 2 {x}")])]
        };
        let laden = |x: &'static str| {
            let d = dateien(x);
            let v: Vec<(&str, Vec<&str>)> = d.iter().map(|(p, z)| (*p, z.iter().map(String::as_str).collect())).collect();
            let r: Vec<(&str, &[&str])> = v.iter().map(|(p, z)| (*p, z.as_slice())).collect();
            db.textkatalog_importieren(&katalog("Syn-Katalog", &r)).unwrap()
        };
        let feld = |teil: &str, adr: u16| db.anzeigenamen(teil, Geraeteadresse::Diagnose(adr), &[]).unwrap().felder.get(&(2, 1)).map(|e| e.name.clone());
        let e1 = laden("A");
        // Gerätewechsel: jedes Gerät bekommt seine Datei, nichts bleibt hängen
        assert_eq!(feld("9Z9937085E", 0x09).as_deref(), Some("Feld A"));
        assert_eq!(feld("9Z9907111", 0x01).as_deref(), Some("Gerät 2 A"));
        assert_eq!(feld("9Z9937085E", 0x46), None);
        assert_eq!(feld("9Z9937085E", 0x09).as_deref(), Some("Feld A"));
        // Anzeige (Messwert-Texte): anderes Gerät an derselben Adresse → Hinweis weg
        let mut t = crate::messwerttexte::Texte::default();
        t.namen_setzen(0x20, &db.anzeigenamen("9Z9937085E", Geraeteadresse::Tp20(0x20), &[]).unwrap(), None);
        assert!(t.rohlabel(0x20).is_some_and(|s| s.contains("9Z9-937-08x-09")) && t.db_name(0x20, 2, 1) == Some("Feld A"));
        t.namen_setzen(0x20, &db.anzeigenamen("9Z9999999", Geraeteadresse::Tp20(0x20), &[]).unwrap(), None);
        assert_eq!((t.rohlabel(0x20), t.db_name(0x20, 2, 1)), (None, None));
        // Katalog durch einen gleich großen ersetzen (gleiche Nummern, gleiche Sekunde): neuer Inhalt sofort
        let e2 = laden("B");
        assert_eq!((e1.quelle_id, e1.katalog_labelzeilen), (e2.quelle_id, e2.katalog_labelzeilen), "Quellnummer wird wieder vergeben");
        assert_eq!(feld("9Z9937085E", 0x09).as_deref(), Some("Feld B"));
        assert_eq!(feld("9Z9907111", 0x01).as_deref(), Some("Gerät 2 B"));
        // Katalog entfernt: keine Namen und kein Hinweis mehr
        assert!(db.quelle_entfernen(e2.quelle_id).unwrap());
        let a = db.anzeigenamen("9Z9937085E", Geraeteadresse::Diagnose(0x09), &[]).unwrap();
        assert!(a.ist_leer() && a.rohlabel.is_none(), "{a:?}");
        // und nichts davon steht dauerhaft in der Datenbank
        let n: i64 = db.con.query_row("SELECT (SELECT count(*) FROM measurement) + (SELECT count(*) FROM adaptation) + (SELECT count(*) FROM coding_item)", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rohlabels_nicht_in_export_und_schnittstelle() {
        let db = Db::im_speicher().unwrap();
        db.textkatalog_importieren(&katalog("Syn-Katalog", &[("Labels/9Z9-937-08x-09.clb", ROH)])).unwrap();
        db.paket_importieren(&paket_mit("Offen", 0x09, "9Z9937085E", "A", "", "lizenz = \"CC0-1.0\""), QuellArt::Community).unwrap();
        assert_eq!(verwendet(&db.anzeigenamen("9Z9937085E", Geraeteadresse::Diagnose(0x09), &[]).unwrap()).map(|v| v.2), Some(3));
        let (p, _) = db.paket_exportieren("Export", "CC0-1.0").unwrap();
        let text = toml::to_string(&p).unwrap();
        assert!(text.contains("Feld A") && !text.contains("Roh ") && !text.contains("Syn-Katalog"), "{text}");
        let ecu: i64 = db.con.query_row("SELECT id FROM ecu", [], |r| r.get(0)).unwrap();
        let hersteller: i64 = db.con.query_row("SELECT manufacturer_id FROM ecu", [], |r| r.get(0)).unwrap();
        for pfad in ["/api/v1/status".to_string(), "/api/v1/quellen".into(), "/api/v1/hersteller".into(), format!("/api/v1/hersteller/{hersteller}/steuergeraete"), format!("/api/v1/steuergeraete/{ecu}")] {
            let (code, v) = crate::db::api::antworten(&db, "GET", &pfad);
            let t = v.to_string();
            assert!(code == 200 && !t.contains("Roh ") && !t.contains("Syn-Katalog"), "{pfad}: {t}");
        }
        let (_, v) = crate::db::api::antworten(&db, "GET", &format!("/api/v1/steuergeraete/{ecu}"));
        assert!(v.to_string().contains("Kanal A"), "{v}");
    }

    #[test]
    fn diagnoseadresse_zur_can_id_eindeutig_mehrdeutig_kein_treffer() {
        let db = Db::im_speicher().unwrap();
        let p = Datenpaket::aus_text(
            "[quelle]\nname = \"Test\"\n[[hersteller]]\nname = \"Volkswagen\"\n\
             [[hersteller.steuergeraet]]\nadresse = 1\nname = \"SG1\"\nteilenummer = \"DEMO_TEIL\"\ntx = 1792\n\
             [[hersteller.steuergeraet]]\nadresse = 2\nname = \"SG2\"\nteilenummer = \"DEMO_TEIL\"\ntx = 1808\n\
             [[hersteller.steuergeraet]]\nadresse = 4\nname = \"SG1b\"\nteilenummer = \"DEMO_TEIL\"\ntx = 1792\n\
             [[hersteller.steuergeraet]]\nadresse = 5\nname = \"SG-Anders\"\nteilenummer = \"DEMO_ANDERE\"\ntx = 1808\n",
            false,
        )
        .unwrap();
        db.paket_importieren(&p, QuellArt::User).unwrap();
        // mehrdeutig: dieselbe Teilenummer + dieselbe CAN-ID an zwei Adressen (1 und 4)
        assert_eq!(db.diagnoseadresse_zur_can_id("DEMO_TEIL", 1792).unwrap(), None);
        // eindeutig: andere CAN-ID derselben Teilenummer passt nur zu SG2 — nicht verwechselt
        // mit SG-Anders, das dieselbe CAN-ID, aber eine andere Teilenummer hat (Adresse 5)
        assert_eq!(db.diagnoseadresse_zur_can_id("DEMO_TEIL", 1808).unwrap(), Some(2));
        assert_eq!(db.diagnoseadresse_zur_can_id("DEMO_ANDERE", 1808).unwrap(), Some(5));
        // kein Treffer: CAN-ID kommt gar nicht vor
        assert_eq!(db.diagnoseadresse_zur_can_id("DEMO_TEIL", 9999).unwrap(), None);
    }

    #[test]
    fn anpassung_namen_ohne_datenbank_leer_statt_absturz() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("vag-anp-namen-ohne-db-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("VAG_DATA_DIR", &dir);
        // kein `fahrzeugdaten.sqlite` in `dir` angelegt: muss leer zurückkommen, nicht abstürzen
        let n = anpassung_namen("DEMO_TEIL", 0x7E0, None);
        assert_eq!(n, Anzeigenamen::default());
        let n_tp20 = anpassung_namen("DEMO_TEIL", 0x7E0, Some(0x20));
        assert_eq!(n_tp20, Anzeigenamen::default());
        std::env::remove_var("VAG_DATA_DIR");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
