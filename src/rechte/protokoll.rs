//! Protokoll der Eingriffe: wer hat wann was an welchem Steuergerät geschrieben.
//!
//! Je Fahrzeug `…/fahrzeuge/<Schlüssel>/eingriffe.jsonl`, ohne bekanntes Fahrzeug
//! `<Datenordner>/eingriffe-ohne-fahrzeug.jsonl`. Es wird nur angehängt.
//!
//! Zu einem Eingriff gibt es zwei Zeilen mit derselben `id`: beim Holen der
//! Freigabe („begonnen“, beweist auch, dass das Protokoll schreibbar ist) und
//! beim Ende (Ergebnis). Bricht das Programm mitten im Schreiben ab, bleibt
//! „begonnen“ stehen.

use super::{Aktion, Stufe};
use crate::tr;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Art {
    /// Freigegebener Eingriff
    Eingriff,
    /// Gesperrter Versuch (Stufe reicht nicht, oder Schreiben ohne Freigabe)
    Gesperrt,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Eintrag {
    /// Gleiche id für Beginn und Ende eines Eingriffs
    pub id: u64,
    /// Unix-Zeit in Sekunden
    pub zeit: u64,
    /// Lokale Zeit zum Anzeigen („TT.MM.JJJJ HH:MM“)
    pub anzeige: String,
    pub name: String,
    pub stufe: Stufe,
    /// Unbekannt bei einem Schreibversuch ohne Freigabe
    pub aktion: Option<Aktion>,
    /// Steuergerät (UDS-Anfrage-ID „0x7E0“, TP-2.0-Adresse „01“) oder Dienst
    pub ziel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teilenummer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neu: Option<String>,
    pub ergebnis: String,
    pub art: Art,
}

impl Eintrag {
    #[cfg(test)]
    pub fn test() -> Eintrag {
        Eintrag {
            id: 1,
            zeit: 0,
            anzeige: String::new(),
            name: "Test".into(),
            stufe: Stufe::Lesen,
            aktion: Some(Aktion::FehlerLoeschen),
            ziel: "0x7E0".into(),
            teilenummer: None,
            alt: None,
            neu: None,
            ergebnis: tr!("begonnen"),
            art: Art::Eingriff,
        }
    }
}

thread_local! {
    /// Nur Tests: eigener Ordner statt Datenordner.
    static TEST_ORDNER: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

fn wurzel() -> Option<PathBuf> {
    TEST_ORDNER.with(|t| t.borrow().clone())
}

/// Datei für ein Fahrzeug (Schlüssel wie bei [`crate::vehicle::dir`]).
pub fn pfad_fahrzeug(key: &str) -> PathBuf {
    match wurzel() {
        Some(w) => w.join("fahrzeuge").join(key).join("eingriffe.jsonl"),
        None => crate::vehicle::dir(key).join("eingriffe.jsonl"),
    }
}

/// Sammeldatei, wenn kein Fahrzeug bekannt ist.
pub fn pfad_ohne_fahrzeug() -> PathBuf {
    match wurzel() {
        Some(w) => w.join("eingriffe-ohne-fahrzeug.jsonl"),
        None => crate::history::data_dir().join("eingriffe-ohne-fahrzeug.jsonl"),
    }
}

/// Eine Zeile anhängen und auf die Platte bringen. Fehler = kein Nachweis.
pub fn anhaengen(fahrzeug: Option<&str>, e: &Eintrag) -> Result<()> {
    let p = match fahrzeug {
        Some(k) => pfad_fahrzeug(k),
        None => pfad_ohne_fahrzeug(),
    };
    let ctx = || tr!("Eingriffsprotokoll {a} schreiben", a = p.display());
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).with_context(ctx)?;
    }
    let mut zeile = serde_json::to_string(e)?;
    zeile.push('\n');
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p).with_context(ctx)?;
    f.write_all(zeile.as_bytes()).with_context(ctx)?;
    f.sync_data().with_context(ctx)?;
    Ok(())
}

/// Alle Zeilen einer Datei; fehlende Datei = leer, unlesbare Zeilen werden übersprungen.
pub fn lesen_datei(p: &Path) -> Result<Vec<Eintrag>> {
    let text = match std::fs::read_to_string(p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| tr!("{a} lesen", a = p.display())),
    };
    Ok(text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
}

