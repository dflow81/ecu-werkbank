//! Eigene Texte zu Messwertblöcken (TP 2.0 / KWP): Name des Blocks und jedes
//! Felds, einmal eingetragen und danach in GUI, Terminal, Testlauf und
//! Kurven genutzt (Fahrzeug-Datenbank, Bereich „messwert“; früher `messwerttexte.toml`).
//!
//! Ohne eigenen Text zeigt ECUWerkbank eine Art aus der Umrechnungsformel
//! (Drehzahl, Temperatur, Spannung …). Die sagt nur, *was für ein* Wert es
//! ist, nicht welcher — darum steht sie mit „~“ davor.

use crate::kwp::BlockValue;
use crate::tr;
use anyhow::Result;
use std::collections::BTreeMap;

/// Schlüssel: „01-001“ für den Block, „01-001-3“ für Feld 3 (Adresse hex, Block dezimal).
pub fn schluessel(adresse: u8, block: u8, feld: Option<u8>) -> String {
    match feld {
        Some(f) => format!("{adresse:02X}-{block:03}-{f}"),
        None => format!("{adresse:02X}-{block:03}"),
    }
}

/// Alle eigenen Texte.
pub fn alle() -> BTreeMap<String, String> {
    crate::db::eigen::alle("messwert")
}

/// Text setzen (`feld` None = Name des Blocks); leerer Text löscht.
pub fn setzen(adresse: u8, block: u8, feld: Option<u8>, text: &str) -> Result<()> {
    crate::db::eigen::setzen("messwert", &[(schluessel(adresse, block, feld), text.to_string())])
}

/// Mehrere Texte auf einmal (Schlüssel wie [`schluessel`]); leerer Text löscht.
pub fn mehrere_setzen(liste: &[(String, String)]) -> Result<()> {
    crate::db::eigen::setzen("messwert", liste)
}

/// Art des Werts aus der Umrechnungsformel (nur grob).
pub fn art(formel: u8) -> Option<&'static str> {
    Some(match formel {
        0x01 => crate::trs!("Drehzahl"),
        0x02 | 0x17 | 0x21 => crate::trs!("Anteil"),
        0x03 => crate::trs!("Winkel"),
        0x05 => crate::trs!("Temperatur"),
        0x06 | 0x15 => crate::trs!("Spannung"),
        0x07 => crate::trs!("Geschwindigkeit"),
        0x0F | 0x16 => crate::trs!("Zeit"),
        0x10 => crate::trs!("Bits"),
        0x12 => crate::trs!("Druck"),
        0x14 => crate::trs!("Abweichung"),
        0x1B => crate::trs!("Zündwinkel"),
        0x22 => crate::trs!("Leistung"),
        0x23 => crate::trs!("Verbrauch"),
        0x24 => crate::trs!("Kilometerstand"),
        0x04 => crate::trs!("Zündwinkel"),
        0x11 => crate::trs!("Text"),
        0x18 => crate::trs!("Strom"),
        0x19 => crate::trs!("Luftmasse"),
        0x1A => crate::trs!("Temperatur"),
        0x27 | 0x31 | 0x33 => crate::trs!("Menge je Hub"),
        0x37 => crate::trs!("Zeit"),
        0x5E | 0x34 => crate::trs!("Drehmoment"),
        0x1F => crate::trs!("Lambda"),
        0x51 => crate::trs!("Winkel"),
        0x3C => crate::trs!("Zeit"),
        0x41 => crate::trs!("Weg"),
        0x42 => crate::trs!("Spannung"),
        0x60 => crate::trs!("Druck"),
        0x5F => crate::trs!("Text"),
        _ => return None,
    })
}

/// Sollbereich eines Felds aus der Fahrzeug-Datenbank (Diagnose-Referenz).
#[derive(Debug, Clone, PartialEq)]
pub struct DbSoll {
    pub bereich: crate::limits::Range,
    pub einheit: String,
    /// z. B. „Leerlauf“, „Warm“ — leer, wenn immer gültig
    pub bedingung: String,
}

