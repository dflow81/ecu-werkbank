//! Firmenkopf für Berichte (Werkstattbetrieb): Name, Anschrift, Telefon,
//! E-Mail und Logo. Ist er eingetragen, steht er oben auf jeder PDF-Seite
//! (Seite 1 im Titelbalken). Gespeichert in `<Datenordner>/firmenkopf.toml`
//! (Logo als Base64, damit es mit in die Datensicherung kommt).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Firmenkopf {
    pub name: String,
    pub adresse: String,
    pub telefon: String,
    pub email: String,
    /// freie Zusatzzeile, z. B. Meisterbetrieb, USt-IdNr.
    pub zusatz: String,
    /// Firmenlogo (PNG oder JPG) als Base64
    #[serde(skip_serializing_if = "String::is_empty")]
    pub logo: String,
    /// Werkstattcode zum Schreiben (Betriebsnummer/Importeur/Gerätenummer),
    /// siehe `kwp::werkstattcode` — erscheint nicht im Bericht
    #[serde(skip_serializing_if = "String::is_empty")]
    pub werkstattcode: String,
    /// Hausfarbe der Berichte als „#RRGGBB“ (Titelbalken, Überschriften);
    /// leer = Standardblau
    #[serde(skip_serializing_if = "String::is_empty")]
    pub farbe: String,
}

/// Größtes erlaubtes Logo (Datei), damit Berichte klein bleiben.
pub const LOGO_MAX_BYTES: usize = 2 * 1024 * 1024;
/// Größte Logo-Datei, die angenommen wird (PNG wird danach verkleinert).
pub const LOGO_MAX_DATEI: usize = 30 * 1024 * 1024;
/// PNG-Logos werden höchstens so groß gespeichert (Breite, Höhe in Pixeln).
pub const LOGO_MAX_PIXEL: (u32, u32) = (800, 400);

impl Firmenkopf {
    pub fn ist_leer(&self) -> bool {
        [&self.name, &self.adresse, &self.telefon, &self.email, &self.zusatz, &self.logo].iter().all(|s| s.trim().is_empty())
    }

