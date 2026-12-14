//! Software eines Steuergeräts auslesen und als flashbare Datei (`.bin` + `.flash.toml`)
//! ablegen — eine Sicherung, die später mit der Flash-Funktion zurückgespielt werden kann.

use super::{beschreibung_pfad, Beschreibung};
use crate::speicher::{lesen, Auftrag, Auszug};
use crate::tr;
use crate::transport::Backend;
use crate::uds::Uds;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

/// Kennung des Steuergeräts (UDS 22 F187/F191/F189).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FlashIdent {
    pub teilenummer: Option<String>,
    pub hardware: Option<String>,
    pub software: Option<String>,
}

impl FlashIdent {
    /// Liest F187 (Teilenummer), F191 (Hardware) und F189 (Software); fehlende bleiben leer.
    pub fn lesen(be: &Backend, tx: u16, rx: u16) -> Result<Self> {
        let tp = be.open(tx, rx)?;
        let uds = Uds::new(&*tp);
        let text = |did: u16| uds.read_data_by_id(did).ok().map(|d| crate::backup::ascii(&d)).filter(|t| !t.is_empty());
        Ok(Self { teilenummer: text(0xF187), hardware: text(0xF191), software: text(0xF189) })
    }
}

/// Schreibt das Abbild als `bin` und daneben `<bin>.flash.toml` (Startadresse, tx/rx, Kennung).
/// Freischaltung, Löschbereich und Routinen bleiben leer: eine Sicherung ist nur Daten, wer
/// sie zurückspielen will, ergänzt das Verfahren des Geräts. Mit Lücken oder nach Abbruch
/// wird nichts geschrieben — das FF-aufgefüllte Abbild wäre kein Stand, den man flasht.
pub fn als_flashbar(z: &Auszug, bin: &Path, ident: &FlashIdent) -> Result<(PathBuf, PathBuf)> {
    if !z.luecken.is_empty() || z.abgebrochen {
        bail!(tr!("Der Auszug ist unvollständig ({a}) und taugt nicht als Flash-Datei.", a = z.zusammenfassung()));
    }
    if let Some(d) = bin.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(bin, z.abbild()).with_context(|| tr!("Schreiben: {a}", a = bin.display()))?;
    let pfad = beschreibung_pfad(bin);
    Beschreibung {
        tx: z.tx,
        rx: z.rx,
        startadresse: Some(z.von),
        teilenummer: ident.teilenummer.clone(),
        hardware: ident.hardware.clone(),
        software_vorher: ident.software.clone().into_iter().collect(),
        ..Default::default()
    }
    .speichern(&pfad)?;
    Ok((bin.to_path_buf(), pfad))
}

/// Liest den Bereich (0x23, sonst Upload 0x35) samt Kennung und legt ihn flashbar ab.
pub fn auslesen(be: &Backend, a: &Auftrag, bin: &Path, fortschritt: impl FnMut(u32, u32)) -> Result<(PathBuf, PathBuf)> {
    let z = lesen(be, a, fortschritt)?;
    let ident = FlashIdent::lesen(be, a.tx, a.rx)?;
    als_flashbar(&z, bin, &ident)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim_flash;
    use crate::transport::Backend;

    fn umgebung() -> (std::sync::MutexGuard<'static, ()>, std::sync::MutexGuard<'static, ()>, PathBuf) {
        let a = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let b = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("vag-ausl-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("VAG_DATA_DIR", &dir);
        sim_flash::zuruecksetzen();
        (a, b, dir)
    }

    fn auftrag() -> Auftrag {
        Auftrag { tx: sim_flash::TX, rx: sim_flash::RX, von: 0x2000, laenge: 150, block: 64, sitzung: None }
    }

    #[test]
    fn upload_wenn_readmemory_abgelehnt() {
        let _g = umgebung();
        // 0x23 wird vom Bootloader abgelehnt ...
        let tp = Backend::Demo.open(sim_flash::TX, sim_flash::RX).unwrap();
        assert!(crate::uds::Uds::new(&*tp).read_memory(0x2000, 16).is_err());
        drop(tp);
        // ... trotzdem kommen die Daten über 0x35/0x36/0x37
        let z = lesen(&Backend::Demo, &auftrag(), |_, _| {}).unwrap();
        let soll: Vec<u8> = (0..150u32).map(|i| sim_flash::upload_byte(0x2000 + i)).collect();
        assert_eq!(z.abbild(), soll);
        assert!(z.luecken.is_empty());
    }

    #[test]
    fn auslesen_schreibt_bin_und_beschreibung() {
        let (_a, _b, dir) = umgebung();
        let z = lesen(&Backend::Demo, &auftrag(), |_, _| {}).unwrap();
        let ident = FlashIdent { teilenummer: Some("5Q0000000T".into()), hardware: Some("H01".into()), software: Some("0001".into()) };
        let (bin, beschr) = als_flashbar(&z, &dir.join("sicherung.bin"), &ident).unwrap();
        assert!(bin.exists() && beschr.exists());
        assert_eq!(std::fs::read(&bin).unwrap(), z.abbild());
        let plan = crate::flash::laden(&bin).unwrap();
        assert_eq!((plan.ziel.tx, plan.ziel.rx), (sim_flash::TX, sim_flash::RX));
        assert_eq!(plan.bloecke.len(), 1);
        assert_eq!(plan.bloecke[0].adresse, 0x2000);
        assert_eq!(plan.bloecke[0].daten, z.abbild());
        assert_eq!(plan.ziel.teilenummer.as_deref(), Some("5Q0000000T"));
        assert_eq!(plan.ziel.software_vorher, vec!["0001".to_string()]);
    }
}