impl DbSoll {
    /// Wert prüfen: im Bereich → Gut; außerhalb → Warnung, aber nur wenn der
    /// Sollwert immer gilt. Mit Bedingung („Leerlauf“, „Warm“) kann ECUWerkbank
    /// nicht wissen, ob sie gerade erfüllt ist — dann keine Bewertung (None).
    pub fn pruefen(&self, wert: f64) -> Option<crate::limits::Stufe> {
        match self.bereich.check(wert) {
            crate::limits::Stufe::Gut => Some(crate::limits::Stufe::Gut),
            _ if self.bedingung.is_empty() => Some(crate::limits::Stufe::Warnung),
            _ => None,
        }
    }

    /// Bereich für Dauer-Überwachung (Live-Grafik): nur ohne Bedingung.
    pub fn immer(&self) -> Option<crate::limits::Range> {
        self.bedingung.is_empty().then_some(self.bereich)
    }

    /// „640 – 800 U/min (Leerlauf)“
    pub fn text(&self) -> String {
        let mut t = self.bereich.text();
        if !self.einheit.is_empty() {
            t = format!("{t} {}", self.einheit);
        }
        if !self.bedingung.is_empty() {
            t = format!("{t} ({})", self.bedingung);
        }
        t
    }
}

/// Was die Fahrzeug-Datenbank zu den Messwertblöcken EINES Steuergeräts weiß
/// (über seine Teilenummer): Feldnamen und Sollbereiche.
///
/// Die Namen kommen aus [`crate::db::anzeigenamen`] (nur bei genau passender
/// Teilenummer und Adresse, je Feld nach dokumentierter Priorität, mit
/// Herkunft und abweichenden Namen); die Sollbereiche wie bisher aus dem
/// Teile-Lookup.
#[derive(Debug, Clone, Default)]
struct DbBloecke {
    namen: BTreeMap<(u8, u8), crate::db::anzeigenamen::Eintrag>,
    /// alle Sollbereiche je Feld (verschiedene Bedingungen/Einheiten bleiben erhalten)
    soll: BTreeMap<(u8, u8), Vec<DbSoll>>,
}

impl DbBloecke {
    /// Namen und Sollbereiche aus einem Teile-Wissen (ohne Herkunft; für Tests
    /// und Abnehmer, die nur das Wissen haben).
    fn aus(w: &crate::db::teile::SgWissen) -> Self {
        let mut d = Self::default();
        let block = |b: u16| u8::try_from(b).ok();
        let eintrag = |n: &str| crate::db::anzeigenamen::Eintrag { name: n.trim().to_string(), quelle: String::new(), herkunft: String::new(), andere: Vec::new() };
        for r in &w.diagnose {
            for m in &r.messwertfelder {
                if let Some(b) = block(m.block) {
                    d.namen.entry((b, m.feld)).or_insert_with(|| eintrag(&m.name));
                }
            }
        }
        d.soll_aus(w, true);
        d.namen.retain(|_, n| !n.name.is_empty());
        d
    }

    /// Namen aus den Anzeigenamen, Sollbereiche aus dem Teile-Wissen.
    fn aus_namen(n: &crate::db::anzeigenamen::Anzeigenamen, soll: Option<&crate::db::teile::SgWissen>) -> Self {
        let mut d = Self::default();
        for ((b, f), e) in &n.felder {
            if let Ok(b) = u8::try_from(*b) {
                d.namen.insert((b, *f), e.clone());
            }
        }
        if let Some(w) = soll {
            d.soll_aus(w, false);
        }
        d
    }

    /// Sollbereiche übernehmen; `namen`: deren Namen auch als Feldnamen (nur ohne Anzeigenamen).
    fn soll_aus(&mut self, w: &crate::db::teile::SgWissen, namen: bool) {
        let d = self;
        let block = |b: u16| u8::try_from(b).ok();
        for r in &w.diagnose {
            for s in &r.sollbereiche {
                if let Some(b) = block(s.block) {
                    if namen {
                        d.namen.entry((b, s.feld)).or_insert_with(|| crate::db::anzeigenamen::Eintrag { name: s.name.trim().to_string(), quelle: String::new(), herkunft: String::new(), andere: Vec::new() });
                    }
                    let neu = DbSoll {
                        bereich: crate::limits::Range { min: Some(s.min), max: Some(s.max) },
                        einheit: s.einheit.trim().to_string(),
                        bedingung: s.bedingung.trim().to_string(),
                    };
                    let liste = d.soll.entry((b, s.feld)).or_default();
                    if !liste.contains(&neu) {
                        liste.push(neu);
                    }
                }
            }
        }
    }
}

