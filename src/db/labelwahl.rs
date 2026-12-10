//! Labelzuordnung erklären und ausdrücklich bestätigen (Datenbank-Ansicht
//! „🔎 Teilenummer“).
//!
//! [`Db::rohlabel_zuordnung`] zeigt zu Teilenummer, Diagnoseadresse und
//! (optional) Motorkennung, welche VCDS-Labeldatei der Katalog liefert, aus
//! welcher Quelle, auf welchem Weg — oder warum keine bzw. keine eindeutige —
//! und welche Katalogdateien als Kandidaten in Frage kommen.
//!
//! [`Db::rohlabel_bestaetigen`] speichert die Wahl eines Kandidaten lokal
//! (`label_beleg`, Art `BESTAETIGT`) für genau diese Teilenummer (mit Index),
//! Diagnoseadresse und Variante (Motorkennung, leer = jede). Gespeichert werden
//! nur der Katalogpfad und ein Fingerabdruck des Inhalts (Datei und, falls
//! weitergeleitet, Zieldatei) — ohne Bindung an die Quellnummer, damit ein
//! Neuimport die Wahl nicht stillschweigend löscht. Bei jeder Zuordnung wird
//! sie erneut geprüft: gleicher Inhalt = gültig; geändert oder fehlend = keine
//! Rohlabels für dieses Gerät, bis neu bestätigt oder aufgehoben wird.
//!
//! Wie alle Rohlabels füllt auch eine bestätigte Datei nur Lücken: eigene Labels
//! und strukturierte Daten (Gesamtpaket) behalten ihren Vorrang. Die Bestätigung
//! ist ein Verweis, kein Name; sie erscheint weder im Export noch in der
//! Schnittstelle.

use super::rohlabels::{dateiname, Aufgeloest, Index, Muster, Rohtreffer, Weg, Zusatz};
use super::teile::norm;
use super::Db;
use anyhow::{bail, Result};
use rusqlite::params;

/// Eine Katalogdatei, die für das Gerät in Frage kommt.
#[derive(Debug, Clone, PartialEq)]
pub struct Kandidat {
    pub quelle_id: i64,
    pub quelle: String,
    /// vollständiger Katalogpfad
    pub pfad: String,
    /// warum sie in Frage kommt (Belege, Merkmale aus dem Dateinamen)
    pub merkmale: String,
    /// ist die Datei (bzw. ihr Weiterleitungsziel) die jetzt verwendete?
    pub gewaehlt: bool,
}

/// Ergebnis der erneuten Prüfung einer Bestätigung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pruefstand {
    /// Datei mit unverändertem Inhalt vorhanden
    Gueltig,
    /// Datei vorhanden, Inhalt (oder Weiterleitungsziel) geändert
    Geaendert,
    /// keine Datei dieses Pfads mehr im Katalog (Quelle ersetzt oder entfernt)
    Fehlt,
}

/// Eine gespeicherte Bestätigung.
#[derive(Debug, Clone, PartialEq)]
pub struct Bestaetigung {
    pub adresse: u16,
    /// Motorkennung; leer = gilt für jede
    pub variante: String,
    pub pfad: String,
    pub am: String,
    pub stand: Pruefstand,
}

impl Bestaetigung {
    pub fn text(&self) -> String {
        let fuer = if self.variante.is_empty() {
            crate::tr!("Adresse {a}", a = format!("{:02X}", self.adresse))
        } else {
            crate::tr!("Adresse {a}, Motorkennung {m}", a = format!("{:02X}", self.adresse), m = &self.variante)
        };
        let stand = match self.stand {
            Pruefstand::Gueltig => crate::tr!("gültig"),
            Pruefstand::Geaendert => crate::tr!("Inhalt geändert — nicht verwendet, bitte neu bestätigen"),
            Pruefstand::Fehlt => crate::tr!("fehlt im Katalog — nicht verwendet, bitte neu bestätigen"),
        };
        crate::tr!("Bestätigt für {f}: {p} ({s}, {d})", f = fuer, p = &self.pfad, s = stand, d = &self.am)
    }
}

