//! Prüfsumme einer lokalen Datei über die Kommandozeile prüfen/korrigieren
//! (Profil aus einem Plugin) — fasst nie das Fahrzeug an, daher kein Backend
//! nötig. Jeder Test bekommt einen eigenen VAG_PLUGINS-Ordner (als Umgebungs-
//! variable nur für den jeweiligen Unterprozess gesetzt), damit Tests, die
//! parallel laufen, sich nicht gegenseitig beeinflussen (siehe tests/flash_cli.rs).

use std::path::{Path, PathBuf};
use std::process::Command;

fn cli(plugins: &Path, args: &[&str]) -> (bool, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_ecu-werkbank")).args(args).env("VAG_PLUGINS", plugins).env("VAG_SPRACHE", "de").output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

/// Eigener Plugin-Ordner mit einem synthetischen additiven 8-Bit-Profil
/// „testsumme“: Bereich [0,4), Summenfeld (1 Byte) bei Index 4. Frei erfundene
/// Werte — kein echtes Steuergerät.
fn plugin_ordner(name: &str) -> (PathBuf, PathBuf) {
    let wurzel = std::env::temp_dir().join(format!("ecuwb-pruefsumme-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    let plugins = wurzel.join("plugins");
    let p = plugins.join("test");
    std::fs::create_dir_all(&p).unwrap();
    std::fs::write(
        p.join("plugin.toml"),
        r#"[plugin]
name = "Test"

[[pruefsumme]]
name = "testsumme"
bereiche = [[0, 4]]
summe_bei = 4
breite = 8
big_endian = false
[pruefsumme.algorithmus]
typ = "additiv"
breite = 8
"#,
    )
    .unwrap();
    (wurzel, plugins)
}

#[test]
fn pruefsumme_pruefen_zeigt_befund() {
    let (wurzel, plugins) = plugin_ordner("pruefen");
    // Summe von 0x01+0x02+0x03+0x04 = 0x0A — richtig gespeichert.
    let datei = wurzel.join("bild.bin");
    std::fs::write(&datei, [0x01u8, 0x02, 0x03, 0x04, 0x0A]).unwrap();

    let (ok, out, err) = cli(&plugins, &["pruefsumme", "pruefen", "--datei", datei.to_str().unwrap(), "--profil", "testsumme"]);
    assert!(ok, "{out}{err}");
    assert!(out.contains("0xA") || out.contains("richtig"), "{out}");

    let _ = std::fs::remove_dir_all(wurzel);
}

#[test]
fn pruefsumme_korrigieren_schreibt_datei() {
    let (wurzel, plugins) = plugin_ordner("korrigieren");
    // Summe müsste 0x0A sein, gespeichert ist 0x00 — falsch.
    let datei = wurzel.join("bild.bin");
    std::fs::write(&datei, [0x01u8, 0x02, 0x03, 0x04, 0x00]).unwrap();

    let (ok, out, err) = cli(&plugins, &["pruefsumme", "korrigieren", "--datei", datei.to_str().unwrap(), "--profil", "testsumme"]);
    assert!(ok, "{out}{err}");

    let bytes = std::fs::read(&datei).unwrap();
    assert_eq!(bytes, vec![0x01, 0x02, 0x03, 0x04, 0x0A], "Datei wurde nicht korrigiert: {bytes:?}");

    let _ = std::fs::remove_dir_all(wurzel);
}

#[test]
fn unbekanntes_profil_gibt_fehler() {
    let (wurzel, plugins) = plugin_ordner("unbekannt");
    let datei = wurzel.join("bild.bin");
    std::fs::write(&datei, [0x01u8, 0x02, 0x03, 0x04, 0x0A]).unwrap();

    let (ok, out, err) = cli(&plugins, &["pruefsumme", "pruefen", "--datei", datei.to_str().unwrap(), "--profil", "irgendwas-unbekanntes"]);
    assert!(!ok, "{out}{err}");
    assert!(format!("{out}{err}").contains("irgendwas-unbekanntes"), "{out}{err}");

    let _ = std::fs::remove_dir_all(wurzel);
}
