//! Eine Datei in die Fahrzeug-Datenbank übernehmen und dabei selbst erkennen,
//! was sie ist: DBC, Datenpaket (TOML/JSON), eigene Label-Datei, CSV, ODX/PDX.
//! Gemeinsam für GUI (Werkzeuge → Fahrzeug-Datenbank, Hineinziehen) und CLI.

use super::{paket::Datenpaket, Db, ImportErgebnis, QuellArt};
use anyhow::{bail, Context, Result};
use std::path::Path;

/// Was erkannt wurde.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Art {
    Dbc,
    Datenpaket,
    Label,
    Csv,
    Odx,
    /// lokale Textsammlung (Kataloge mit Originalkennungen, nur Referenz)
    Textkatalog,
}

impl Art {
    pub fn text(self) -> String {
        match self {
            Art::Dbc => crate::tr!("CAN-Datenbank (DBC)"),
            Art::Datenpaket => crate::tr!("Datenpaket"),
            Art::Label => crate::tr!("Label-Datei"),
            Art::Csv => crate::tr!("CSV-Liste"),
            Art::Odx => crate::tr!("ODX/PDX (nur lokal)"),
            Art::Textkatalog => crate::tr!("Textkatalog (nur lokal)"),
        }
    }
}

/// Art einer Datei erkennen (Endung, bei TOML/JSON der Inhalt).
///
/// TOML wird dafür vollständig geparst und nach den Tabellen der obersten
/// Ebene unterschieden — so zählt `["quelle"]` genauso wie `[quelle]`, und
/// eine Zeile in einem mehrzeiligen Text kann nichts vortäuschen. Die strenge
/// Prüfung des Inhalts (unbekannte Felder, Pflichtangaben) macht danach der
/// jeweilige Leser.
pub fn erkennen(pfad: &Path) -> Result<Art> {
    let endung = pfad.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    Ok(match endung.as_str() {
        "dbc" => Art::Dbc,
        "csv" | "txt" => Art::Csv,
        "odx" | "pdx" | "odx-d" | "odx-c" | "odx-v" => Art::Odx,
        "json" => Art::Datenpaket,
        "toml" => {
            let text = std::fs::read_to_string(pfad).with_context(|| crate::tr!("{a} lesen", a = pfad.display()))?;
            toml_art(&text).with_context(|| pfad.display().to_string())?
        }
        _ => bail!(crate::tr!("Unbekannte Dateiart: {a} (erwartet .dbc, .toml, .json, .csv, .odx, .pdx)", a = pfad.display())),
    })
}

/// Art eines TOML-Texts nach seinen Tabellen der obersten Ebene.
pub fn toml_art(text: &str) -> Result<Art> {
    let wert: toml::Table = toml::from_str(text).context(crate::tr!("kein gültiges TOML"))?;
    let tabelle = |k: &str| wert.get(k).is_some_and(toml::Value::is_table);
    if tabelle("quelle") {
        if super::textkatalog::TABELLEN.iter().any(|k| wert.contains_key(*k)) {
            Ok(Art::Textkatalog)
        } else {
            Ok(Art::Datenpaket)
        }
    } else if tabelle("ecu") {
        Ok(Art::Label)
    } else {
        bail!(crate::tr!("weder Datenpaket ([quelle]) noch Label-Datei ([ecu])."))
    }
}

/// Datei übernehmen. `hersteller`: für DBC und ODX (Pflicht bei ODX);
/// `lizenz`: für DBC und CSV (ohne Lizenz bleibt es lokal).
pub fn datei(db: &Db, pfad: &Path, hersteller: &str, lizenz: &str) -> Result<(Art, String)> {
    let art = erkennen(pfad)?;
    let name = pfad.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let text = match art {
        Art::Dbc => {
            let roh = std::fs::read(pfad).with_context(|| crate::tr!("{a} lesen", a = pfad.display()))?;
            let dbc = crate::dbc::Dbc::lesen(&String::from_utf8_lossy(&roh));
            if dbc.botschaften.is_empty() {
                bail!(crate::tr!("Keine Botschaften in {a} gefunden.", a = name));
            }
            let h = (!hersteller.trim().is_empty()).then(|| db.hersteller(hersteller.trim(), &[], None)).transpose()?;
            db.dbc_importieren(&dbc, &name, lizenz, &pfad.display().to_string(), h)?.text()
        }
        Art::Datenpaket => {
            let p = Datenpaket::lesen(pfad)?;
            db.paket_importieren(&p, QuellArt::User)?.text()
        }
        Art::Label => {
            let lf = crate::labels::LabelFile::load(pfad)?;
            db.label_speichern(None, &lf)?;
            crate::tr!("1 Steuergerät ({a})", a = if lf.ecu.name.is_empty() { name.clone() } else { lf.ecu.name.clone() })
        }
        Art::Csv => db.csv_importieren(pfad, lizenz)?.text(),
        Art::Textkatalog => {
            let k = super::textkatalog::Textkatalog::lesen(pfad)?;
            db.textkatalog_importieren(&k)?.text()
        }
        Art::Odx => {
            if hersteller.trim().is_empty() {
                bail!(crate::tr!("Für ODX/PDX bitte den Hersteller angeben."));
            }
            let (p, a) = super::odx::lesen(pfad, hersteller.trim())?;
            let e: ImportErgebnis = db.paket_importieren_lokal(&p, a)?;
            e.text()
        }
    };
    Ok((art, text))
}

