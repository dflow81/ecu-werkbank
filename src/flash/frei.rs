//! Freie Dateiformate (BIN, Intel-HEX, Motorola-S19) und die
//! `<datei>.flash.toml`-Beschreibung, die Ziel und Ablauf festlegt.

use super::plan::*;
use crate::tr;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

fn hexbyte(s: &str) -> Result<u8> {
    u8::from_str_radix(s, 16).map_err(|_| anyhow::anyhow!(tr!("Ungültige Hexzahl „{s}“.", s = s)))
}

pub(crate) fn hexbytes(s: &str) -> Result<Vec<u8>> {
    if !s.is_ascii() || !s.len().is_multiple_of(2) {
        bail!(tr!("Ungültige Hexzeile."));
    }
    (0..s.len()).step_by(2).map(|i| hexbyte(&s[i..i + 2])).collect()
}

/// Fügt einen Datensatz an; schließt er direkt an den letzten Bereich an,
/// wird er mit ihm verbunden (Überlappungen bleiben getrennt sichtbar).
fn anfuegen(bereiche: &mut Vec<(u32, Vec<u8>)>, adr: u32, daten: &[u8]) {
    if daten.is_empty() {
        return;
    }
    if let Some((a, d)) = bereiche.last_mut() {
        if *a as u64 + d.len() as u64 == adr as u64 {
            d.extend_from_slice(daten);
            return;
        }
    }
    bereiche.push((adr, daten.to_vec()));
}

/// Liest Intel-HEX (Typen 00, 01, 02, 04; 03/05 werden ignoriert).
pub fn intel_hex(text: &str) -> Result<Vec<(u32, Vec<u8>)>> {
    let mut bereiche = Vec::new();
    let mut basis: u32 = 0;
    for (nr, zeile) in text.lines().enumerate() {
        let z = zeile.trim();
        if z.is_empty() {
            continue;
        }
        let fehler = |was: &str| anyhow::anyhow!(tr!("HEX Zeile {n}: {w}", n = nr + 1, w = was));
        let Some(rest) = z.strip_prefix(':') else {
            return Err(fehler(&tr!("beginnt nicht mit „:“")));
        };
        let b = hexbytes(rest).map_err(|e| fehler(&e.to_string()))?;
        if b.len() < 5 || b.len() != b[0] as usize + 5 {
            return Err(fehler(&tr!("falsche Länge")));
        }
        if b.iter().fold(0u8, |s, x| s.wrapping_add(*x)) != 0 {
            return Err(fehler(&tr!("Prüfsumme stimmt nicht")));
        }
        let adr = u16::from_be_bytes([b[1], b[2]]) as u32;
        let daten = &b[4..b.len() - 1];
        match b[3] {
            0x00 => anfuegen(&mut bereiche, basis.wrapping_add(adr), daten),
            0x01 => break,
            0x02 | 0x04 if daten.len() != 2 => return Err(fehler(&tr!("falsche Länge"))),
            0x02 => basis = (u16::from_be_bytes([daten[0], daten[1]]) as u32) << 4,
            0x04 => basis = (u16::from_be_bytes([daten[0], daten[1]]) as u32) << 16,
            _ => {}
        }
    }
    Ok(bereiche)
}

