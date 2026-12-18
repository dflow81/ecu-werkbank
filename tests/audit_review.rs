//! Regressionstests zur ECUWerkbank-Prüfung von Commit dce06a3.
//! Als `tests/audit_review.rs` im ECUWerkbank-Checkout ablegen.
//! Auf dem geprüften Stand schlagen die Tests jeweils am beschriebenen Befund fehl.
//!
//! `VAG_DATA_DIR` ist prozessweit (ein Env-Var), Integrationstests laufen aber
//! standardmäßig in mehreren Threads desselben Prozesses — die drei Tests, die
//! `VAG_DATA_DIR` selbst setzen, nehmen deshalb `TEST_LOCK`, statt sich auf
//! `--test-threads=1` zu verlassen (das die Bibliothek selbst über
//! `crate::history::TEST_LOCK`/`crate::sim::TEST_LOCK` nicht braucht, hier aber
//! von außen nicht erreichbar ist: `pub(crate)`).

use ecu_werkbank::db::{Db, QuellArt, paket::Datenpaket, rohlabels::{Rohtreffer, Weg}, textkatalog::Textkatalog};
use std::path::PathBuf;
use std::sync::Mutex;

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn temp(test: &str) -> PathBuf {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let p = std::env::temp_dir().join(format!("ecuwb-review-{}-{timestamp}-{test}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn catalog(db: &Db, path: &str) {
    let catalog = Textkatalog::aus_text(&format!(r#"
[quelle]
name = "Synthetischer Katalog"
[[quelle_datei]]
datei = "{path}"
zeilen = ["001,1,Prüffeld"]
"#)).unwrap();
    db.textkatalog_importieren(&catalog).unwrap();
}

#[test]
fn beleg_ohne_adresse_darf_keine_variante_waehlen() {
    let db = Db::im_speicher().unwrap();
    let path = "Labels/9Z9-907-530-V2.clb";
    catalog(&db, path);
    let paket = Datenpaket::aus_text(&format!(r#"
[quelle]
name = "Synthetischer Diagnosebericht"
nur_lokal = true
[[hersteller]]
name = "Volkswagen"
[[hersteller.steuergeraet]]
name = "Prüfsteuergerät"
teilenummer = "9Z9907530AA"
[[hersteller.steuergeraet.diagnosereferenz.messwertfelder]]
block = 1
feld = 1
name = "Belegfeld"
labeldatei = "{path}"
"#), false).unwrap();
    db.paket_importieren(&paket, QuellArt::User).unwrap();
    let result = db.rohlabels("9Z9907530AA", &[0x46], None).unwrap();
    assert!(!matches!(result, Rohtreffer::Eindeutig { weg: Weg::Diagnosebericht, .. }), "{result:?}");
}

#[test]
fn dateiname_ohne_index_belegt_keine_indizierte_teilenummer() {
    let db = Db::im_speicher().unwrap();
    catalog(&db, "Labels/9Z9-907-111.lbl");
    assert!(matches!(db.rohlabels("9Z9907111", &[0x01], None).unwrap(), Rohtreffer::Eindeutig{..}));
    let result = db.rohlabels("9Z9907111AC", &[0x01], None).unwrap();
    assert!(!matches!(result, Rohtreffer::Eindeutig { .. }), "{result:?}");
}

#[test]
fn autoscan_mit_labeldatei_bleibt_im_bericht_vollstaendig() {
    let p = ecu_werkbank::scanprotokoll::lesen("Diagnoseprotokoll -- Prüfdatei\nAdresse 19: Prüfsteuergerät  Labeldatei: DRV/9Z9-907-530-V2.clb\nTeilenummer SW: 9Z9 907 530 AA\nKein Fehlercode gefunden.\n").unwrap();
    let scan = ecu_werkbank::scanprotokoll::als_scan(&p, "pruefauto");
    assert_eq!(scan.modules[0].address, Some(0x19));
    let out = serde_json::to_string(&scan).unwrap();
    assert!(out.contains("DRV/9Z9-907-530-V2.clb"), "{out}");
}

#[test]
fn autoscan_fehlertext_bleibt_beim_steuergeraet() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let p = temp("protokoll-dtc");
    std::env::set_var("VAG_DATA_DIR", p.join("db"));
    let in_file = p.join("scan.txt");
    std::fs::write(&in_file, "Montag,02,März,2026,09:15:30:12345\nDiagnoseprotokoll -- Prüfdatei\nVIN: WVWZZZ1KZ9W000042\nAdresse 19: Prüfsteuergerät\nTeilenummer SW: 9Z9 907 530 AA\n1 Fehler gefunden:\n45678 - Gerätespezifischer Testtext\n").unwrap();
    let result = ecu_werkbank::scanprotokoll::importieren(&in_file).unwrap();
    assert_eq!(result.fehler, 1);
    let eigene = ecu_werkbank::fehlertexte::alle();
    assert!(!eigene.contains_key("45678"), "{eigene:?}");
}

#[test]
fn reine_datenbanksicherung_kann_angesehen_werden() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let p = temp("backup-preview");
    std::env::set_var("VAG_DATA_DIR", p.join("db"));
    let stick = p.join("stick");
    std::fs::create_dir_all(&stick).unwrap();
    let db = Db::oeffnen(&p.join("db/fahrzeugdaten.sqlite")).unwrap();
    catalog(&db, "Labels/9Z9-907-111.lbl");
    drop(db);
    let (path, _) = ecu_werkbank::datensicherung::sichern(&stick, 2).unwrap();
    let inhalt = ecu_werkbank::datensicherung::inhalt(&path);
    assert!(inhalt.is_ok(), "{inhalt:?}");
}

#[test]
fn rueckspiel_fehler_aendert_keine_dateien() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let p = temp("backup-partial");
    let data = p.join("db");
    std::env::set_var("VAG_DATA_DIR", &data);
    let backup = p.join("archive-source");
    std::fs::create_dir_all(&backup).unwrap();
    std::fs::create_dir_all(data.join("b.txt")).unwrap();
    std::fs::write(backup.join("a.txt"), b"new").unwrap();
    std::fs::write(backup.join("b.txt"), b"content").unwrap();
    let path = p.join("archive.zip");
    ecu_werkbank::zip::zip_dir(&backup, &path, "ecu-werkbank-daten").unwrap();
    let result = ecu_werkbank::datensicherung::zurueckspielen(&path, true);
    assert!(result.is_err(), "{result:?}");
    assert!(!data.join("a.txt").exists(), "erste Datei wurde trotz Fehler übernommen");
}

#[test]
fn verspaetete_negative_uds_antwort_gehoert_nicht_zur_neuen_anfrage() {
    use ecu_werkbank::{transport::Transport, uds::Uds};
    use std::{cell::RefCell, collections::VecDeque};
    struct Sim(RefCell<VecDeque<Vec<u8>>>);
    impl Transport for Sim {
        fn send(&self, _: &[u8]) -> anyhow::Result<()> { Ok(()) }
        fn recv(&self) -> anyhow::Result<Vec<u8>> {
            self.0.borrow_mut().pop_front().ok_or_else(|| anyhow::anyhow!("Ende der Simulation"))
        }
    }
    let t = Sim(RefCell::new(VecDeque::from([vec![0x7f, 0x19, 0x31], vec![0x62, 0xf1, 0x87, 0x41]])));
    let result = Uds::new(&t).read_data_by_id(0xf187);
    assert!(matches!(result, Ok(ref data) if data.as_slice() == [0x41]), "{result:?}");
}

#[test]
fn gleichnamiger_katalog_ersetzt_kein_strukturiertes_paket() {
    let db = Db::im_speicher().unwrap();
    let paket = Datenpaket::aus_text(r#"
[quelle]
name = "Synthetischer Katalog"
[[fehler]]
code = "P0001"
text = "Prüftext"
"#,false).unwrap();
    db.paket_importieren(&paket, QuellArt::User).unwrap();
    catalog(&db, "Labels/9Z9-907-111.lbl");
    let quellen = db.quellen().unwrap();
    assert_eq!(quellen.len(), 2, "{quellen:?}");
}

#[test]
fn gleichlautende_weiterleitungen_mit_verschiedenen_zielen_bleiben_mehrdeutig() {
    let db = Db::im_speicher().unwrap();
    let katalog = Textkatalog::aus_text(r#"
[quelle]
name = "Synthetischer Weiterleitungskatalog"
[[quelle_datei]]
datei = "Labels/9Z9-907-111.lbl"
zeilen = ["REDIRECT,ZIEL.LBL"]
[[quelle_datei]]
datei = "Labels/DRV/9Z9-907-111.lbl"
zeilen = ["REDIRECT,ZIEL.LBL"]
[[quelle_datei]]
datei = "Labels/ZIEL.LBL"
zeilen = ["001,1,Prüffeld A"]
[[quelle_datei]]
datei = "Labels/DRV/ZIEL.LBL"
zeilen = ["001,1,Prüffeld B"]
"#).unwrap();
    db.textkatalog_importieren(&katalog).unwrap();
    let result = db.rohlabels("9Z9907111", &[0x19], None).unwrap();
    assert!(matches!(result, Rohtreffer::Offen(_)), "{result:?}");
}

#[test]
fn anonymisierte_aufnahme_enthaelt_keine_personenbezogenen_dateinamen() {
    let p = temp("anonym");
    let name = "Testkunde_AB-CD-123_Mitschnitt.log";
    let log = p.join(name);
    std::fs::write(&log, "").unwrap();
    let aufnahme = ecu_werkbank::aufnahme::Fahrzeug::laden(&log).unwrap();
    assert!(aufnahme.als_text(false).contains(name));
    assert!(!aufnahme.als_text(true).contains(name));
}
