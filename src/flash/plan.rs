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

/// Routinen-IDs (UDS 0x31) für die einzelnen Schritte.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Routinen {
    pub vorbedingungen: Option<u16>,
    pub loeschen: u16,
    pub pruefen: Option<u16>,
    pub abhaengigkeiten: Option<u16>,
    pub fingerprint: Option<u16>,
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
        for (i, a) in self.bloecke.iter().enumerate() {
            for (j, b) in self.bloecke.iter().enumerate().skip(i + 1) {
                if !a.daten.is_empty() && !b.daten.is_empty() && (a.adresse as u64) < b.ende() && (b.adresse as u64) < a.ende() {
                    m.push(tr!("Block {a} und Block {b} überlappen sich.", a = i + 1, b = j + 1));
                }
            }
        }
        m
    }

    /// Ob der Plan so geschrieben werden darf (Daten in Ordnung, Freischaltverfahren bekannt).
    pub fn ausfuehrbar(&self) -> Result<()> {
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