/// Liest Motorola-S-Records (S0, S1–S3 Daten, S5/S6 Zähler, S7–S9 Ende).
pub fn s19(text: &str) -> Result<Vec<(u32, Vec<u8>)>> {
    let mut bereiche = Vec::new();
    for (nr, zeile) in text.lines().enumerate() {
        let z = zeile.trim();
        if z.is_empty() {
            continue;
        }
        let fehler = |was: &str| anyhow::anyhow!(tr!("S-Record Zeile {n}: {w}", n = nr + 1, w = was));
        let Some(rest) = z.strip_prefix('S').or_else(|| z.strip_prefix('s')) else {
            return Err(fehler(&tr!("beginnt nicht mit „S“")));
        };
        let art = rest.chars().next().unwrap_or(' ');
        let b = hexbytes(rest.get(1..).unwrap_or("")).map_err(|e| fehler(&e.to_string()))?;
        if b.len() < 2 || b.len() != b[0] as usize + 1 {
            return Err(fehler(&tr!("falsche Länge")));
        }
        let summe = b[..b.len() - 1].iter().fold(0u8, |s, x| s.wrapping_add(*x));
        if !summe != b[b.len() - 1] {
            return Err(fehler(&tr!("Prüfsumme stimmt nicht")));
        }
        let alen = match art {
            '1' => 2,
            '2' => 3,
            '3' => 4,
            '7' | '8' | '9' => break,
            _ => continue,
        };
        if b.len() < 2 + alen {
            return Err(fehler(&tr!("falsche Länge")));
        }
        let adr = b[1..1 + alen].iter().fold(0u32, |a, x| (a << 8) | *x as u32);
        anfuegen(&mut bereiche, adr, &b[1 + alen..b.len() - 1]);
    }
    Ok(bereiche)
}

/// Freischaltung in der Beschreibung.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FreischaltungBeschr {
    pub stufe: u8,
    /// Hex-Text der Verfahrensdaten
    pub daten: String,
}

/// Inhalt der `<datei>.flash.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Beschreibung {
    pub tx: u16,
    pub rx: u16,
    /// Nur für BIN: Adresse des ersten Bytes
    pub startadresse: Option<u32>,
    /// Löschbereich (Start, Ende ausschließlich)
    pub loeschen: Option<(u32, u32)>,
    pub teilenummer: Option<String>,
    pub hardware: Option<String>,
    pub software_vorher: Vec<String>,
    pub software_neu: Option<String>,
    pub freischaltung: Option<FreischaltungBeschr>,
    pub routinen: Option<Routinen>,
}

impl Beschreibung {
    pub fn speichern(&self, pfad: &Path) -> Result<()> {
        let t = toml::to_string_pretty(self)?;
        std::fs::write(pfad, t).with_context(|| tr!("Schreiben von {p} fehlgeschlagen", p = pfad.display()))
    }

    pub fn laden(pfad: &Path) -> Result<Self> {
        let t = std::fs::read_to_string(pfad).with_context(|| tr!("Lesen von {p} fehlgeschlagen", p = pfad.display()))?;
        toml::from_str(&t).with_context(|| tr!("Ungültige Beschreibung {p}", p = pfad.display()))
    }
}

/// `<datei>.flash.toml` neben der Datei.
pub fn beschreibung_pfad(datei: &Path) -> PathBuf {
    let mut s = datei.as_os_str().to_owned();
    s.push(".flash.toml");
    PathBuf::from(s)
}

fn format_von(datei: &Path) -> Option<DateiFormat> {
    let e = datei.extension()?.to_str()?.to_lowercase();
    Some(match e.as_str() {
        "bin" => DateiFormat::Bin,
        "hex" | "ihx" => DateiFormat::IntelHex,
        "s19" | "s28" | "s37" | "srec" | "mot" => DateiFormat::S19,
        "odx" => DateiFormat::Odx,
        "pdx" => DateiFormat::Pdx,
        _ => return None,
    })
}