/// Protokoll eines Fahrzeugs.
pub fn protokoll_lesen(key: &str) -> Result<Vec<Eintrag>> {
    lesen_datei(&pfad_fahrzeug(key))
}

/// Beginn- und Ende-Zeile eines Eingriffs zu einem Eintrag zusammenfassen:
/// Zeit vom Beginn, Ergebnis und Werte vom letzten Stand. Neueste zuerst.
pub fn zusammenfassen(zeilen: Vec<Eintrag>) -> Vec<Eintrag> {
    let mut out: Vec<Eintrag> = Vec::new();
    for z in zeilen {
        // nur Beginn und Ende eines Eingriffs gehören zusammen; gesperrte Versuche stehen einzeln
        let gleicher = |e: &&mut Eintrag| z.art == Art::Eingriff && e.art == Art::Eingriff && e.id == z.id;
        match out.iter_mut().find(gleicher) {
            Some(e) => {
                e.ergebnis = z.ergebnis;
                e.alt = z.alt.or(e.alt.take());
                e.neu = z.neu.or(e.neu.take());
                e.teilenummer = z.teilenummer.or(e.teilenummer.take());
            }
            None => out.push(z),
        }
    }
    out.sort_by(|a, b| b.zeit.cmp(&a.zeit).then(b.id.cmp(&a.id)));
    out
}

/// Eingriffe, die in `von..=bis` (Unix-Sekunden) begonnen haben.
pub fn im_zeitraum(e: &[Eintrag], von: u64, bis: u64) -> Vec<Eintrag> {
    e.iter().filter(|e| (von..=bis).contains(&e.zeit)).cloned().collect()
}

/// Zusammengefasste Eingriffe eines Fahrzeugs; ein Lesefehler ergibt eine leere Liste.
pub fn eingriffe(key: &str) -> Vec<Eintrag> {
    zusammenfassen(protokoll_lesen(key).unwrap_or_default())
}

impl Eintrag {
    /// Eine Zeile zum Anzeigen: Aktion, Steuergerät (Teilenummer), alt → neu.
    pub fn beschreibung(&self) -> String {
        let aktion = self.aktion.map(|a| a.name()).unwrap_or_else(|| tr!("Schreibversuch"));
        let mut t = format!("{aktion} · {}", self.ziel);
        if let Some(tn) = &self.teilenummer {
            t.push_str(&format!(" ({tn})"));
        }
        match (&self.alt, &self.neu) {
            (Some(a), Some(n)) => t.push_str(&format!(" · {a} → {n}")),
            (None, Some(n)) => t.push_str(&format!(" · → {n}")),
            _ => {}
        }
        t
    }

    pub fn gesperrt(&self) -> bool {
        self.art == Art::Gesperrt
    }
}

/// Abschnitt „Eingriffe“ für ein PDF (Fahrzeugakte, Reparaturbericht).
/// Gesperrte Versuche in Rot.
pub(crate) fn pdf_abschnitt(l: &mut crate::report::Layout, titel: &str, eintraege: &[Eintrag]) {
    use crate::pdf::Font;
    use crate::report::{clip, MARGIN};
    l.y -= 12.0;
    l.heading(titel);
    let cx = [MARGIN, MARGIN + 80.0, MARGIN + 150.0, MARGIN + 385.0];
    for (x, h) in cx.iter().zip([crate::trs!("Zeit"), crate::trs!("Name"), crate::trs!("Eingriff"), crate::trs!("Ergebnis")]) {
        l.doc.text_rgb(*x, l.y, 9.0, Font::Bold, h, (0.4, 0.4, 0.4));
    }
    l.y -= 13.0;
    for e in eintraege {
        // das Ergebnis (z. B. der Grund einer Sperre) wird umbrochen statt abgeschnitten
        let ergebnis = crate::pdf::wrap(&e.ergebnis, crate::pdf::A4_W - MARGIN - cx[3], 8.5, Font::Regular);
        let hoehe = 11.0 * ergebnis.len().max(1) as f32 + 2.0;
        l.ensure(hoehe);
        let farbe = if e.gesperrt() { crate::limits::Stufe::Warnung.rgb() } else { (0.0, 0.0, 0.0) };
        l.doc.text_rgb(cx[0], l.y, 8.5, Font::Regular, &e.anzeige, farbe);
        l.doc.text_rgb(cx[1], l.y, 8.5, Font::Bold, &clip(&e.name, 65.0, 8.5), farbe);
        l.doc.text_rgb(cx[2], l.y, 8.5, Font::Regular, &clip(&e.beschreibung(), 230.0, 8.5), farbe);
        for (i, z) in ergebnis.iter().enumerate() {
            l.doc.text_rgb(cx[3], l.y - 11.0 * i as f32, 8.5, Font::Regular, z, farbe);
        }
        l.y -= hoehe;
    }
}