/// Gleiche Einheit? Groß/klein, Leerzeichen und Schreibweisen der Drehzahl
/// („U/min“, „1/min“, „rpm“) zählen nicht. Beide leer zählt als gleich.
pub fn einheit_gleich(a: &str, b: &str) -> bool {
    let n = |e: &str| {
        let e: String = e.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
        match e.as_str() {
            "u/min" | "1/min" | "rpm" | "/min" | "min-1" => "1/min".to_string(),
            "grad" | "deg" => "°".to_string(),
            "gradc" | "°c" | "degc" => "°c".to_string(),
            _ => e,
        }
    };
    n(a) == n(b)
}

/// Texte für einen Block (eigene Texte + Fahrzeug-Datenbank + Art aus der Formel).
#[derive(Debug, Clone, Default)]
pub struct Texte {
    m: BTreeMap<String, String>,
    /// Adresse → Wissen aus der Fahrzeug-Datenbank (über die Teilenummer)
    db: BTreeMap<u8, DbBloecke>,
    /// Umsetzungen TP-2.0-Kanal → Diagnoseadresse aus der Verbauliste dieses Autos
    verbau: Vec<(u8, u8)>,
    /// Adresse → Hinweis zu den Rohlabels (verwendet oder warum nicht), einmal je Gerät
    rohlabel: BTreeMap<u8, String>,
}

impl Texte {
    /// Eigene Texte laden.
    pub fn laden() -> Self {
        Self { m: alle(), ..Default::default() }
    }

    /// Eigene Texte laden und für `adresse` zusätzlich das Wissen der
    /// Fahrzeug-Datenbank zur Teilenummer (liest die Kennung am Auto, nur lesen).
    pub fn laden_fuer(be: &crate::transport::Backend, adresse: u8) -> Self {
        let mut t = Self::laden();
        if let Some(teil) = crate::kwp::teilenummer_lesen(be, adresse) {
            t.teilenummer_setzen(adresse, &teil);
        }
        t
    }

    /// Umsetzungen (TP-2.0-Kanal, Diagnoseadresse) aus der Verbauliste des Gateways
    /// merken — gelten für folgende [`Texte::teilenummer_setzen`].
    pub fn verbau_setzen(&mut self, verbau: Vec<(u8, u8)>) {
        self.verbau = verbau;
    }

    /// Wissen der Fahrzeug-Datenbank zur Teilenummer des Steuergeräts an der
    /// TP-2.0-Kanaladresse `adresse` übernehmen (Datenbank nur lesend; ohne
    /// Treffer bleibt es leer). Feldnamen nur bei genau passender Teilenummer
    /// und Adresse ([`crate::db::anzeigenamen`]); uneindeutig → keine Namen,
    /// die Anzeige bleibt bei eigenem Text bzw. „~Art“.
    pub fn teilenummer_setzen(&mut self, adresse: u8, teilenummer: &str) {
        use crate::db::anzeigenamen::{falls_vorhanden, Geraeteadresse};
        let namen = falls_vorhanden(teilenummer, Geraeteadresse::Tp20(adresse), &self.verbau);
        let diag = namen.adresse.or_else(|| crate::db::anzeigenamen::tp20_diagnoseadresse(teilenummer, adresse, &self.verbau)).unwrap_or(u16::from(adresse));
        let soll = crate::db::teile::wissen_falls_vorhanden(teilenummer, Some(diag));
        self.namen_setzen(adresse, &namen, soll.as_ref());
    }

