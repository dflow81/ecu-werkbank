//! Stufen in der Kommandozeile: ohne Konto gilt am echten Auto nur Stufe
//! „Lesen & Werkstatt“, gegen die Simulation alles bis „Codieren“. Eingriffe am
//! echten Auto landen im Eingriffsprotokoll (hier ohne Fahrzeug: Sammeldatei).

use std::path::Path;
use std::process::Command;

fn cli(daten: &Path, args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_ecu-werkbank")).args(args).env("VAG_DATA_DIR", daten).env("VAG_SPRACHE", "de").env_remove("VAG_FAHRZEUG").output().unwrap();
    (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

#[test]
fn kommandozeile_stufen_und_protokoll() {
    let daten = std::env::temp_dir().join(format!("ecuwb-cli-rechte-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&daten);
    std::fs::create_dir_all(&daten).unwrap();

    // Simulation: Fehler löschen und Codieren gehen ohne Konto
    let (ok, out) = cli(&daten, &["-t", "demo", "clear", "--tx", "0x7E0", "--rx", "0x7E8"]);
    assert!(ok, "{out}");
    let (ok, out) = cli(&daten, &["-t", "demo", "code-write", "--tx", "0x7E0", "--rx", "0x7E8", "--did", "0x22A0", "--bytes", "12 34", "--ja"]);
    assert!(ok, "{out}");
    assert!(!out.contains("Gesperrt") && !out.contains("braucht Stufe"), "{out}");
    let protokoll = daten.join("eingriffe-ohne-fahrzeug.jsonl");
    assert!(!protokoll.exists(), "Simulation kommt nicht ins Protokoll");

    // Echtes Auto (Adapter fehlt hier): Codieren ist gesperrt, bevor etwas geöffnet wird
    let echt = ["-t", "wifi", "--port", "127.0.0.1:9"];
    let (ok, out) = cli(&daten, &[&echt[..], &["code-write", "--tx", "0x714", "--rx", "0x77E", "--did", "0x0600", "--bytes", "01", "--ja"]].concat());
    assert!(!ok);
    assert!(out.contains("braucht Stufe „Codieren“"), "{out}");
    let p = std::fs::read_to_string(&protokoll).unwrap();
    assert!(p.contains("\"art\":\"Gesperrt\"") && p.contains("\"name\":\"Kommandozeile\""), "{p}");

    // Fehler löschen ist Stufe 1: Freigabe kommt, der Adapter fehlt → Fehler steht im Protokoll
    let (ok, out) = cli(&daten, &[&echt[..], &["clear", "--tx", "0x7E0", "--rx", "0x7E8"]].concat());
    assert!(!ok, "{out}");
    assert!(!out.contains("braucht Stufe"), "{out}");
    let p = std::fs::read_to_string(&protokoll).unwrap();
    assert!(p.contains("\"aktion\":\"FehlerLoeschen\"") && p.contains("begonnen"), "{p}");
    let _ = std::fs::remove_dir_all(&daten);
}
