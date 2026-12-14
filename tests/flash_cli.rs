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

/// ODX nennt keine CAN-IDs: `--geraet`/`--rx` legen das Ziel fest, dann läuft der Plan
/// gegen den simulierten Bootloader durch.
#[test]
fn flash_odx_mit_ziel_aus_der_kommandozeile() {
    let wurzel = std::env::temp_dir().join(format!("ecuwb-flashcli-odx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(&wurzel).unwrap();
    let programm: String = ecu_werkbank::sim_flash::TEST_PROGRAMM.iter().map(|b| format!("{b:02X} ")).collect();
    let xml = format!(
        r#"<?xml version="1.0"?><ODX><FLASH><ECU-MEMS><ECU-MEM><MEM><SESSIONS>
<SESSION ID="S1"><SHORT-NAME>S1</SHORT-NAME><EXPECTED-IDENTS>
<EXPECTED-IDENT><SHORT-NAME>Teilenummer</SHORT-NAME><IDENT-VALUES><IDENT-VALUE>5Q0000000T</IDENT-VALUE></IDENT-VALUES></EXPECTED-IDENT>
<EXPECTED-IDENT><SHORT-NAME>Hardware</SHORT-NAME><IDENT-VALUES><IDENT-VALUE>H01</IDENT-VALUE></IDENT-VALUES></EXPECTED-IDENT>
<EXPECTED-IDENT><SHORT-NAME>Software</SHORT-NAME><IDENT-VALUES><IDENT-VALUE>0001</IDENT-VALUE></IDENT-VALUES></EXPECTED-IDENT>
</EXPECTED-IDENTS><OWN-IDENTS><OWN-IDENT><IDENT-VALUES><IDENT-VALUE>0002</IDENT-VALUE></IDENT-VALUES></OWN-IDENT></OWN-IDENTS>
<DATABLOCK-REFS><DATABLOCK-REF ID-REF="DB1"/></DATABLOCK-REFS>
<SECURITYS><SECURITY><SECURITY-METHOD TYPE="SA2">{programm}</SECURITY-METHOD></SECURITY></SECURITYS></SESSION>
</SESSIONS><DATABLOCKS><DATABLOCK ID="DB1"><SHORT-NAME>DB1</SHORT-NAME><FLASHDATA-REF ID-REF="FD1"/><SEGMENTS>
<SEGMENT><SHORT-NAME>s1</SHORT-NAME><SOURCE-START-ADDRESS>0x1000</SOURCE-START-ADDRESS><UNCOMPRESSED-SIZE>4</UNCOMPRESSED-SIZE></SEGMENT>
</SEGMENTS></DATABLOCK>
<FLASHDATA ID="FD1"><SHORT-NAME>fd</SHORT-NAME><DATAFORMAT SELECTION="BINARY"/><INTERN-FLASHDATA><DATA>A1B2C3D4</DATA></INTERN-FLASHDATA></FLASHDATA>
</DATABLOCKS></MEM></ECU-MEM></ECU-MEMS></FLASH></ODX>"#
    );
    let odx = wurzel.join("neu.odx");
    std::fs::write(&odx, xml).unwrap();
    let daten = wurzel.join("daten");
    // ohne --rx: Ziel unvollständig, nichts gesendet
    let (ok, out, err) = cli(&daten, &["-t", "demo", "flash", odx.to_str().unwrap(), "--geraet", "0x7E5", "--sicherung", "--bestaetigen"]);
    assert!(!ok, "{out}{err}");
    assert!(format!("{out}{err}").contains("--rx"), "{out}{err}");
    let (ok, out, err) = cli(&daten, &["-t", "demo", "flash", odx.to_str().unwrap(), "--geraet", "0x7E5", "--rx", "0x7ED", "--sicherung", "--bestaetigen"]);
    assert!(ok, "{out}{err}");
    assert!(out.contains("nachher: 0002"), "{out}{err}");
    let _ = std::fs::remove_dir_all(wurzel);
}

/// Die Sicherung wird gesucht, nicht behauptet: ohne Sicherung im Fahrzeugordner ist die
/// Vorprüfung nicht bestanden; `--sicherung` legt sie an (nur lesen), dann geht es.
#[test]
fn flash_braucht_echte_sicherung() {
    let (daten, bin, wurzel) = beispiel("sicherung");
    // mit dem Freischaltverfahren der Simulation, damit der Lauf ganz durchgeht
    let programm: String = ecu_werkbank::sim_flash::TEST_PROGRAMM.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::write(beschreibung_pfad(&bin), format!("tx = 0x7E5\nrx = 0x7ED\nstartadresse = 0x1000\n[freischaltung]\nstufe = 0x11\ndaten = \"{programm}\"\n")).unwrap();
    let (ok, out, err) = cli(&daten, &["-t", "demo", "flash", bin.to_str().unwrap(), "--geraet", "0x7E5", "--bestaetigen"]);
    assert!(!ok, "{out}{err}");
    assert!(format!("{out}{err}").contains("nicht bestanden"), "{out}{err}");
    let (ok, out, err) = cli(&daten, &["-t", "demo", "flash", bin.to_str().unwrap(), "--geraet", "0x7E5", "--bestaetigen", "--sicherung"]);
    assert!(ok, "{out}{err}");
    assert!(out.contains("Sicherung angelegt"), "{out}{err}");
    // beim zweiten Mal liegt sie schon vor
    let (ok, out, err) = cli(&daten, &["-t", "demo", "flash", "plan", bin.to_str().unwrap(), "--sicherung"]);
    assert!(ok, "{out}{err}");
    assert!(out.contains("Sicherung liegt vor") && !out.contains("Sicherung angelegt"), "{out}{err}");
    let _ = std::fs::remove_dir_all(wurzel);
}
