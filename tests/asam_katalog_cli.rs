//! Diagnosedaten-Zuordnung (Textkatalog): CLI-Parität `db teil` — die
//! Textzeile zur ASAM-Referenz nennt für einen erfundenen eindeutigen Treffer
//! dieselbe Quelle/Sammlung/Datensatz-ID, die `Db::asam_katalog_zuordnung`
//! direkt zurückgibt (keine eigene CLI-Logik, siehe `src/db/anzeigenamen.rs`
//! `teileansicht`).

use ecu_werkbank::db::asam_katalog::AsamErgebnis;
use ecu_werkbank::db::diagnosedaten::AsamZuordnung;
use ecu_werkbank::db::{standard_pfad, Db};
use std::path::Path;
use std::process::Command;

fn cli(daten: &Path, args: &[&str]) -> (bool, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_ecu-werkbank")).args(args).env("VAG_DATA_DIR", daten).env("VAG_SPRACHE", "de").output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

#[test]
fn db_teil_zeigt_dieselbe_katalog_zuordnung_wie_der_resolver() {
    let wurzel = std::env::temp_dir().join(format!("ecuwb-cli-asam-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&wurzel);
    std::fs::create_dir_all(&wurzel).unwrap();
    let daten = wurzel.join("daten");
    std::env::set_var("VAG_DATA_DIR", &daten);

    // Erfundenes Steuergerät mit einer ASAM-Referenz
    let paket = wurzel.join("paket.toml");
    std::fs::write(
        &paket,
        "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 0x01\nname = \"Motor\"\nteilenummer = \"9Z9906021A\"\n[hersteller.steuergeraet.diagnosereferenz]\nasam = [{ name = \"DEMO_Motor\", version = \"30.0.0\", rod = \"DEMO_Motor.rod\" }]\n",
    )
    .unwrap();
    let (ok, out, err) = cli(&daten, &["db", "import", "--datei", paket.to_str().unwrap()]);
    assert!(ok, "{out}{err}");

    // Erfundener, eindeutiger Textkatalog-Eintrag (ROD-Format, wie beim echten
    // Textkatalog-Import — Art wird von `db import` erkannt)
    let katalog = wurzel.join("katalog.toml");
    std::fs::write(
        &katalog,
        "[quelle]\nname = \"Testkatalog\"\nversion = \"1\"\n\n[rod_textkatalog]\n\"ASAM/30.0.0/DEMO_Motor.rod\" = \"DEMO_Motor.rod · 30.0.0 · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 123456 | Lesbare Abschnitte CMP, MWB\"\n",
    )
    .unwrap();
    let (ok, out, err) = cli(&daten, &["db", "import", "--datei", katalog.to_str().unwrap()]);
    assert!(ok, "{out}{err}");

    let (ok, out, err) = cli(&daten, &["db", "teil", "9Z9906021A", "--adresse", "01"]);
    assert!(ok, "{out}{err}");

    // dieselbe Zuordnung direkt über den Resolver (ohne laufende CLI) — Review
    // Focus: keine separate CLI-Logik, `teileansicht` ruft denselben Resolver auf
    let db = Db::nur_lesen(&standard_pfad()).unwrap();
    let z = AsamZuordnung { name: "DEMO_Motor".into(), version: "30.0.0".into(), rod: "DEMO_Motor.rod".into() };
    let erg = db.asam_katalog_zuordnung("9Z9906021A", 0x01, &z).unwrap();
    let k = match &erg.ergebnis {
        AsamErgebnis::Eindeutig(k) => k,
        other => panic!("erwartet Eindeutig, war {other:?}"),
    };
    assert!(out.contains(&k.quelle) && out.contains(&k.sammlung) && out.contains(&k.datensatz_id), "CLI-Ausgabe nennt nicht dieselbe Zuordnung wie der Resolver: {out}");

    std::env::remove_var("VAG_DATA_DIR");
    let _ = std::fs::remove_dir_all(&wurzel);
}