/// Alles zur Labelzuordnung eines Geräts.
#[derive(Debug, Clone, PartialEq)]
pub struct Labelzuordnung {
    /// Teilenummer normalisiert
    pub teil: String,
    pub adressen: Vec<u16>,
    pub motor: Option<String>,
    pub treffer: Rohtreffer,
    /// Quelle der verwendeten Datei (bei einem Treffer)
    pub quelle: String,
    /// Grund, wenn keine Datei verwendet wird (bei Offen der Hinweis selbst)
    pub grund: Option<String>,
    pub kandidaten: Vec<Kandidat>,
    /// alle Bestätigungen zu dieser Teilenummer (jede Adresse, jede Variante)
    pub bestaetigungen: Vec<Bestaetigung>,
}

impl Labelzuordnung {
    /// Zeilen für die Ansicht (ohne Kandidaten, die zeigt die Oberfläche mit Knopf).
    pub fn zeilen(&self) -> Vec<String> {
        let mut z = Vec::new();
        match &self.treffer {
            Rohtreffer::Eindeutig { pfad, kopien, weg, weitergeleitet, namen, .. } => {
                let wie = match weg {
                    Weg::Bestaetigt => crate::tr!("bestätigt"),
                    Weg::Diagnosebericht => crate::tr!("laut Diagnosebericht/Scan"),
                    Weg::Dateiname => crate::tr!("nach Dateiname"),
                };
                let mut extra = Vec::new();
                if *weitergeleitet {
                    extra.push(crate::tr!("weitergeleitet"));
                }
                if *kopien > 1 {
                    extra.push(crate::tr!("{n} gleichlautende Kopien", n = kopien));
                }
                let extra = if extra.is_empty() { String::new() } else { format!(", {}", extra.join(", ")) };
                z.push(crate::tr!("Labeldatei: {p} — Quelle „{q}“, {w}{e}", p = pfad, q = &self.quelle, w = wie, e = extra));
                z.push(crate::tr!(
                    "  {a} Messwertfelder, {b} Anpassungskanäle, {c} Codier-Bits (nur wo eigene Labels und Datenpakete nichts beschriften)",
                    a = namen.felder.len(),
                    b = namen.kanaele.len(),
                    c = namen.codierung.len()
                ));
            }
            Rohtreffer::Offen(g) => z.push(crate::tr!("Keine eindeutige Labeldatei: {g}", g = g)),
            Rohtreffer::Keiner => z.push(crate::tr!("Keine Labeldatei: {g}", g = self.grund.clone().unwrap_or_default())),
        }
        z.extend(self.bestaetigungen.iter().map(|b| format!("  {}", b.text())));
        z
    }
}

