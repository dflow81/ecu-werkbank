//! Der Flash-Plan: alles, was zum Schreiben eines Steuergeräts nötig ist,
//! unabhängig davon, ob er aus einer freien Datei oder aus ODX/PDX stammt.

use crate::tr;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Bytes als Hex-Text in JSON (kompakt, auch für große Blöcke).
mod hexbytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(d: &[u8], s: S) -> Result<S::Ok, S::Error> {
        let mut t = String::with_capacity(d.len() * 2);
        for b in d {
            t.push_str(&format!("{b:02x}"));
        }
        s.serialize_str(&t)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let t = String::deserialize(d)?;
        if !t.len().is_multiple_of(2) || !t.is_ascii() {
            return Err(serde::de::Error::custom("Hex-Text ungültig"));
        }
        (0..t.len()).step_by(2).map(|i| u8::from_str_radix(&t[i..i + 2], 16).map_err(serde::de::Error::custom)).collect()
    }
}

/// Zielsteuergerät und erwartete Versionen.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ziel {
    pub tx: u16,
    pub rx: u16,
    pub teilenummer: Option<String>,
    pub hardware: Option<String>,
    /// Softwarestände, auf die der Plan passt
    pub software_vorher: Vec<String>,
    pub software_neu: Option<String>,
}

/// Prüfsumme eines Blocks (aus der Beschreibung übernommen).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Pruefsumme {
    Crc32(u32),
    Crc16(u16),
    Roh(Vec<u8>),
}

/// Ein zusammenhängender Datenbereich.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub adresse: u32,
    #[serde(with = "hexbytes")]
    pub daten: Vec<u8>,
    /// Datenformat-Kennung (Kompression/Verschlüsselung), 0 = unverändert
    pub format: u8,
    /// Zu löschender Bereich als (Start, Ende) — Ende ausschließlich
    pub loeschen: Option<(u32, u32)>,
    pub pruefsumme: Option<Pruefsumme>,
}

impl Block {
    /// Erste Adresse hinter dem Block.
    pub fn ende(&self) -> u64 {
        self.adresse as u64 + self.daten.len() as u64
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VerfahrenArt {
    Sa2,
}

/// Freischaltung (Security Access) vor dem Schreiben.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Freischaltung {
    Keine,
    /// Die Quelle verlangt eine Freischaltung, deren Verfahren nicht bekannt ist —
    /// der Plan ist nicht ausführbar.
    Unbekannt,
    Verfahren { stufe: u8, art: VerfahrenArt, daten: Vec<u8> },
}

/// Routinen-IDs (UDS 0x31) für die einzelnen Schritte. Standard (auch für ODX-Pläne und
/// Beschreibungen ohne `[routinen]`): Löschen 0xFF00 und Abhängigkeiten 0xFF01 nach ISO 14229,
/// Speicher prüfen 0x0202 (gängige VW-Praxis; Annahme, siehe „Bekannte Grenzen“).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Routinen {
    pub vorbedingungen: Option<u16>,
    pub loeschen: u16,
    pub pruefen: Option<u16>,
    pub abhaengigkeiten: Option<u16>,
    pub fingerprint: Option<u16>,
}

