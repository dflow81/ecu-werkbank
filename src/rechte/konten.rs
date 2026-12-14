//! Konten der Personen, die das Programm benutzen (`<Datenordner>/benutzer.toml`).
//!
//! Die PIN wird nie im Klartext gespeichert, sondern als Argon2id-Hash mit Salz.
//! Das schützt vor Versehen und macht das Protokoll aussagekräftig. Wer Dateien
//! im Datenordner ändern kann, kommt trotzdem drumherum (bewusst so, siehe Design).

use super::Stufe;
use crate::tr;
use anyhow::{bail, Context, Result};
use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Mindestlänge einer PIN.
pub const PIN_MIN: usize = 4;

/// `<Datenordner>/benutzer.toml`
pub fn konten_pfad() -> PathBuf {
    crate::history::data_dir().join("benutzer.toml")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Konto {
    pub name: String,
    pub stufe: Stufe,
    #[serde(default)]
    pub verwalten: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pin_hash: Option<String>,
}

impl Konto {
    pub fn hat_pin(&self) -> bool {
        self.pin_hash.is_some()
    }

    /// Stimmt die PIN? Ein Konto ohne PIN nimmt keine PIN an.
    pub fn pin_pruefen(&self, pin: &str) -> bool {
        let Some(h) = &self.pin_hash else { return false };
        let Ok(h) = PasswordHash::new(h) else { return false };
        Argon2::default().verify_password(pin.as_bytes(), &h).is_ok()
    }
}

fn pin_hashen(pin: &str) -> Result<String> {
    if pin.chars().count() < PIN_MIN {
        bail!(tr!("Die PIN braucht mindestens {n} Zeichen.", n = PIN_MIN));
    }
    let salz = SaltString::generate(&mut OsRng);
    Ok(Argon2::default()
        .hash_password(pin.as_bytes(), &salz)
        .map_err(|e| anyhow::anyhow!(tr!("PIN verschlüsseln: {a}", a = e)))?
        .to_string())
}

/// Standard: nach 15 Minuten ohne Eingabe auf Stufe Lesen zurück.
pub const LEERLAUF_STANDARD_MIN: u32 = 15;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Konten {
    /// Minuten ohne Eingabe, bis die wirksame Stufe auf Lesen fällt (Einstellung des Verwalters)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    leerlauf_minuten: Option<u32>,
    #[serde(default, rename = "konto")]
    konten: Vec<Konto>,
}

impl Konten {
    /// Lädt die Konten. `Ok(None)`: Datei fehlt → Ersteinrichtung.
    /// Eine beschädigte oder unstimmige Datei ist ein Fehler und gibt keine Rechte.
    pub fn laden(pfad: &Path) -> Result<Option<Konten>> {
        let text = match std::fs::read_to_string(pfad) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| tr!("{a} lesen", a = pfad.display())),
        };
        let k: Konten = toml::from_str(&text).with_context(|| tr!("Kontendatei {a} ist beschädigt", a = pfad.display()))?;
        k.pruefen().with_context(|| tr!("Kontendatei {a} ist unstimmig", a = pfad.display()))?;
        Ok(Some(k))
    }

    fn pruefen(&self) -> Result<()> {
        if self.konten.is_empty() {
            bail!(tr!("keine Konten"));
        }
        for (i, k) in self.konten.iter().enumerate() {
            if k.name.trim().is_empty() {
                bail!(tr!("Konto ohne Namen"));
            }
            if self.konten[..i].iter().any(|o| gleich(&o.name, &k.name)) {
                bail!(tr!("Name „{a}“ doppelt", a = k.name));
            }
            if k.stufe >= Stufe::Codieren && !k.hat_pin() {
                bail!(tr!("„{a}“ hat Stufe {b}, aber keine PIN", a = k.name, b = k.stufe.name()));
            }
            if k.verwalten && !k.hat_pin() {
                bail!(tr!("„{a}“ verwaltet Konten, hat aber keine PIN", a = k.name));
            }
            if let Some(h) = &k.pin_hash {
                PasswordHash::new(h).map_err(|_| anyhow::anyhow!(tr!("PIN von „{a}“ ist beschädigt", a = k.name)))?;
            }
        }
        if !self.konten.iter().any(|k| k.verwalten) {
            bail!(tr!("kein Verwalter"));
        }
        if self.leerlauf_minuten.is_some_and(|m| !(1..=240).contains(&m)) {
            bail!(tr!("Leerlauf: 1 bis 240 Minuten."));
        }
        Ok(())
    }

    /// Speichert atomar (erst temporäre Datei, dann umbenennen).
    pub fn speichern(&self, pfad: &Path) -> Result<()> {
        self.pruefen()?;
        if let Some(d) = pfad.parent() {
            std::fs::create_dir_all(d).with_context(|| tr!("Ordner anlegen: {a}", a = d.display()))?;
        }
        let tmp = pfad.with_extension("toml.neu");
        std::fs::write(&tmp, toml::to_string_pretty(self)?).with_context(|| tr!("{a} schreiben", a = tmp.display()))?;
        std::fs::rename(&tmp, pfad).with_context(|| tr!("{a} schreiben", a = pfad.display()))?;
        Ok(())
    }

    /// Erstes Konto bei der Einrichtung: Verwalter mit Stufe Codieren.
    pub fn erstes_anlegen(name: &str, pin: &str) -> Result<Konten> {
        let mut k = Konten::default();
        k.konten.push(Konto { name: name_pruefen(name)?, stufe: Stufe::Codieren, verwalten: true, pin_hash: Some(pin_hashen(pin)?) });
        Ok(k)
    }

    pub fn anlegen(&mut self, name: &str, stufe: Stufe, verwalten: bool, pin: Option<&str>) -> Result<()> {
        let name = name_pruefen(name)?;
        if self.finden(&name).is_some() {
            bail!(tr!("Den Namen „{a}“ gibt es schon.", a = name));
        }
        if stufe >= Stufe::Codieren && pin.is_none() {
            bail!(tr!("Ab Stufe {a} ist eine PIN nötig.", a = Stufe::Codieren.name()));
        }
        if verwalten && pin.is_none() {
            bail!(tr!("Wer Konten verwaltet, braucht eine PIN."));
        }
        let pin_hash = pin.map(pin_hashen).transpose()?;
        self.konten.push(Konto { name, stufe, verwalten, pin_hash });
        Ok(())
    }

    fn konto_mut(&mut self, name: &str) -> Result<&mut Konto> {
        self.konten.iter_mut().find(|k| gleich(&k.name, name)).with_context(|| tr!("Kein Konto „{a}“.", a = name))
    }

    pub fn stufe_setzen(&mut self, name: &str, stufe: Stufe) -> Result<()> {
        let k = self.konto_mut(name)?;
        if stufe >= Stufe::Codieren && !k.hat_pin() {
            bail!(tr!("Ab Stufe {a} ist eine PIN nötig.", a = Stufe::Codieren.name()));
        }
        k.stufe = stufe;
        Ok(())
    }

    fn verwalter_ausser(&self, name: &str) -> usize {
        self.konten.iter().filter(|k| k.verwalten && !gleich(&k.name, name)).count()
    }

    pub fn verwalten_setzen(&mut self, name: &str, verwalten: bool) -> Result<()> {
        if !verwalten && self.verwalter_ausser(name) == 0 {
            bail!(tr!("Es muss immer mindestens einen Verwalter geben."));
        }
        let k = self.konto_mut(name)?;
        if verwalten && !k.hat_pin() {
            bail!(tr!("Wer Konten verwaltet, braucht eine PIN."));
        }
        k.verwalten = verwalten;
        Ok(())
    }

    /// PIN setzen oder (mit `None`) entfernen; entfernen nur unterhalb von Stufe Codieren.
    pub fn pin_setzen(&mut self, name: &str, pin: Option<&str>) -> Result<()> {
        let neu = pin.map(pin_hashen).transpose()?;
        let k = self.konto_mut(name)?;
        if neu.is_none() && k.stufe >= Stufe::Codieren {
            bail!(tr!("Ab Stufe {a} ist eine PIN nötig.", a = Stufe::Codieren.name()));
        }
        if neu.is_none() && k.verwalten {
            bail!(tr!("Wer Konten verwaltet, braucht eine PIN."));
        }
        k.pin_hash = neu;
        Ok(())
    }

    pub fn loeschen(&mut self, name: &str) -> Result<()> {
        let ist_verwalter = self.konto_mut(name)?.verwalten;
        if ist_verwalter && self.verwalter_ausser(name) == 0 {
            bail!(tr!("Es muss immer mindestens einen Verwalter geben."));
        }
        self.konten.retain(|k| !gleich(&k.name, name));
        Ok(())
    }

    pub fn leerlauf(&self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.leerlauf_minuten.unwrap_or(LEERLAUF_STANDARD_MIN)) * 60)
    }

    /// Leerlaufzeit in Minuten (1–240).
    pub fn leerlauf_setzen(&mut self, minuten: u32) -> Result<()> {
        if !(1..=240).contains(&minuten) {
            bail!(tr!("Leerlauf: 1 bis 240 Minuten."));
        }
        self.leerlauf_minuten = Some(minuten);
        Ok(())
    }

    pub fn liste(&self) -> &[Konto] {
        &self.konten
    }

    pub fn finden(&self, name: &str) -> Option<&Konto> {
        self.konten.iter().find(|k| gleich(&k.name, name))
    }
}