/// Nur Tests: Protokoll in einen eigenen, leeren Ordner umleiten (für diesen Thread).
#[cfg(test)]
pub fn test_ordner() -> TestOrdner {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("ecuwb-eingriffe-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TEST_ORDNER.with(|t| *t.borrow_mut() = Some(d.clone()));
    TestOrdner(d)
}

#[cfg(test)]
pub struct TestOrdner(PathBuf);

#[cfg(test)]
impl TestOrdner {
    pub fn wurzel(&self) -> &Path {
        &self.0
    }
    pub fn ohne_fahrzeug(&self) -> PathBuf {
        pfad_ohne_fahrzeug()
    }
    pub fn fahrzeug(&self, key: &str) -> PathBuf {
        pfad_fahrzeug(key)
    }
}

#[cfg(test)]
impl Drop for TestOrdner {
    fn drop(&mut self) {
        TEST_ORDNER.with(|t| *t.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anhaengen_und_lesen() {
        let p = test_ordner();
        let mut e = Eintrag::test();
        anhaengen(None, &e).unwrap();
        e.ergebnis = "ok".into();
        anhaengen(None, &e).unwrap();
        let alle = lesen_datei(&p.ohne_fahrzeug()).unwrap();
        assert_eq!(alle.len(), 2);
        assert_eq!(alle[1].ergebnis, "ok");
    }

    #[test]
    fn kaputte_zeile_wird_uebersprungen() {
        let p = test_ordner();
        anhaengen(None, &Eintrag::test()).unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).open(p.ohne_fahrzeug()).unwrap();
        std::io::Write::write_all(&mut f, b"{kaputt\n").unwrap();
        anhaengen(None, &Eintrag::test()).unwrap();
        assert_eq!(lesen_datei(&p.ohne_fahrzeug()).unwrap().len(), 2);
    }

    #[test]
    fn zusammenfassen_beginn_und_ende() {
        let beginn = |id, zeit| Eintrag { id, zeit, ergebnis: tr!("begonnen"), ..Eintrag::test() };
        let mut ende = beginn(1, 130);
        ende.ergebnis = "ok".into();
        ende.neu = Some("01 02".into());
        let gesperrt = Eintrag { id: 2, zeit: 200, art: Art::Gesperrt, aktion: Some(Aktion::Codieren), ergebnis: "Gesperrt".into(), ..Eintrag::test() };
        let offen = beginn(3, 300);
        let z = zusammenfassen(vec![beginn(1, 100), gesperrt.clone(), ende, offen]);
        assert_eq!(z.len(), 3, "{z:?}");
        assert_eq!((z[0].id, z[0].ergebnis.as_str()), (3, tr!("begonnen").as_str()), "neueste zuerst; ohne Ende bleibt „begonnen“");
        assert_eq!(z[1], gesperrt);
        assert_eq!((z[2].zeit, z[2].ergebnis.as_str(), z[2].neu.as_deref()), (100, "ok", Some("01 02")), "Zeit vom Beginn, Ergebnis vom Ende");
        assert_eq!(im_zeitraum(&z, 150, 250).iter().map(|e| e.id).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn gesperrte_versuche_bleiben_einzeln() {
        // das Netz schreibt gesperrte Versuche mit id 0
        let g = |zeit| Eintrag { id: 0, zeit, art: Art::Gesperrt, aktion: None, ergebnis: "Gesperrt".into(), ..Eintrag::test() };
        assert_eq!(zusammenfassen(vec![g(10), g(20), g(30)]).len(), 3);
    }

    #[test]
    fn fehlende_datei_ist_leer() {
        let p = test_ordner();
        assert!(lesen_datei(&p.fahrzeug("GIBTSNICHT")).unwrap().is_empty());
    }
}