impl Default for Routinen {
    fn default() -> Self {
        Self { vorbedingungen: None, loeschen: 0xFF00, pruefen: Some(0x0202), abhaengigkeiten: Some(0xFF01), fingerprint: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateiFormat {
    Bin,
    IntelHex,
    S19,
    Odx,
    Pdx,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quelle {
    Frei,
    Hersteller,
}

/// Woher der Plan stammt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Herkunft {
    pub datei: PathBuf,
    pub format: DateiFormat,
    /// SHA-256 der Quelldatei als Hex
    pub sha256: String,
    pub quelle: Quelle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlashPlan {
    pub ziel: Ziel,
    pub bloecke: Vec<Block>,
    pub freischaltung: Freischaltung,
    pub routinen: Routinen,
    pub herkunft: Herkunft,
}

impl FlashPlan {
    /// Summe aller Datenbytes.
    pub fn gesamt_bytes(&self) -> usize {
        self.bloecke.iter().map(|b| b.daten.len()).sum()
    }

    /// Findet Mängel in den Daten selbst (leer, überlappend, außerhalb des
    /// Löschbereichs). Leere Liste = Daten in Ordnung.
    pub fn pruefen_datei(&self) -> Vec<String> {
        let mut m = Vec::new();
        if self.bloecke.is_empty() {
            m.push(tr!("Die Datei enthält keine Daten."));
        }
        for (i, b) in self.bloecke.iter().enumerate() {
            if b.daten.is_empty() {
                m.push(tr!("Block {n} ist leer.", n = i + 1));
            }
            if let Some((von, bis)) = b.loeschen {
                if (b.adresse as u64) < von as u64 || b.ende() > bis as u64 {
                    m.push(tr!(
                        "Block {n} (0x{a}) liegt nicht im Löschbereich.",
                        n = i + 1,
                        a = format!("{:X}", b.adresse)
                    ));
                }
            }
        }
        // Gemischt (manche Blöcke mit, manche ohne Löschbereich): ein Löschen ohne Bereich kann
        // „alles“ heißen und die Blöcke mit Bereich treffen — nicht eindeutig, also nicht bereit.
        if self.bloecke.len() > 1 && self.bloecke.iter().any(|b| b.loeschen.is_some()) && self.bloecke.iter().any(|b| b.loeschen.is_none()) {
            m.push(tr!("Manche Blöcke haben einen Löschbereich, andere nicht — bitte für alle angeben."));
        }
        for (i, a) in self.bloecke.iter().enumerate() {
            for (j, b) in self.bloecke.iter().enumerate().skip(i + 1) {
                if !a.daten.is_empty() && !b.daten.is_empty() && (a.adresse as u64) < b.ende() && (b.adresse as u64) < a.ende() {
                    m.push(tr!("Block {a} und Block {b} überlappen sich.", a = i + 1, b = j + 1));
                }
            }
        }
        m
    }

    /// Zielgerät festlegen. Ein Plan ohne eigenes Ziel (ODX/PDX: die Datei nennt keine
    /// CAN-IDs, `tx`/`rx` = 0) bekommt `tx`/`rx` hier gesetzt — beide Pflicht, nie geraten.
    /// Ein Plan mit Ziel wird nur bestätigt: abweichende Angaben sind ein Fehler.
    pub fn ziel_festlegen(&mut self, tx: u16, rx: Option<u16>) -> Result<()> {
        if self.ziel.tx == 0 && self.ziel.rx == 0 {
            let Some(rx) = rx.filter(|r| *r != 0) else {
                bail!("{}", tr!("Die Datei nennt kein Steuergerät — bitte Anfrage- und Antwort-ID angeben (--geraet, --rx)."));
            };
            if tx == 0 {
                bail!("{}", tr!("Anfrage-ID 0 ist kein Steuergerät."));
            }
            self.ziel.tx = tx;
            self.ziel.rx = rx;
            return Ok(());
        }
        if self.ziel.tx != tx || rx.is_some_and(|r| r != self.ziel.rx) {
            bail!(
                "{}",
                tr!("Der Plan gilt für {a} → {b}, nicht für das angegebene Gerät.", a = format!("{:#05x}", self.ziel.tx), b = format!("{:#05x}", self.ziel.rx))
            );
        }
        Ok(())
    }

    /// Ob der Plan so geschrieben werden darf (Ziel bekannt, Daten in Ordnung, Freischaltverfahren bekannt).
    pub fn ausfuehrbar(&self) -> Result<()> {
        if self.ziel.tx == 0 || self.ziel.rx == 0 {
            bail!("{}", tr!("Kein Steuergerät festgelegt (Anfrage-/Antwort-ID fehlen) — der Plan kann nicht ausgeführt werden."));
        }
        if self.freischaltung == Freischaltung::Unbekannt {
            bail!("{}", tr!("Das Freischaltverfahren der Datei ist unbekannt — der Plan kann nicht ausgeführt werden."));
        }
        let m = self.pruefen_datei();
        if !m.is_empty() {
            bail!("{}", m.join(" "));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(tx: u16, rx: u16) -> FlashPlan {
        FlashPlan {
            ziel: Ziel { tx, rx, ..Default::default() },
            bloecke: vec![Block { adresse: 0x1000, daten: vec![1, 2, 3], format: 0, loeschen: None, pruefsumme: None }],
            freischaltung: Freischaltung::Keine,
            routinen: Routinen::default(),
            herkunft: Herkunft { datei: PathBuf::new(), format: DateiFormat::Odx, sha256: String::new(), quelle: Quelle::Hersteller },
        }
    }

    #[test]
    fn ohne_ziel_nicht_ausfuehrbar() {
        assert!(plan(0, 0).ausfuehrbar().is_err(), "Adresse 0 nie ansprechen");
        assert!(plan(0x7E5, 0).ausfuehrbar().is_err());
        assert!(plan(0, 0x7ED).ausfuehrbar().is_err());
        assert!(plan(0x7E5, 0x7ED).ausfuehrbar().is_ok());
    }

    #[test]
    fn ziel_festlegen_nur_wenn_offen() {
        let mut p = plan(0, 0);
        assert!(p.ziel_festlegen(0x7E5, None).is_err(), "ohne Antwort-ID nicht raten");
        assert!(p.ziel_festlegen(0, Some(0x7ED)).is_err());
        p.ziel_festlegen(0x7E5, Some(0x7ED)).unwrap();
        assert_eq!((p.ziel.tx, p.ziel.rx), (0x7E5, 0x7ED));
        assert!(p.ausfuehrbar().is_ok());
        // Plan mit eigenem Ziel: nur bestätigen, nie umbiegen
        let mut q = plan(0x7E5, 0x7ED);
        q.ziel_festlegen(0x7E5, None).unwrap();
        q.ziel_festlegen(0x7E5, Some(0x7ED)).unwrap();
        assert!(q.ziel_festlegen(0x7E0, None).is_err());
        assert!(q.ziel_festlegen(0x7E5, Some(0x7E8)).is_err());
        assert_eq!((q.ziel.tx, q.ziel.rx), (0x7E5, 0x7ED));
    }

    #[test]
    fn loeschbereich_gemischt_nicht_bereit() {
        let mut p = plan(0x7E5, 0x7ED);
        p.bloecke.push(Block { adresse: 0x2000, daten: vec![4, 5], format: 0, loeschen: Some((0x2000, 0x3000)), pruefsumme: None });
        assert!(!p.pruefen_datei().is_empty(), "ein Block mit, einer ohne Bereich");
        p.bloecke[0].loeschen = Some((0x1000, 0x2000));
        assert!(p.pruefen_datei().is_empty(), "{:?}", p.pruefen_datei());
    }

    #[test]
    fn standard_routinen_nach_iso() {
        let r = Routinen::default();
        assert_eq!(r.loeschen, 0xFF00);
        assert_eq!(r.abhaengigkeiten, Some(0xFF01));
        assert_eq!(r.pruefen, Some(0x0202), "Prüfsumme am Gerät gehört zu jedem Lauf");
        // Beschreibung mit nur einem Feld: der Rest bleibt beim Standard
        let t: Routinen = toml::from_str("fingerprint = 0xF15A").unwrap();
        assert_eq!((t.loeschen, t.pruefen, t.abhaengigkeiten, t.fingerprint), (0xFF00, Some(0x0202), Some(0xFF01), Some(0xF15A)));
    }
}