    /// Zeilen für den Kopf: Name, Anschrift, „Tel. … · Mail“, Zusatz (leere fallen weg).
    pub fn zeilen(&self) -> Vec<String> {
        let tel = if self.telefon.trim().is_empty() { String::new() } else { crate::tr!("Tel. {a}", a = self.telefon.trim()) };
        let kontakt = [tel.as_str(), self.email.trim()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
        [self.name.trim().to_string(), self.adresse.trim().to_string(), kontakt, self.zusatz.trim().to_string()].into_iter().filter(|s| !s.is_empty()).collect()
    }

    /// Logo aus einer Datei übernehmen (PNG oder JPG; wird geprüft). Große
    /// PNG werden auf höchstens [`LOGO_MAX_PIXEL`] verkleinert — für den
    /// Berichtskopf reicht das, und Fahrzeug-Datenbank und PDFs bleiben klein.
    pub fn logo_setzen(&mut self, roh: &[u8]) -> Result<crate::bild::Bild> {
        if roh.len() > LOGO_MAX_DATEI {
            anyhow::bail!(crate::tr!("Logo-Datei zu groß ({a} MB) — bitte höchstens 30 MB.", a = roh.len() / (1024 * 1024)));
        }
        let roh = if roh.starts_with(b"\x89PNG\r\n\x1a\n") { crate::bild::png_verkleinern(roh, LOGO_MAX_PIXEL.0, LOGO_MAX_PIXEL.1)? } else { roh.to_vec() };
        if roh.len() > LOGO_MAX_BYTES {
            anyhow::bail!(crate::tr!("Logo zu groß ({a} KB) — bitte höchstens 2 MB, am besten unter 300 KB. Große Bilder am besten als PNG wählen, die werden automatisch verkleinert.", a = roh.len() / 1024));
        }
        let b = crate::bild::Bild::lesen(&roh)?;
        self.logo = crate::bild::base64(&roh);
        Ok(b)
    }

    /// Kräftigste Farbe des Logos (nur PNG), als Vorschlag für die Hausfarbe.
    pub fn logo_farbe(&self) -> Option<(f32, f32, f32)> {
        let roh = crate::bild::base64_lesen(&self.logo).ok()?;
        crate::bild::hauptfarbe(&roh).ok().flatten()
    }

    /// Das gespeicherte Logo als Bild (None ohne Logo oder wenn es unlesbar ist).
    pub fn logo_bild(&self) -> Option<crate::bild::Bild> {
        if self.logo.trim().is_empty() {
            return None;
        }
        crate::bild::base64_lesen(&self.logo).ok().and_then(|r| crate::bild::Bild::lesen(&r).ok())
    }

    /// Alles in einer Zeile: „Name · Adresse · Tel. … · Mail · Zusatz“.
    pub fn zeile(&self) -> String {
        let tel = if self.telefon.trim().is_empty() { String::new() } else { crate::tr!("Tel. {a}", a = self.telefon.trim()) };
        [self.name.trim(), self.adresse.trim(), tel.as_str(), self.email.trim(), self.zusatz.trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ")
    }
}

pub fn pfad() -> PathBuf {
    crate::history::data_dir().join("firmenkopf.toml")
}

/// Gespeicherten Firmenkopf lesen (leer, wenn keiner da ist).
pub fn laden() -> Firmenkopf {
    crate::ablage::lesen(pfad()).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
}

/// Speichern; ein leerer Firmenkopf löscht die Datei.
pub fn speichern(f: &Firmenkopf) -> Result<()> {
    let p = pfad();
    if f.ist_leer() && f.werkstattcode.trim().is_empty() && f.farbe.trim().is_empty() {
        if crate::ablage::existiert(&p) {
            crate::ablage::entfernen(&p)?;
        }
        return Ok(());
    }
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    crate::ablage::schreiben(&p, toml::to_string(f)?).with_context(|| crate::tr!("{a} schreiben", a = p.display()))
}

/// Firmenkopf für PDFs, falls einer eingetragen ist.
pub fn fuer_pdf() -> Option<Firmenkopf> {
    let f = laden();
    (!f.ist_leer()).then_some(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zeile_ohne_leere_teile() {
        let f = Firmenkopf { name: "Kfz Muster".into(), telefon: " 0123 456 ".into(), ..Default::default() };
        assert_eq!(f.zeile(), "Kfz Muster  ·  Tel. 0123 456");
        assert!(Firmenkopf::default().ist_leer());
        assert!(!f.ist_leer());
    }

    #[test]
    fn kopf_oben_im_pdf_mit_logo() {
        let mut d = crate::pdf::Doc::new();
        d.new_page();
        d.banner((0.1, 0.3, 0.5));
        d.new_page();
        let mut f = Firmenkopf { name: "Kfz Muster".into(), adresse: "Hauptstr. 1".into(), ..Default::default() };
        let mit = String::from_utf8_lossy(&d.to_bytes_mit("t", Some(&f))).to_string();
        assert_eq!(mit.matches("(Kfz Muster) Tj").count(), 2, "auf jeder Seite");
        // oben: Seite 1 im Titelbalken (weiß), Folgeseiten über dem Inhalt
        assert!(mit.contains("1.00 1.00 1.00 rg /F2 10.0 Tf"), "Seite 1 weiß im Balken");
        assert!(!mit.contains(" 28.0 Td (Kfz"), "nicht mehr in der Fußzeile");
        assert!(!mit.contains("/XObject"));
        // mit Logo (PNG 2×1, RGB)
        let png = {
            let roh = [0u8, 255, 0, 0, 0, 0, 255];
            let chunk = |t: &[u8], d: &[u8]| {
                let mut v = (d.len() as u32).to_be_bytes().to_vec();
                v.extend_from_slice(t);
                v.extend_from_slice(d);
                v.extend_from_slice(&[0; 4]);
                v
            };
            let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
            p.extend(chunk(b"IHDR", &[0, 0, 0, 2, 0, 0, 0, 1, 8, 2, 0, 0, 0]));
            p.extend(chunk(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&roh, 6)));
            p.extend(chunk(b"IEND", &[]));
            p
        };
        f.logo_setzen(&png).unwrap();
        let mit = String::from_utf8_lossy(&d.to_bytes_mit("t", Some(&f))).to_string();
        assert!(mit.contains("/XObject << /Logo"), "Logo eingebunden");
        assert_eq!(mit.matches("/Logo Do").count(), 2, "Logo auf jeder Seite");
        assert!(f.logo_setzen(b"kein bild").is_err());
        let ohne = String::from_utf8_lossy(&d.to_bytes_mit("t", None)).to_string();
        assert!(!ohne.contains("Kfz Muster"));
    }

    #[test]
    fn hausfarbe_balken_und_lesbare_schrift() {
        use crate::pdf::{farbe_lesen, farbe_text, Farben, STANDARD_AKZENT};
        assert_eq!(farbe_lesen("#1A5290"), Some((26.0 / 255.0, 82.0 / 255.0, 144.0 / 255.0)));
        assert_eq!(farbe_lesen("ff0000"), Some((1.0, 0.0, 0.0)));
        assert!(farbe_lesen("blau").is_none() && farbe_lesen("#12345").is_none());
        assert_eq!(farbe_text(farbe_lesen("#1a5290").unwrap()), "#1A5290");
        // dunkle Farbe: weiße Schrift, Überschrift = Hausfarbe
        let dunkel = Farben::aus(STANDARD_AKZENT);
        assert_eq!((dunkel.balken_text, dunkel.ueberschrift), ((1.0, 1.0, 1.0), STANDARD_AKZENT));
        // helle Farbe (Gelb): dunkle Schrift im Balken, Überschrift abgedunkelt
        let gelb = Farben::aus((1.0, 0.85, 0.1));
        assert!(crate::pdf::helligkeit(gelb.balken_text) < 0.2 && crate::pdf::helligkeit(gelb.ueberschrift) < 0.6);
        assert!(crate::pdf::helligkeit(gelb.hell) > 0.9, "Streifen bleibt hell");
        // der Firmenkopf im gelben Balken ist dunkel geschrieben
        let mut d = crate::pdf::Doc::new();
        d.new_page();
        d.titel_balken(&gelb, "Titel", "Unterzeile");
        let f = Firmenkopf { name: "Kfz Muster".into(), ..Default::default() };
        let pdf = String::from_utf8_lossy(&d.to_bytes_mit("t", Some(&f))).to_string();
        assert!(pdf.contains("0.08 0.08 0.08 rg /F2 10.0 Tf"), "dunkle Schrift im hellen Balken");
        assert!(pdf.contains("1.00 0.85 0.10 rg 0.0 772.0 595.0 70.0 re f"), "Balken in der Hausfarbe");
    }

    #[test]
    fn nur_hausfarbe_wird_gespeichert() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("ecuwb-farbe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("VAG_DATA_DIR", &dir);
        speichern(&Firmenkopf { farbe: "#AA0000".into(), ..Default::default() }).unwrap();
        assert_eq!(laden().farbe, "#AA0000");
        assert_eq!(crate::pdf::farben().akzent, (170.0 / 255.0, 0.0, 0.0));
        speichern(&Firmenkopf::default()).unwrap();
        assert_eq!(crate::pdf::farben().akzent, crate::pdf::STANDARD_AKZENT);
        std::env::remove_var("VAG_DATA_DIR");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