    /// Anzeigenamen und Sollbereiche zu einem Steuergerät setzen.
    pub fn namen_setzen(&mut self, adresse: u8, namen: &crate::db::anzeigenamen::Anzeigenamen, soll: Option<&crate::db::teile::SgWissen>) {
        match &namen.rohlabel {
            Some(r) => self.rohlabel.insert(adresse, r.text()),
            None => self.rohlabel.remove(&adresse),
        };
        let d = DbBloecke::aus_namen(namen, soll);
        if d.namen.is_empty() && d.soll.is_empty() {
            self.db.remove(&adresse);
        } else {
            self.db.insert(adresse, d);
        }
    }

    /// Wissen zu einem Steuergerät setzen (None = entfernen).
    pub fn wissen_setzen(&mut self, adresse: u8, w: Option<&crate::db::teile::SgWissen>) {
        self.rohlabel.remove(&adresse);
        match w.map(DbBloecke::aus).filter(|d| !d.namen.is_empty() || !d.soll.is_empty()) {
            Some(d) => {
                self.db.insert(adresse, d);
            }
            None => {
                self.db.remove(&adresse);
            }
        }
    }

    /// Hinweis zu den Rohlabels des Geräts an `adresse` (einmal je Gerät anzeigen).
    pub fn rohlabel(&self, adresse: u8) -> Option<&str> {
        self.rohlabel.get(&adresse).map(String::as_str)
    }

    /// Ist für `adresse` Wissen aus der Datenbank geladen?
    pub fn hat_wissen(&self, adresse: u8) -> bool {
        self.db.contains_key(&adresse)
    }

    /// Feldname aus der Fahrzeug-Datenbank (ohne eigenen Text).
    pub fn db_name(&self, adresse: u8, block: u8, feld: u8) -> Option<&str> {
        self.db_eintrag(adresse, block, feld).map(|e| e.name.as_str())
    }

    /// Feldname aus der Fahrzeug-Datenbank mit Herkunft (Quelle, Labeldatei)
    /// und abweichenden Namen anderer Quellen — für den Detailbereich.
    pub fn db_eintrag(&self, adresse: u8, block: u8, feld: u8) -> Option<&crate::db::anzeigenamen::Eintrag> {
        self.db.get(&adresse)?.namen.get(&(block, feld))
    }