fn hex_text(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Baut den Plan aus einer freien Datei und ihrer Beschreibung.
pub fn plan_aus_frei(datei: &Path, b: &Beschreibung) -> Result<FlashPlan> {
    let format = format_von(datei).filter(|f| matches!(f, DateiFormat::Bin | DateiFormat::IntelHex | DateiFormat::S19));
    let Some(format) = format else {
        bail!(tr!("Unbekanntes Dateiformat: {p}", p = datei.display()));
    };
    let roh = std::fs::read(datei).with_context(|| tr!("Lesen von {p} fehlgeschlagen", p = datei.display()))?;
    let bereiche = match format {
        DateiFormat::Bin => {
            let Some(start) = b.startadresse else {
                bail!(tr!("Für eine BIN-Datei fehlt die Startadresse in der Beschreibung."));
            };
            vec![(start, roh.clone())]
        }
        _ => {
            let text = String::from_utf8_lossy(&roh);
            if format == DateiFormat::IntelHex {
                intel_hex(&text)?
            } else {
                s19(&text)?
            }
        }
    };
    let freischaltung = match &b.freischaltung {
        None => Freischaltung::Keine,
        Some(f) => Freischaltung::Verfahren { stufe: f.stufe, art: VerfahrenArt::Sa2, daten: hexbytes(f.daten.trim())? },
    };
    Ok(FlashPlan {
        ziel: Ziel {
            tx: b.tx,
            rx: b.rx,
            teilenummer: b.teilenummer.clone(),
            hardware: b.hardware.clone(),
            software_vorher: b.software_vorher.clone(),
            software_neu: b.software_neu.clone(),
        },
        bloecke: bereiche
            .into_iter()
            .map(|(adresse, daten)| Block { adresse, daten, format: 0, loeschen: b.loeschen, pruefsumme: None })
            .collect(),
        freischaltung,
        routinen: b.routinen.clone().unwrap_or_default(),
        herkunft: Herkunft {
            datei: datei.to_path_buf(),
            format,
            sha256: hex_text(&crate::update::sha256(&roh)),
            quelle: Quelle::Frei,
        },
    })
}

/// Lädt eine Flash-Datei und erkennt das Format. Freie Formate brauchen
/// eine `.flash.toml`-Beschreibung daneben.
pub fn laden(datei: &Path) -> Result<FlashPlan> {
    match format_von(datei) {
        Some(DateiFormat::Odx | DateiFormat::Pdx) => bail!(tr!("ODX/PDX wird noch nicht unterstützt.")),
        Some(_) => {}
        None => bail!(tr!("Unbekanntes Dateiformat: {p}", p = datei.display())),
    }
    let bp = beschreibung_pfad(datei);
    if !bp.exists() {
        bail!(tr!(
            "Für freie Dateien wird eine Beschreibung gebraucht: {p} fehlt (Ziel-Adressen tx/rx, bei BIN die Startadresse).",
            p = bp.display()
        ));
    }
    plan_aus_frei(datei, &Beschreibung::laden(&bp)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ihex(adr: u16, typ: u8, daten: &[u8]) -> String {
        let mut b = vec![daten.len() as u8, (adr >> 8) as u8, adr as u8, typ];
        b.extend_from_slice(daten);
        let s = b.iter().fold(0u8, |s, x| s.wrapping_add(*x));
        b.push(0u8.wrapping_sub(s));
        format!(":{}\n", hex_text(&b).to_uppercase())
    }

    fn srec(art: char, alen: usize, adr: u32, daten: &[u8]) -> String {
        let mut b = vec![(alen + daten.len() + 1) as u8];
        b.extend_from_slice(&adr.to_be_bytes()[4 - alen..]);
        b.extend_from_slice(daten);
        let s = b.iter().fold(0u8, |s, x| s.wrapping_add(*x));
        b.push(!s);
        format!("S{art}{}\n", hex_text(&b).to_uppercase())
    }

    fn plan(bloecke: Vec<Block>) -> FlashPlan {
        FlashPlan {
            ziel: Ziel { tx: 0x7E5, rx: 0x7ED, ..Default::default() },
            bloecke,
            freischaltung: Freischaltung::Keine,
            routinen: Routinen::default(),
            herkunft: Herkunft { datei: PathBuf::new(), format: DateiFormat::Bin, sha256: String::new(), quelle: Quelle::Frei },
        }
    }

    fn block(adresse: u32, n: usize, loeschen: Option<(u32, u32)>) -> Block {
        Block { adresse, daten: vec![0xAA; n], format: 0, loeschen, pruefsumme: None }
    }

    #[test]
    fn hex_mit_erweiterter_adresse() {
        let t = format!("{}{}{}", ihex(0, 4, &[0, 1]), ihex(0, 0, &[1, 2, 3]), ihex(0, 1, &[]));
        assert_eq!(intel_hex(&t).unwrap(), vec![(0x0001_0000, vec![1, 2, 3])]);
        let schlecht = t.replacen("010203", "010204", 1);
        assert!(intel_hex(&schlecht).is_err());
    }

    #[test]
    fn s19_gemischt_s1_s3() {
        let t = format!(
            "{}{}{}{}",
            srec('0', 2, 0, b"hi"),
            srec('1', 2, 0x1000, &[1, 2]),
            srec('3', 4, 0x0002_0000, &[3, 4]),
            srec('7', 4, 0, &[])
        );
        assert_eq!(s19(&t).unwrap(), vec![(0x1000, vec![1, 2]), (0x0002_0000, vec![3, 4])]);
        let t9 = format!("{}{}", srec('1', 2, 0x10, &[9]), srec('9', 2, 0, &[]));
        assert_eq!(s19(&t9).unwrap(), vec![(0x10, vec![9])]);
    }

    #[test]
    fn bin_braucht_startadresse() {
        let d = std::env::temp_dir().join(format!("flash_bin_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("a.bin");
        std::fs::write(&f, [1, 2, 3]).unwrap();
        let e = plan_aus_frei(&f, &Beschreibung::default()).unwrap_err().to_string();
        assert!(e.contains("Startadresse"), "{e}");
        let b = Beschreibung { startadresse: Some(0x8000), ..Default::default() };
        assert_eq!(plan_aus_frei(&f, &b).unwrap().bloecke[0].adresse, 0x8000);
        assert!(laden(&f).unwrap_err().to_string().contains("Beschreibung"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ueberlappung_ist_nicht_bereit() {
        let p = plan(vec![block(0x1000, 0x100, None), block(0x10F0, 0x100, None)]);
        assert!(!p.pruefen_datei().is_empty());
        assert!(p.ausfuehrbar().is_err());
        assert!(plan(vec![block(0x1000, 0x100, None), block(0x1100, 0x10, None)]).ausfuehrbar().is_ok());
    }

    #[test]
    fn block_ausserhalb_loeschbereich() {
        let p = plan(vec![block(0x1000, 0x100, Some((0x1000, 0x1080)))]);
        assert!(!p.pruefen_datei().is_empty());
        assert!(p.ausfuehrbar().is_err());
        assert!(plan(vec![block(0x1000, 0x100, Some((0x1000, 0x1100)))]).ausfuehrbar().is_ok());
    }

    #[test]
    fn beschreibung_rundreise() {
        let d = std::env::temp_dir().join(format!("flash_rr_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("x.bin");
        let inhalt = [9u8, 8, 7, 6];
        std::fs::write(&f, inhalt).unwrap();
        let b = Beschreibung {
            tx: 0x7E0,
            rx: 0x7E8,
            startadresse: Some(0x8000),
            loeschen: Some((0x8000, 0x9000)),
            teilenummer: Some("1K0907115".into()),
            hardware: Some("H01".into()),
            software_vorher: vec!["0001".into()],
            software_neu: Some("0002".into()),
            freischaltung: Some(FreischaltungBeschr { stufe: 3, daten: "a1b2".into() }),
            routinen: Some(Routinen { loeschen: 0xFF00, pruefen: Some(0x0202), ..Default::default() }),
        };
        let bp = beschreibung_pfad(&f);
        assert!(bp.to_string_lossy().ends_with("x.bin.flash.toml"));
        b.speichern(&bp).unwrap();
        assert_eq!(Beschreibung::laden(&bp).unwrap(), b);
        let p = laden(&f).unwrap();
        assert_eq!(p.herkunft.sha256, hex_text(&crate::update::sha256(&inhalt)));
        assert_eq!(p.herkunft.sha256.len(), 64);
        assert_eq!(p.ziel.tx, 0x7E0);
        assert_eq!(p.gesamt_bytes(), 4);
        assert_eq!(p.freischaltung, Freischaltung::Verfahren { stufe: 3, art: VerfahrenArt::Sa2, daten: vec![0xA1, 0xB2] });
        assert!(p.ausfuehrbar().is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }
}