/// FNV-1a (64 Bit): stabil über Programmversionen, anders als `DefaultHasher`.
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn bytes(&mut self, b: &[u8]) {
        for x in b {
            self.0 ^= u64::from(*x);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
    fn zeilen(&mut self, z: &[String]) {
        for l in z {
            self.bytes(l.as_bytes());
            self.bytes(b"\n");
        }
        self.bytes(b"\0");
    }
}

/// Was ein Dateiname über die Datei sagt.
fn merkmale(m: &Muster) -> String {
    let mut v = Vec::new();
    v.push(match &m.index {
        Some(i) => crate::tr!("Index {a}", a = i),
        None => crate::tr!("ohne Index"),
    });
    if m.grund.contains('X') {
        v.push(crate::tr!("Familie (x)"));
    }
    match &m.zusatz {
        Zusatz::Keiner => {}
        Zusatz::Adresse(a) => v.push(crate::tr!("Adresse {a}", a = format!("{a:02X}"))),
        Zusatz::Motor(k) => v.push(crate::tr!("Motorkennung {a}", a = k)),
        Zusatz::Unbekannt(s) => v.push(crate::tr!("Variante {a}", a = s)),
    }
    v.join(", ")
}

impl Db {
    /// Fingerabdruck einer Katalogdatei samt Weiterleitungsziel und ihre Auflösung.
    fn label_fingerabdruck(&self, ix: &Index, datei: usize, teil: &str, index: &str) -> Result<(String, std::result::Result<Aufgeloest, String>)> {
        let mut h = Fnv::new();
        let (q, p) = &ix.dateien[datei];
        h.zeilen(&self.label_zeilen(*q, p)?);
        let r = self.aufloesen(ix, datei, teil, index, &[])?;
        if let Ok(r) = &r {
            if r.datei != datei {
                let (q, p) = &ix.dateien[r.datei];
                h.zeilen(&self.label_zeilen(*q, p)?);
            }
        }
        Ok((format!("{:016x}", h.0), r))
    }

    /// Eine Bestätigung erneut prüfen: (Stand, bei Gültigkeit Datei und Auflösung).
    fn bestaetigung_pruefen(&self, ix: &Index, pfad: &str, fp: &str, teil: &str, index: &str) -> Result<(Pruefstand, Option<(usize, Aufgeloest, usize)>)> {
        let dateien: Vec<usize> = ix.dateien.iter().enumerate().filter(|(_, (_, p))| p.eq_ignore_ascii_case(pfad)).map(|(i, _)| i).collect();
        if dateien.is_empty() {
            return Ok((Pruefstand::Fehlt, None));
        }
        let mut gleich: Vec<(usize, Aufgeloest)> = Vec::new();
        for d in dateien {
            if let (f, Ok(r)) = self.label_fingerabdruck(ix, d, teil, index)? {
                if f == fp {
                    gleich.push((d, r));
                }
            }
        }
        let n = gleich.len();
        Ok(match gleich.into_iter().next() {
            Some((d, r)) => (Pruefstand::Gueltig, Some((d, r, n))),
            None => (Pruefstand::Geaendert, None),
        })
    }

    /// Gespeicherte Bestätigungen: (Adresse, Variante, Pfad, Fingerabdruck, am).
    fn bestaetigungen_roh(&self, teil: &str) -> Result<Vec<(u16, String, String, String, String)>> {
        let mut st = self.con.prepare_cached(
            "SELECT diagnostic_address, variant, label_file, fingerprint, created_at FROM label_beleg WHERE part_number = ?1 AND kind = 'BESTAETIGT' ORDER BY diagnostic_address, variant",
        )?;
        let v = st.query_map(params![teil], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Treffer aus einer Bestätigung für dieses Gerät (None = keine gespeichert).
    /// Eine Bestätigung mit Variante geht einer ohne vor; eine ohne Variante gilt
    /// für jede Motorkennung, eine mit Variante nur bei gelesener, gleicher Kennung.
    pub(super) fn bestaetigt_treffer(&self, teil: &str, index: &str, adressen: &[u16], motor: Option<&str>) -> Result<Option<Rohtreffer>> {
        let motor = motor.map(|m| m.trim().to_ascii_uppercase()).filter(|m| !m.is_empty());
        let alle: Vec<_> = self.bestaetigungen_roh(teil)?.into_iter().filter(|(a, v, ..)| adressen.contains(a) && (v.is_empty() || Some(v) == motor.as_ref())).collect();
        if alle.is_empty() {
            return Ok(None);
        }
        let mit: Vec<_> = alle.iter().filter(|(_, v, ..)| !v.is_empty()).cloned().collect();
        let gilt = if mit.is_empty() { alle } else { mit };
        let mut pfade: Vec<String> = gilt.iter().map(|(_, _, p, ..)| p.to_ascii_lowercase()).collect();
        pfade.sort();
        pfade.dedup();
        if pfade.len() > 1 {
            let b = gilt.iter().map(|(_, _, p, ..)| p.as_str()).collect::<Vec<_>>().join(", ");
            return Ok(Some(Rohtreffer::Offen(crate::tr!("mehrere bestätigte Labeldateien ({a})", a = b))));
        }
        let (_, _, pfad, fp, _) = &gilt[0];
        let ix = self.label_index()?;
        Ok(Some(match self.bestaetigung_pruefen(&ix, pfad, fp, teil, index)? {
            (Pruefstand::Gueltig, Some((d, r, kopien))) => {
                let (quelle_id, _) = ix.dateien[d].clone();
                Rohtreffer::Eindeutig { pfad: ix.dateien[r.datei].1.clone(), quelle_id, kopien, weg: Weg::Bestaetigt, weitergeleitet: r.weitergeleitet, namen: r.namen }
            }
            (Pruefstand::Fehlt, _) => Rohtreffer::Offen(crate::tr!("bestätigte Labeldatei {a} fehlt im Katalog — bitte neu bestätigen oder die Bestätigung aufheben", a = pfad)),
            _ => Rohtreffer::Offen(crate::tr!("Inhalt der bestätigten Labeldatei {a} hat sich geändert — bitte neu bestätigen oder die Bestätigung aufheben", a = pfad)),
        }))
    }

    /// Eine Katalogdatei für Teilenummer (mit Index), Diagnoseadresse und Variante
    /// (Motorkennung, leer = jede) bestätigen. Die Datei muss sich auflösen lassen
    /// (Weiterleitungen mit verstandener Bedingung, vorhandenes Ziel).
    pub fn rohlabel_bestaetigen(&self, teilenummer: &str, adresse: u16, variante: &str, quelle_id: i64, pfad: &str) -> Result<()> {
        let teil = norm(teilenummer);
        if teil.len() < 9 || !teil.is_char_boundary(9) {
            bail!(crate::tr!("Teilenummer zu kurz: {a}", a = teilenummer));
        }
        let index = &teil[9..];
        let ix = self.label_index()?;
        let Some(d) = ix.dateien.iter().position(|(q, p)| *q == quelle_id && p == pfad) else {
            bail!(crate::tr!("{a} fehlt im Katalog", a = pfad));
        };
        let (fp, r) = self.label_fingerabdruck(&ix, d, &teil, index)?;
        if let Err(g) = r {
            bail!(crate::tr!("{a} lässt sich nicht verwenden: {g}", a = pfad, g = g));
        }
        self.con.execute(
            "INSERT INTO label_beleg (part_number, diagnostic_address, variant, kind, label_file, fingerprint, source_id, created_at)
             VALUES (?1, ?2, ?3, 'BESTAETIGT', ?4, ?5, NULL, ?6)
             ON CONFLICT (part_number, diagnostic_address, variant, kind) DO UPDATE SET label_file = excluded.label_file, fingerprint = excluded.fingerprint, created_at = excluded.created_at",
            params![teil, adresse, variante.trim().to_ascii_uppercase(), pfad, fp, crate::report::now_local()],
        )?;
        Ok(())
    }

    /// Bestätigung aufheben; true = es gab eine.
    pub fn rohlabel_bestaetigung_aufheben(&self, teilenummer: &str, adresse: u16, variante: &str) -> Result<bool> {
        let n = self.con.execute(
            "DELETE FROM label_beleg WHERE part_number = ?1 AND diagnostic_address = ?2 AND variant = ?3 AND kind = 'BESTAETIGT'",
            params![norm(teilenummer), adresse, variante.trim().to_ascii_uppercase()],
        )?;
        Ok(n > 0)
    }

    /// Zuordnung erklären: verwendete Datei mit Quelle und Weg oder der Grund,
    /// warum keine; Kandidaten aus dem Katalog; gespeicherte Bestätigungen.
    pub fn rohlabel_zuordnung(&self, teilenummer: &str, adressen: &[u16], motor: Option<&str>) -> Result<Labelzuordnung> {
        let teil = norm(teilenummer);
        let treffer = self.rohlabels(teilenummer, adressen, motor)?;
        let ix = self.label_index()?;
        let mut kandidaten: Vec<(usize, String)> = Vec::new();
        let neu = |d: usize, m: String, k: &mut Vec<(usize, String)>| match k.iter_mut().find(|(x, _)| *x == d) {
            Some((_, alt)) => {
                alt.push_str("; ");
                alt.push_str(&m);
            }
            None => k.push((d, m)),
        };
        let mut bestaetigungen = Vec::new();
        if teil.len() >= 9 && teil.is_char_boundary(9) {
            let (grund, index) = teil.split_at(9);
            let mut belegt = self.belegte_labeldateien(&teil, adressen)?;
            belegt.extend(self.protokoll_labeldateien(&teil, adressen)?);
            for b in belegt {
                for d in self.verweis_dateien(&ix, &b.replace('\\', "/"), None) {
                    neu(d, crate::tr!("genannt in Diagnosebericht/Scan ({a})", a = &b), &mut kandidaten);
                }
            }
            for (m, name) in &ix.muster {
                if m.grund_passt(grund) {
                    for d in ix.je_name.get(name).into_iter().flatten() {
                        neu(*d, merkmale(m), &mut kandidaten);
                    }
                }
            }
            for (adresse, variante, pfad, fp, am) in self.bestaetigungen_roh(&teil)? {
                let (stand, _) = self.bestaetigung_pruefen(&ix, &pfad, &fp, &teil, index)?;
                bestaetigungen.push(Bestaetigung { adresse, variante, pfad, am, stand });
            }
        }
        let (gewaehlt, quelle) = match &treffer {
            Rohtreffer::Eindeutig { pfad, quelle_id, .. } => (Some(pfad.to_ascii_lowercase()), ix.quellen.get(quelle_id).cloned().unwrap_or_default()),
            _ => (None, String::new()),
        };
        let mut kandidaten: Vec<Kandidat> = kandidaten
            .into_iter()
            .map(|(d, merkmale)| {
                let (quelle_id, pfad) = ix.dateien[d].clone();
                Kandidat { quelle_id, quelle: ix.quellen.get(&quelle_id).cloned().unwrap_or_default(), gewaehlt: gewaehlt.as_deref() == Some(&pfad.to_ascii_lowercase()), pfad, merkmale }
            })
            .collect();
        kandidaten.sort_by(|a, b| (dateiname(&a.pfad), &a.pfad, a.quelle_id).cmp(&(dateiname(&b.pfad), &b.pfad, b.quelle_id)));
        let grund = match &treffer {
            Rohtreffer::Eindeutig { .. } => None,
            Rohtreffer::Offen(g) => Some(g.clone()),
            Rohtreffer::Keiner if teil.len() < 9 => Some(crate::tr!("Teilenummer zu kurz (mindestens 9 Zeichen)")),
            Rohtreffer::Keiner if ix.dateien.is_empty() => Some(crate::tr!("Kein Textkatalog mit VCDS-Labeldateien übernommen.")),
            Rohtreffer::Keiner if kandidaten.is_empty() => {
                Some(crate::tr!("Keine Labeldatei im Katalog trägt die Grundnummer {a} im Namen, und kein Diagnosebericht oder Scan nennt eine für diese Adresse.", a = &teil[..9.min(teil.len())]))
            }
            Rohtreffer::Keiner => Some(crate::tr!(
                "Dateien zur Grundnummer vorhanden, aber keine passt genau (Index, Adresse, Motorkennung). Eine Datei ohne Index gilt für eine Teilenummer mit Index nur mit Platzhalter x oder über eine zutreffende bedingte Weiterleitung."
            )),
        };
        Ok(Labelzuordnung { teil, adressen: adressen.to_vec(), motor: motor.map(str::to_string), treffer, quelle, grund, kandidaten, bestaetigungen })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::rohlabels::tests::{katalog_db, katalog_fuellen};
    use crate::db::QuellArt;

    const A: &[&str] = &["001,1,Feld A", "A005,0,Kanal A"];
    const B: &[&str] = &["001,1,Feld B"];

    fn pfad(t: &Rohtreffer) -> Option<(&str, Weg)> {
        match t {
            Rohtreffer::Eindeutig { pfad, weg, .. } => Some((pfad.as_str(), *weg)),
            _ => None,
        }
    }

    #[test]
    fn erklaeren_bestaetigen_und_erneut_pruefen() {
        // ohne Index: trifft 9Z9937081AC nicht von selbst (kein Familienmuster)
        let (db, dir) = katalog_db(&[("Labels/9Z9-937-081.clb", A), ("Labels/9Z9-937-081-V1.clb", B), ("Labels/9Z9-937-999.clb", B)]);
        let z = db.rohlabel_zuordnung("9Z9937081AC", &[0x09], None).unwrap();
        assert!(matches!(z.treffer, Rohtreffer::Offen(_)), "V1 ist ungeklärt: {z:?}");
        assert!(z.grund.as_deref().unwrap().contains("ungeklärte Variante"), "{z:?}");
        let pfade: Vec<&str> = z.kandidaten.iter().map(|k| k.pfad.as_str()).collect();
        assert_eq!(pfade, ["Labels/9Z9-937-081-V1.clb", "Labels/9Z9-937-081.clb"], "nur Dateien zur Grundnummer");
        assert!(z.kandidaten[0].merkmale.contains("Variante V1") && z.kandidaten[1].merkmale.contains("ohne Index"));
        assert!(z.kandidaten.iter().all(|k| k.quelle == "Synthetischer Katalog" && !k.gewaehlt));

        // ausdrücklich bestätigen: gilt für Teilenummer und Adresse, nicht für andere
        let k = &z.kandidaten[1];
        db.rohlabel_bestaetigen("9Z9 937 081 AC", 0x09, "", k.quelle_id, &k.pfad).unwrap();
        let z = db.rohlabel_zuordnung("9Z9937081AC", &[0x09], None).unwrap();
        assert_eq!(pfad(&z.treffer), Some(("Labels/9Z9-937-081.clb", Weg::Bestaetigt)));
        assert_eq!(z.quelle, "Synthetischer Katalog");
        assert!(z.kandidaten.iter().any(|k| k.gewaehlt && k.pfad.ends_with("081.clb")));
        assert_eq!(z.bestaetigungen.len(), 1);
        assert_eq!(z.bestaetigungen[0].stand, Pruefstand::Gueltig);
        assert!(z.zeilen()[0].contains("bestätigt"), "{:?}", z.zeilen());
        assert!(!matches!(db.rohlabels("9Z9937081AC", &[0x19], None).unwrap(), Rohtreffer::Eindeutig { .. }), "andere Adresse");
        assert!(!matches!(db.rohlabels("9Z9937081AD", &[0x09], None).unwrap(), Rohtreffer::Eindeutig { .. }), "anderer Index");

        // beschriftet über den gewohnten Weg (Rohlabels füllen nur Lücken, siehe anzeigenamen)
        let a = db.anzeigenamen("9Z9937081AC", crate::db::anzeigenamen::Geraeteadresse::Diagnose(0x09), &[]).unwrap();
        assert_eq!(a.felder.get(&(1, 1)).map(|e| e.name.as_str()), Some("Feld A"));
        assert!(a.rohlabel.as_ref().unwrap().text().contains("bestätigt"));

        // Variante: mit Motorkennung bestätigt gilt nur bei dieser Kennung und geht vor
        let v1 = z.kandidaten.iter().find(|k| k.pfad.ends_with("V1.clb")).unwrap().clone();
        db.rohlabel_bestaetigen("9Z9937081AC", 0x09, "cax", v1.quelle_id, &v1.pfad).unwrap();
        assert_eq!(pfad(&db.rohlabels("9Z9937081AC", &[0x09], Some("CAX")).unwrap()).unwrap().0, "Labels/9Z9-937-081-V1.clb");
        assert_eq!(pfad(&db.rohlabels("9Z9937081AC", &[0x09], Some("CBZ")).unwrap()).unwrap().0, "Labels/9Z9-937-081.clb");
        assert_eq!(pfad(&db.rohlabels("9Z9937081AC", &[0x09], None).unwrap()).unwrap().0, "Labels/9Z9-937-081.clb");
        assert!(db.rohlabel_bestaetigung_aufheben("9Z9937081AC", 0x09, "CAX").unwrap());

        // Quelldatei ersetzt (anderer Inhalt): erneut prüfen, nicht verwenden
        db.con.execute("UPDATE text_catalog SET text = '001,1,Feld neu' WHERE file = 'Labels/9Z9-937-081.clb'", []).unwrap();
        db.con.execute("UPDATE data_source SET imported_at = 'später'", []).unwrap();
        let z = db.rohlabel_zuordnung("9Z9937081AC", &[0x09], None).unwrap();
        assert_eq!(z.bestaetigungen[0].stand, Pruefstand::Geaendert);
        assert!(matches!(&z.treffer, Rohtreffer::Offen(g) if g.contains("geändert")), "{z:?}");
        // neu bestätigen
        db.rohlabel_bestaetigen("9Z9937081AC", 0x09, "", z.kandidaten[1].quelle_id, &z.kandidaten[1].pfad).unwrap();
        assert!(pfad(&db.rohlabels("9Z9937081AC", &[0x09], None).unwrap()).is_some());

        // Quelle entfernt: Bestätigung bleibt gespeichert, gilt aber nicht
        let q: i64 = db.con.query_row("SELECT id FROM data_source WHERE source_name = 'Synthetischer Katalog'", [], |r| r.get(0)).unwrap();
        assert!(db.quelle_entfernen(q).unwrap());
        let z = db.rohlabel_zuordnung("9Z9937081AC", &[0x09], None).unwrap();
        assert_eq!(z.bestaetigungen[0].stand, Pruefstand::Fehlt);
        assert!(matches!(&z.treffer, Rohtreffer::Offen(g) if g.contains("fehlt")), "{z:?}");
        // gleicher Inhalt kommt in einer neuen Quelle zurück: wieder gültig
        let q2 = db.quelle_anlegen(QuellArt::User, "Neuer Katalog", "2", "", "").unwrap();
        katalog_fuellen(&db, q2, &[("Labels/9Z9-937-081.clb", &["001,1,Feld neu", "001,1,Feld neu"])]);
        let z = db.rohlabel_zuordnung("9Z9937081AC", &[0x09], None).unwrap();
        assert_eq!((z.bestaetigungen[0].stand, z.quelle.as_str()), (Pruefstand::Gueltig, "Neuer Katalog"));
        assert!(db.rohlabel_bestaetigung_aufheben("9Z9937081AC", 0x09, "").unwrap());
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn grund_ohne_treffer() {
        let (db, dir) = katalog_db(&[("Labels/9Z9-937-081.clb", A)]);
        let z = db.rohlabel_zuordnung("9Z9937555", &[0x09], None).unwrap();
        assert!(z.kandidaten.is_empty() && z.grund.as_deref().unwrap().contains("Grundnummer 9Z9937555"), "{z:?}");
        let z = db.rohlabel_zuordnung("9Z9937081AC", &[0x09], None).unwrap();
        assert_eq!(z.treffer, Rohtreffer::Keiner);
        assert!(z.grund.as_deref().unwrap().contains("keine passt genau") && z.kandidaten.len() == 1, "{z:?}");
        // eine Weiterleitung mit unverstandener Bedingung lässt sich nicht bestätigen
        let q: i64 = db.con.query_row("SELECT id FROM data_source", [], |r| r.get(0)).unwrap();
        katalog_fuellen(&db, q, &[("Labels/9Z9-937-082.clb", &["REDIRECT,ziel.clb,?!"])]);
        db.con.execute("UPDATE data_source SET imported_at = 'später'", []).unwrap();
        assert!(db.rohlabel_bestaetigen("9Z9937082", 0x09, "", q, "Labels/9Z9-937-082.clb").is_err());
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