    /// Alle Sollbereiche eines Felds aus der Fahrzeug-Datenbank (zum Anzeigen).
    pub fn db_sollbereiche(&self, adresse: u8, block: u8, feld: u8) -> &[DbSoll] {
        self.db.get(&adresse).and_then(|d| d.soll.get(&(block, feld))).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Sollbereich für eine AUTOMATISCHE Bewertung — nur wenn er eindeutig ist:
    /// genau ein Bereich für das Feld und dessen Einheit passt zur Einheit des
    /// gemessenen Werts. Bei mehreren Bereichen (z. B. „Leerlauf“ und
    /// „2000 1/min“) oder anderer Einheit (Rohwert statt °C) wird nicht bewertet.
    pub fn db_soll(&self, adresse: u8, block: u8, feld: u8, einheit: &str) -> Option<&DbSoll> {
        match self.db_sollbereiche(adresse, block, feld) {
            [s] if einheit_gleich(&s.einheit, einheit) => Some(s),
            _ => None,
        }
    }

    /// Alle Sollbereiche als Text: „640 – 800 U/min (Leerlauf) · 1800 – 2200 U/min (2000 1/min)“.
    pub fn db_soll_text(&self, adresse: u8, block: u8, feld: u8) -> Option<String> {
        let l = self.db_sollbereiche(adresse, block, feld);
        (!l.is_empty()).then(|| l.iter().map(DbSoll::text).collect::<Vec<_>>().join(" · "))
    }

    /// Alle Blöcke, zu denen für `adresse` Texte bekannt sind (eigene Texte und
    /// Fahrzeug-Datenbank), mit einer kurzen Beschreibung: Blockname, sonst die
    /// Feldnamen. Für Auswahllisten.
    pub fn bekannte_bloecke(&self, adresse: u8) -> Vec<(u8, String)> {
        let mut bloecke: BTreeMap<u8, ()> = BTreeMap::new();
        let praefix = format!("{adresse:02X}-");
        for k in self.m.keys() {
            if let Some(b) = k.strip_prefix(&praefix).and_then(|r| r.get(..3)).and_then(|b| b.parse().ok()) {
                bloecke.insert(b, ());
            }
        }
        if let Some(d) = self.db.get(&adresse) {
            for (b, _) in d.namen.keys().chain(d.soll.keys()) {
                bloecke.insert(*b, ());
            }
        }
        bloecke
            .into_keys()
            .map(|b| {
                let text = match self.block(adresse, b) {
                    Some(n) => n.to_string(),
                    None => (1..=4).filter_map(|f| self.name(adresse, b, f)).collect::<Vec<_>>().join(", "),
                };
                (b, text)
            })
            .collect()
    }

    /// Eigener Name des Blocks.
    pub fn block(&self, adresse: u8, block: u8) -> Option<&str> {
        self.m.get(&schluessel(adresse, block, None)).map(String::as_str)
    }

    /// Name eines Felds — eigener Text, sonst aus der Fahrzeug-Datenbank; ohne „~Art“.
    pub fn name(&self, adresse: u8, block: u8, feld: u8) -> Option<&str> {
        self.eigen(adresse, block, feld).or_else(|| self.db_name(adresse, block, feld))
    }

    /// Eigener Text eines Felds (Feld ab 1).
    pub fn eigen(&self, adresse: u8, block: u8, feld: u8) -> Option<&str> {
        self.m.get(&schluessel(adresse, block, Some(feld))).map(String::as_str)
    }

    /// Name eines Felds: eigener Text, sonst Datenbank, sonst „~Art“, sonst „Feld n“.
    pub fn feld(&self, adresse: u8, block: u8, feld: u8, v: &BlockValue) -> String {
        match (self.name(adresse, block, feld), art(v.formula)) {
            (Some(t), _) => t.to_string(),
            (None, Some(a)) => format!("~{a}"),
            (None, None) => tr!("Feld {a}", a = feld),
        }
    }

    /// Ein Block als Textzeile: „Drehzahl 800 1/min | ~Temperatur 90 °C | …“.
    pub fn zeile(&self, adresse: u8, block: u8, werte: &[BlockValue]) -> String {
        werte
            .iter()
            .enumerate()
            .filter(|(_, v)| !v.is_leer())
            .map(|(i, v)| {
                let feld = i as u8 + 1;
                let eindeutig = v.decode().and_then(|(x, e)| Some((self.db_soll(adresse, block, feld, e)?, x)));
                let soll = match (eindeutig, self.db_soll_text(adresse, block, feld)) {
                    (Some((s, x)), _) => match s.pruefen(x) {
                        Some(crate::limits::Stufe::Gut) => " ✓".to_string(),
                        Some(_) => format!(" ⚠ {}", tr!("Soll {a}", a = s.text())),
                        None => format!(" ({})", tr!("Soll {a}", a = s.text())),
                    },
                    // mehrere oder unpassende Bereiche: nur zeigen, nicht bewerten
                    (None, Some(t)) => format!(" ({})", tr!("Soll {a}", a = t)),
                    (None, None) => String::new(),
                };
                format!("{}: {}{soll}", self.feld(adresse, block, feld, v), v.display())
            })
            .collect::<Vec<_>>()
            .join("  |  ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texte_setzen_und_anzeigen() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("vag-mw-{}", std::process::id()));
        std::env::set_var("VAG_DATA_DIR", &dir);
        let werte = [BlockValue { formula: 0x01, a: 200, b: 20, text: None }, BlockValue { formula: 0x05, a: 10, b: 190, text: None }, BlockValue { formula: 0x99, a: 1, b: 2, text: None }];
        let t = Texte::laden();
        assert_eq!(t.feld(1, 1, 1, &werte[0]), "~Drehzahl");
        assert_eq!(t.feld(1, 1, 3, &werte[2]), "Feld 3");

        setzen(0x01, 1, Some(2), "Kühlmitteltemperatur").unwrap();
        setzen(0x01, 1, None, "Leerlauf").unwrap();
        let t = Texte::laden();
        assert_eq!(t.block(1, 1), Some("Leerlauf"));
        assert_eq!(t.feld(1, 1, 2, &werte[1]), "Kühlmitteltemperatur");
        assert_eq!(t.feld(1, 2, 2, &werte[1]), "~Temperatur"); // anderer Block
        let z = t.zeile(1, 1, &werte);
        assert!(z.starts_with("~Drehzahl: 800.00 1/min  |  Kühlmitteltemperatur: 90.00 °C"), "{z}");
        assert_eq!(alle().keys().cloned().collect::<Vec<_>>(), ["01-001", "01-001-2"]);

        setzen(0x01, 1, Some(2), "").unwrap();
        assert_eq!(alle().len(), 1);
        std::env::remove_var("VAG_DATA_DIR");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn namen_und_sollwerte_aus_der_datenbank() {
        use crate::db::diagnosedaten::{DiagnoseReferenz, Messwertfeld, Sollbereich};
        use crate::db::teile::SgWissen;
        let soll = |feld, min, max, name: &str, bedingung: &str| Sollbereich {
            block: 1, feld, name: name.into(), min, max, einheit: "U/min".into(), bedingung: bedingung.into(), im_abbild: false, labeldatei: String::new(),
        };
        let w = SgWissen {
            teilenummer: "03C906016".into(),
            diagnose: vec![DiagnoseReferenz {
                sollbereiche: vec![soll(1, 640.0, 800.0, "Motordrehzahl", "Leerlauf"), soll(1, 0.0, 9.0, "anders", "Volllast")],
                messwertfelder: vec![Messwertfeld { block: 1, feld: 2, name: "Kühlmittel".into(), im_abbild: false, labeldatei: String::new() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut t = Texte::default();
        t.wissen_setzen(0x01, Some(&w));
        assert!(t.hat_wissen(0x01));
        assert_eq!(t.name(0x01, 1, 1), Some("Motordrehzahl"));
        assert_eq!(t.name(0x01, 1, 2), Some("Kühlmittel"));
        assert_eq!(t.name(0x02, 1, 1), None, "nur für dieses Steuergerät");
        assert_eq!(t.eigen(0x01, 1, 1), None, "kein eigener Text");
        // zwei Bereiche (Leerlauf, Volllast): beide bleiben, keine automatische Bewertung
        assert_eq!(t.db_sollbereiche(0x01, 1, 1).len(), 2);
        assert!(t.db_soll(0x01, 1, 1, "1/min").is_none(), "mehrdeutig");
        assert_eq!(t.db_soll_text(0x01, 1, 1).unwrap(), "640 – 800 U/min (Leerlauf) · 0 – 9 U/min (Volllast)");
        let mehrdeutig = [BlockValue { formula: 0x01, a: 200, b: 25, text: None }];
        assert!(t.zeile(0x01, 1, &mehrdeutig).ends_with("(Soll 640 – 800 U/min (Leerlauf) · 0 – 9 U/min (Volllast))"), "{}", t.zeile(0x01, 1, &mehrdeutig));
        // nur ein Bereich: eindeutig, aber nur bei passender Einheit
        let mut w = w.clone();
        w.diagnose[0].sollbereiche.truncate(1);
        t.wissen_setzen(0x01, Some(&w));
        assert!(t.db_soll(0x01, 1, 1, "°C").is_none(), "andere Einheit: keine Bewertung");
        let s = t.db_soll(0x01, 1, 1, "1/min").unwrap();
        assert_eq!(s.text(), "640 – 800 U/min (Leerlauf)");
        // Drehzahl-Formel 0x01: a*b/5 → 200*20/5 = 800 (im Bereich), 200*25/5 = 1000 (zu hoch)
        let gut = [BlockValue { formula: 0x01, a: 200, b: 20, text: None }];
        let hoch = [BlockValue { formula: 0x01, a: 200, b: 25, text: None }];
        assert!(t.zeile(0x01, 1, &gut).ends_with('✓'), "{}", t.zeile(0x01, 1, &gut));
        // mit Bedingung („Leerlauf“): außerhalb nur Hinweis, keine Warnung
        assert!(t.zeile(0x01, 1, &hoch).ends_with("(Soll 640 – 800 U/min (Leerlauf))"), "{}", t.zeile(0x01, 1, &hoch));
        assert_eq!(s.pruefen(1000.0), None);
        assert!(s.immer().is_none());
        let ohne = DbSoll { bedingung: String::new(), ..s.clone() };
        assert_eq!(ohne.pruefen(1000.0), Some(crate::limits::Stufe::Warnung));
        assert_eq!(ohne.pruefen(700.0), Some(crate::limits::Stufe::Gut));
        // eigener Text gewinnt
        t.m.insert(schluessel(0x01, 1, Some(1)), "Drehzahl eigen".into());
        assert_eq!(t.name(0x01, 1, 1), Some("Drehzahl eigen"));
        assert_eq!(t.bekannte_bloecke(0x01), [(1, "Drehzahl eigen, Kühlmittel".to_string())]);
        assert!(t.bekannte_bloecke(0x02).is_empty());
        t.wissen_setzen(0x01, None);
        assert!(!t.hat_wissen(0x01) && t.db_sollbereiche(0x01, 1, 1).is_empty());
        assert!(einheit_gleich("U/min", "1/min") && einheit_gleich(" °C", "°c") && !einheit_gleich("V", "mV") && einheit_gleich("", ""));
    }

    /// Regression Priorität 2: älterer Eintrag zu 03C906016 (0x01, Block 002, Feld 1),
    /// danach Paketversion 2 — angezeigt wird der Name der neuen Fassung, der alte
    /// bleibt als abweichender Beleg sichtbar; ein eigener Text geht beiden vor.
    /// Dazu Priorität 1: dieselbe Teilenummer an einer anderen Adresse bekommt keine Namen.
    #[test]
    fn neuere_paketfassung_gewinnt_eigener_text_zuerst() {
        use crate::db::{paket::Datenpaket, Db, QuellArt};
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("vag-mw-prio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("VAG_DATA_DIR", &dir);
        let p = |quelle: &str, version: &str, name: &str| {
            Datenpaket::aus_text(&format!("[quelle]\nname = \"{quelle}\"\nversion = \"{version}\"\nnur_lokal = true\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 0x01\nname = \"Motor\"\nteilenummer = \"03C906016\"\n[hersteller.steuergeraet.diagnosereferenz]\nmesswertfelder = [{{ block = 2, feld = 1, name = \"{name}\", labeldatei = \"syn.lbl\" }}]\n"), false).unwrap()
        };
        {
            let db = Db::oeffnen(&crate::db::standard_pfad()).unwrap();
            db.paket_importieren(&p("Syn Logsammlung", "1", "Alter Testname"), QuellArt::User).unwrap();
            db.paket_importieren(&p("Syn Labels", "2", "Motordrehzahl (synthetisch)"), QuellArt::User).unwrap();
        }
        let mut t = Texte::laden();
        t.teilenummer_setzen(0x01, "03C 906 016");
        let e = t.db_eintrag(0x01, 2, 1).expect("Name aus der Datenbank");
        assert_eq!(e.name, "Motordrehzahl (synthetisch)");
        assert_eq!(e.herkunft_text(), "aus Syn Labels (syn.lbl)");
        assert_eq!(e.andere_text(), ["anders in Syn Logsammlung: Alter Testname"]);
        // Kanal 0x46 ohne Umsetzung: die Teilenummer steht nur an 0x01 → deren Namen
        t.teilenummer_setzen(0x46, "03C906016");
        assert_eq!(t.db_name(0x46, 2, 1), Some("Motordrehzahl (synthetisch)"));
        // sagt die Verbauliste, Kanal 0x46 ist Adresse 0x46: keine automatischen Namen
        t.verbau_setzen(vec![(0x46, 0x46)]);
        t.teilenummer_setzen(0x46, "03C906016");
        assert_eq!(t.db_name(0x46, 2, 1), None);
        t.verbau_setzen(Vec::new());
        // eigener Text zuerst
        setzen(0x01, 2, Some(1), "Mein Name").unwrap();
        let mut t = Texte::laden();
        t.teilenummer_setzen(0x01, "03C906016");
        assert_eq!(t.name(0x01, 2, 1), Some("Mein Name"));
        assert_eq!(t.db_name(0x01, 2, 1), Some("Motordrehzahl (synthetisch)"));
        std::env::remove_var("VAG_DATA_DIR");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
