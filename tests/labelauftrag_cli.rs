//! Labelauftrag und Importvergleich über die Kommandozeile, mit synthetischen
//! Dateien und eigenem Datenordner (VAG_DATA_DIR): Datenabdeckung mit
//! `--labelauftrag` (alle passenden und einzelne Adressen), Nachtrag wie vom
//! Konverter, `db import --vorschau` (nichts übernommen), `db import`,
//! aktualisierte Datenabdeckung. Ein einziger Test, weil er VAG_DATA_DIR setzt.

use ecu_werkbank::report::{ModuleReport, ScanReport};
use std::path::Path;
use std::process::Command;

fn cli(daten: &Path, args: &[&str]) -> (bool, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_ecu-werkbank")).args(args).env("VAG_DATA_DIR", daten).env("VAG_SPRACHE", "de").output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

#[test]
fn labelauftrag_und_vorschau_ueber_die_cli() {
    let wurzel = std::env::temp_dir().join(format!("ecuwb-cli-auftrag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(&wurzel).unwrap();
    let daten = wurzel.join("daten");
    std::env::set_var("VAG_DATA_DIR", &daten);
    // Fahrzeug mit gespeichertem Scan (synthetisch)
    let v = ecu_werkbank::vehicle::create("T-CLI 1", "", "Demo").unwrap();
    let m = |p: &str, adr: u16, name: &str, ident: &[&str]| ModuleReport { protocol: p.into(), address: Some(adr), name: name.into(), can: String::new(), ident: ident.iter().map(|s| s.to_string()).collect(), vin: None, dtcs: Some(Vec::new()) };
    let r = ScanReport {
        created: "11.12.2026 09:00".into(),
        timestamp: 1,
        vin: Some("WVWZZZ1KZ9W000042".into()),
        vehicle: v.key.clone(),
        modules: vec![m("Import", 0x19, "Gateway", &["9Z9907530AA", "Labeldatei DRV\\9Z9-907-530-V2.clb"]), m("UDS", 0x46, "Komfort", &["9Z9959433"]), m("TP 2.0", 0x02, "Getriebe", &["9Z9300036A"])],
        ..Default::default()
    };
    ecu_werkbank::history::save(&r).unwrap();
    let paket = wurzel.join("paket.toml");
    std::fs::write(&paket, "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\nwmi = [\"WVW\"]\n[[hersteller.steuergeraet]]\nadresse = 0x19\nname = \"Gateway\"\nteilenummer = \"9Z9907530AA\"\nprotokoll = \"TP20\"\nanpassung = [{ kanal = 3, name = \"Kanal Syn\" }]\n").unwrap();
    let (ok, out, err) = cli(&daten, &["db", "import", "--datei", paket.to_str().unwrap()]);
    assert!(ok, "{out}{err}");

    // Datenabdeckung mit Labelauftrag: alle passenden, Getriebe (angenommene Adresse) übersprungen
    let auftrag = wurzel.join("auftrag.toml");
    let (ok, out, err) = cli(&daten, &["--fahrzeug", &v.key, "datenabdeckung", "--labelauftrag", auftrag.to_str().unwrap()]);
    assert!(ok, "{out}{err}");
    assert!(out.contains("Labelauftrag zum Scan") && out.contains("übersprungen") && out.contains("angenommen"), "{out}");
    let text = std::fs::read_to_string(&auftrag).unwrap();
    let a = ecu_werkbank::db::labelauftrag::Labelauftrag::lesen(&text).unwrap();
    assert_eq!(a.steuergeraet.iter().map(|g| g.adresse).collect::<Vec<_>>(), [0x19, 0x46]);
    assert!(!text.contains("WVWZZZ") && !text.contains("T-CLI"), "{text}");
    // nur eine Adresse (hexadezimal)
    let (ok, out, err) = cli(&daten, &["--fahrzeug", &v.key, "datenabdeckung", "--labelauftrag", auftrag.to_str().unwrap(), "--adresse", "46"]);
    assert!(ok, "{out}{err}");
    let a = ecu_werkbank::db::labelauftrag::Labelauftrag::lesen(&std::fs::read_to_string(&auftrag).unwrap()).unwrap();
    assert_eq!(a.steuergeraet.len(), 1);
    assert_eq!(a.steuergeraet[0].adresse, 0x46);
    // nicht passende Adresse: kein Auftrag
    let (ok, _, err) = cli(&daten, &["--fahrzeug", &v.key, "datenabdeckung", "--labelauftrag", auftrag.to_str().unwrap(), "--adresse", "02"]);
    assert!(!ok && err.contains("kein passendes Gerät"), "{err}");

    // Nachtrag wie vom Konverter (gewöhnliches lokales Datenpaket)
    let nachtrag = wurzel.join("nachtrag.toml");
    std::fs::write(
        &nachtrag,
        "[quelle]\nname = \"Labelnachtrag (Konverter)\"\nnur_lokal = true\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 25\nname = \"9Z9907530AA\"\nteilenummer = \"9Z9907530AA\"\ncodierung = [{ byte = 0, bit = 1, name = \"Syn Bit\" }]\n[hersteller.steuergeraet.diagnosereferenz]\nmesswertfelder = [{ block = 1, feld = 1, name = \"Syn Drehzahl\", labeldatei = \"Labels/DRV/9Z9-907-530-V2.clb\" }]\n",
    )
    .unwrap();
    let (ok, out, err) = cli(&daten, &["db", "import", "--vorschau", "--datei", nachtrag.to_str().unwrap()]);
    assert!(ok, "{out}{err}");
    assert!(out.contains("Vergleich je Steuergerät: 1 mit Änderungen") && out.contains("Syn Drehzahl") && out.contains("Nur Vorschau"), "{out}");
    let (_, out, _) = cli(&daten, &["db", "quellen"]);
    assert!(!out.contains("Labelnachtrag"), "Vorschau übernimmt nichts: {out}");
    let (ok, out, err) = cli(&daten, &["db", "import", "--datei", nachtrag.to_str().unwrap()]);
    assert!(ok && out.contains('✓'), "{out}{err}");
    let (ok, out, _) = cli(&daten, &["--fahrzeug", &v.key, "datenabdeckung"]);
    assert!(ok);
    let gateway = out.lines().find(|z| z.contains("Gateway")).unwrap();
    assert!(gateway.contains("Namen vorhanden"), "{out}");
    std::env::remove_var("VAG_DATA_DIR");
    let _ = std::fs::remove_dir_all(&wurzel);
}
