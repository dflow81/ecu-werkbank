//! Flashen über die Kommandozeile: `flash plan` zeigt Plan und Befunde (nur lesen),
//! `flash` selbst läuft nur gegen die Simulation.

use ecu_werkbank::flash::{beschreibung_pfad, Beschreibung};
use std::path::{Path, PathBuf};
use std::process::Command;

fn cli(daten: &Path, args: &[&str]) -> (bool, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_ecu-werkbank")).args(args).env("VAG_DATA_DIR", daten).env("VAG_SPRACHE", "de").output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

/// Kleine BIN-Datei mit Beschreibung für das Simulations-Bootloadergerät.
fn beispiel(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let wurzel = std::env::temp_dir().join(format!("ecuwb-flashcli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(&wurzel).unwrap();
    let bin = wurzel.join("neu.bin");
    std::fs::write(&bin, [0x11u8; 32]).unwrap();
    let b = Beschreibung { tx: 0x7E5, rx: 0x7ED, startadresse: Some(0x1000), ..Default::default() };
    b.speichern(&beschreibung_pfad(&bin)).unwrap();
    (wurzel.join("daten"), bin, wurzel)
}

#[test]
fn flash_plan_zeigt_bloecke() {
    let (daten, bin, wurzel) = beispiel("plan");
    let (ok, out, err) = cli(&daten, &["-t", "demo", "flash", "plan", bin.to_str().unwrap()]);
    assert!(ok, "{out}{err}");
    assert!(out.contains("Blöcke: 1"), "{out}");
    assert!(out.contains("0x00001000"), "{out}");
    assert!(out.contains("32"), "Gesamtgröße: {out}");
    assert!(out.contains("Vorprüfung"), "Befundliste: {out}");
    let _ = std::fs::remove_dir_all(wurzel);
}

#[test]
fn flash_am_echten_auto_gesperrt() {
    let (daten, bin, wurzel) = beispiel("echt");
    // ohne -t: Standardverbindung (echter CAN-Adapter) — muss scheitern, bevor der Bus geöffnet wird
    let (ok, out, err) = cli(&daten, &["flash", bin.to_str().unwrap(), "--geraet", "0x7E5"]);
    assert!(!ok, "{out}{err}");
    assert!(format!("{out}{err}").contains("Oberfläche"), "{out}{err}");
    let _ = std::fs::remove_dir_all(wurzel);
}