/// Vorschau: Die Datei wird in eine leere Datenbank im Speicher übernommen und
/// das Ergebnis zurückgegeben — so sieht man genau, was wohin käme, bevor die
/// eigene Datenbank angefasst wird.
pub fn vorschau(pfad: &Path, hersteller: &str, lizenz: &str) -> Result<(Art, String, super::inhalt::Inhalt)> {
    let probe = Db::im_speicher()?;
    let (art, text) = datei(&probe, pfad, hersteller, lizenz)?;
    let q = probe.quellen()?.into_iter().map(|q| q.id).max().ok_or_else(|| anyhow::anyhow!(crate::tr!("nichts übernommen")))?;
    Ok((art, text, probe.inhalt(q)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erkennt_und_uebernimmt() {
        let dir = std::env::temp_dir().join(format!("ecuwb-imp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let w = |n: &str, t: &str| {
            let p = dir.join(n);
            std::fs::write(&p, t).unwrap();
            p
        };
        let dbc = w("a.dbc", "BO_ 640 Motor_1: 8 XXX\n SG_ Drehzahl : 16|16@1+ (0.25,0) [0|16256] \"U/min\" XXX\n");
        let paket = w("p.toml", "[quelle]\nname = \"P\"\nlizenz = \"CC0-1.0\"\n\n[[hersteller]]\nname = \"Volkswagen\"\n\n[[hersteller.steuergeraet]]\nadresse = 0x09\nname = \"Bordnetz\"\n");
        let json = w("p.json", r#"{"quelle":{"name":"J"},"fehler":[{"code":"P0420","text":"Kat"}]}"#);
        let label = w("09.toml", "[ecu]\naddress = 0x17\nname = \"Kombi\"\n");
        let csv = w("f.csv", "code;text\nP0171;System zu mager\n");
        let kaputt = w("x.toml", "a = 1\n");
        assert_eq!(erkennen(&paket).unwrap(), Art::Datenpaket);
        assert_eq!(erkennen(&label).unwrap(), Art::Label);
        assert!(erkennen(&kaputt).is_err());
        assert!(erkennen(&dir.join("bild.png")).is_err());
        let db = Db::im_speicher().unwrap();
        assert_eq!(datei(&db, &dbc, "Volkswagen", "MIT").unwrap().0, Art::Dbc);
        assert_eq!(datei(&db, &paket, "", "").unwrap().0, Art::Datenpaket);
        assert_eq!(datei(&db, &json, "", "").unwrap().0, Art::Datenpaket);
        assert_eq!(datei(&db, &label, "", "").unwrap().0, Art::Label);
        assert_eq!(datei(&db, &csv, "", "").unwrap().0, Art::Csv);
        assert_eq!(db.fehlertext("P0420").unwrap().as_deref(), Some("Kat"));
        assert_eq!(db.fehlertext("P0171").unwrap().as_deref(), Some("System zu mager"));
        assert_eq!(db.eigene_labels().unwrap().len(), 1);
        // Vorschau ändert die eigene Datenbank nicht und zeigt dasselbe
        let (art, _, i) = vorschau(&paket, "", "").unwrap();
        assert_eq!(art, Art::Datenpaket);
        assert_eq!(i.steuergeraete[0].2.name, "Bordnetz");
        assert_eq!(i.steuergeraete[0].1, "Volkswagen");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Abnahme mit lokalen Dateien, die nie ins Repo kommen. Aufruf:
    /// `ECUWB_PAKET=… ECUWB_KATALOG=… cargo test --release abnahme_mit_lokalen_dateien -- --ignored`
    /// Erwartete Zahlen optional über ECUWB_ERWARTET="133,24089,3698,32351,199499,244,171447".
    /// Arbeitet nur in einem eigenen Datenordner (VAG_DATA_DIR) — die echte
    /// Datenbank und die Dateien selbst bleiben unberührt.
    #[test]
    #[ignore = "braucht lokale Dateien (ECUWB_PAKET, ECUWB_KATALOG)"]
    fn abnahme_mit_lokalen_dateien() {
        let (Ok(paket), Ok(katalog)) = (std::env::var("ECUWB_PAKET"), std::env::var("ECUWB_KATALOG")) else { panic!("ECUWB_PAKET und ECUWB_KATALOG setzen") };
        let (paket, katalog) = (std::path::PathBuf::from(paket), std::path::PathBuf::from(katalog));
        let erwartet: Vec<usize> = std::env::var("ECUWB_ERWARTET").unwrap_or_else(|_| "133,24089,3698,32351,199499,244,171447".into()).split(',').map(|z| z.trim().parse().unwrap()).collect();
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("ecuwb-abnahme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("VAG_DATA_DIR", &dir);
        let vorher = |p: &std::path::Path| std::fs::metadata(p).map(|m| (m.len(), m.modified().ok())).unwrap();
        let (vp, vk) = (vorher(&paket), vorher(&katalog));

        // 1. Vorschau beider Dateien — nichts landet in der Nutzer-Datenbank
        let (art, _, i) = vorschau(&paket, "", "").unwrap();
        assert_eq!(art, Art::Datenpaket);
        let fehler = i.fehler.len() + i.steuergeraete.iter().map(|(_, _, s)| s.fehler.len()).sum::<usize>();
        let refs: usize = i.steuergeraete.iter().map(|(_, _, s)| s.diagnosereferenz.anzahl()).sum();
        assert_eq!((i.steuergeraete.len(), fehler, refs), (erwartet[0], erwartet[1], erwartet[2]));
        assert!(!i.quelle.ist_teilbar());
        let (art, text, i) = vorschau(&katalog, "", "").unwrap();
        assert_eq!(art, Art::Textkatalog, "{text}");
        assert_eq!(i.katalog, (erwartet[3], erwartet[4], erwartet[5], erwartet[6]));
        assert!(i.steuergeraete.is_empty() && !i.quelle.ist_teilbar());
        assert!(!super::super::standard_pfad().exists(), "Vorschau legt keine Datenbank an");

        // 2. Cache: ohne Datenbank leer, nach Import erst nach dem Neuladen gefüllt
        assert!(crate::service::datenbank_wissen("5K0920860F").namen.is_empty());
        let db = Db::oeffnen(&super::super::standard_pfad()).unwrap();
        for _ in 0..2 {
            datei(&db, &paket, "", "").unwrap();
            datei(&db, &katalog, "", "").unwrap();
        }
        db.festschreiben().unwrap();
        assert_eq!(db.quellen().unwrap().len(), 2, "Neuimport ersetzt");
        assert!(crate::service::datenbank_wissen("5K0920860F").namen.is_empty(), "noch der alte Zwischenspeicher");
        crate::service::datenbank_neu_laden();
        assert!(!crate::service::datenbank_wissen("5K0920860F").namen.is_empty(), "nach dem Neuladen da");
        let labels = crate::labels::LabelDb::load_dir(&dir.join("labels")).unwrap();
        assert!(labels.dtc_description("00004").is_some());

        // 3. Löschen nach Quelle: alles weg, Katalog leer
        for q in db.quellen().unwrap() {
            assert!(db.quelle_entfernen(q.id).unwrap());
        }
        assert_eq!(db.katalog_suchen("0", super::super::textkatalog::Suchfeld::Alles, 1).unwrap().1, 0);
        assert!(db.fehlertext("00004").unwrap().is_none() && db.wissen_zur_teilenummer("5K0920860F").unwrap().is_none());
        let stat: std::collections::HashMap<_, _> = db.statistik().unwrap().into_iter().collect();
        assert_eq!((stat["ecu"], stat["dtc"], stat["text_catalog"]), (0, 0, 0));

        assert_eq!((vorher(&paket), vorher(&katalog)), (vp, vk), "Originaldateien unverändert");
        drop(db);
        std::env::remove_var("VAG_DATA_DIR");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