fn gleich(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

fn name_pruefen(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() {
        bail!(tr!("Bitte einen Namen eingeben."));
    }
    Ok(n.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rechte::Stufe;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ecuwb-konten-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("benutzer.toml")
    }

    #[test]
    fn erstes_konto_ist_verwalter_mit_codieren() {
        let k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        let m = k.finden("Meister").unwrap();
        assert!(m.verwalten);
        assert_eq!(m.stufe, Stufe::Codieren);
        assert!(m.hat_pin());
    }

    #[test]
    fn pin_wird_gehasht_nie_klartext() {
        let p = tmp("hash");
        let k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        k.speichern(&p).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(!text.contains("4711"), "{text}");
        let k = Konten::laden(&p).unwrap().unwrap();
        let m = k.finden("Meister").unwrap();
        assert!(m.pin_pruefen("4711"));
        assert!(!m.pin_pruefen("0000"));
    }

    #[test]
    fn fehlende_datei_heisst_ersteinrichtung() {
        let p = tmp("fehlt");
        assert!(Konten::laden(&p).unwrap().is_none());
    }

    #[test]
    fn ab_codieren_pin_pflicht() {
        let mut k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        assert!(k.anlegen("Azubi", Stufe::Codieren, false, None).is_err());
        k.anlegen("Azubi", Stufe::Lesen, false, None).unwrap();
        assert!(k.stufe_setzen("Azubi", Stufe::Codieren).is_err());
        k.pin_setzen("Azubi", Some("1234")).unwrap();
        k.stufe_setzen("Azubi", Stufe::Codieren).unwrap();
        // PIN wegnehmen, solange die Stufe sie braucht: nein
        assert!(k.pin_setzen("Azubi", None).is_err());
    }

    #[test]
    fn letzter_verwalter_bleibt() {
        let mut k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        assert!(k.loeschen("Meister").is_err());
        assert!(k.verwalten_setzen("Meister", false).is_err());
        k.anlegen("Chef", Stufe::Codieren, true, Some("9999")).unwrap();
        k.verwalten_setzen("Meister", false).unwrap();
        assert!(k.loeschen("Chef").is_err());
    }

    #[test]
    fn namen_eindeutig_und_nicht_leer() {
        let mut k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        assert!(k.anlegen("  ", Stufe::Lesen, false, None).is_err());
        assert!(k.anlegen(" meister ", Stufe::Lesen, false, None).is_err());
        k.anlegen(" Azubi ", Stufe::Lesen, false, None).unwrap();
        assert!(k.finden("azubi").is_some());
        assert_eq!(k.finden("AZUBI").unwrap().name, "Azubi");
    }

    #[test]
    fn pin_mindestens_4_zeichen() {
        assert!(Konten::erstes_anlegen("Meister", "123").is_err());
        let mut k = Konten::erstes_anlegen("Meister", "1234").unwrap();
        assert!(k.pin_setzen("Meister", Some("12")).is_err());
    }

    #[test]
    fn kaputte_kontendatei_gibt_keine_rechte() {
        let faelle = [
            ("stufe 9", "[[konto]]\nname = \"A\"\nstufe = 9\nverwalten = true\npin_hash = \"x\"\n"),
            (
                "codieren ohne pin",
                "[[konto]]\nname = \"A\"\nstufe = \"Codieren\"\nverwalten = true\n",
            ),
            ("kein verwalter", "[[konto]]\nname = \"A\"\nstufe = \"Lesen\"\nverwalten = false\n"),
            ("leer", ""),
            ("leerer name", "[[konto]]\nname = \" \"\nstufe = \"Lesen\"\nverwalten = true\n"),
            ("doppelt", "[[konto]]\nname = \"A\"\nstufe = \"Lesen\"\nverwalten = true\n[[konto]]\nname = \"a\"\nstufe = \"Lesen\"\nverwalten = false\n"),
            ("kein toml", "<<<"),
        ];
        for (i, (was, inhalt)) in faelle.iter().enumerate() {
            let p = tmp(&format!("kaputt{i}"));
            std::fs::write(&p, inhalt).unwrap();
            assert!(Konten::laden(&p).is_err(), "{was} muss abgelehnt werden");
        }
    }

    #[test]
    fn verwalter_braucht_pin() {
        // wer Stufen vergibt, braucht eine PIN — sonst hebt sich jeder selbst auf Codieren
        let p = tmp("lesever");
        std::fs::write(&p, "[[konto]]\nname = \"Meister\"\nstufe = \"Lesen\"\nverwalten = true\n\n[[konto]]\nname = \"Azubi\"\nstufe = \"Lesen\"\n").unwrap();
        assert!(Konten::laden(&p).is_err(), "Verwalter ohne PIN gibt keine Rechte");
        let mut k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        assert!(k.anlegen("Chef", Stufe::Lesen, true, None).is_err());
        k.anlegen("Chef", Stufe::Lesen, true, Some("1234")).unwrap();
        k.anlegen("Azubi", Stufe::Lesen, false, None).unwrap();
        assert!(k.verwalten_setzen("Azubi", true).is_err(), "ohne PIN kein Verwalten");
        assert!(k.pin_setzen("Chef", None).is_err(), "Verwalter behält seine PIN");
        k.verwalten_setzen("Chef", false).unwrap();
        k.pin_setzen("Chef", None).unwrap();
    }

    #[test]
    fn leerlauf_standard_15_und_grenzen() {
        let p = tmp("leerlauf");
        let mut k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        assert_eq!(k.leerlauf(), std::time::Duration::from_secs(15 * 60));
        assert!(k.leerlauf_setzen(0).is_err());
        assert!(k.leerlauf_setzen(241).is_err());
        k.leerlauf_setzen(5).unwrap();
        k.speichern(&p).unwrap();
        assert_eq!(Konten::laden(&p).unwrap().unwrap().leerlauf(), std::time::Duration::from_secs(5 * 60));
    }

    #[test]
    fn speichern_und_laden_behalten_alles() {
        let p = tmp("rund");
        let mut k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        k.anlegen("Azubi", Stufe::Lesen, false, None).unwrap();
        k.speichern(&p).unwrap();
        let k2 = Konten::laden(&p).unwrap().unwrap();
        assert_eq!(k2.liste().len(), 2);
        assert_eq!(k2.finden("Azubi").unwrap().stufe, Stufe::Lesen);
        assert!(!k2.finden("Azubi").unwrap().hat_pin());
    }
}
