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
    erkennen_mit(pfad, None)
}

/// Wie [`erkennen`]; `text`: schon gelesener Inhalt (dann wird die Datei nicht noch einmal gelesen).
fn erkennen_mit(pfad: &Path, text: Option<&str>) -> Result<Art> {
    let endung = pfad.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    Ok(match endung.as_str() {
        "dbc" => Art::Dbc,
        "csv" | "txt" => Art::Csv,
        "odx" | "pdx" | "odx-d" | "odx-c" | "odx-v" => Art::Odx,
        "json" => Art::Datenpaket,
        "toml" => {
            let gelesen;
            let text = match text {
                Some(t) => t,
                None => {
                    gelesen = std::fs::read_to_string(pfad).with_context(|| crate::tr!("{a} lesen", a = pfad.display()))?;
                    &gelesen
                }
            };
            toml_art(text).with_context(|| pfad.display().to_string())?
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
    datei_mit(db, pfad, None, hersteller, lizenz)
}

/// Wie [`datei`]. `roh`: schon gelesener Inhalt der Datei — DBC, Datenpaket,
/// Textkatalog und Label-Datei werden dann genau aus diesen Bytes übernommen
/// (die Datei wird nicht noch einmal gelesen). CSV, ODX/PDX und Formate von
/// Plugins lesen weiter selbst vom Pfad.
fn datei_mit(db: &Db, pfad: &Path, roh: Option<&[u8]>, hersteller: &str, lizenz: &str) -> Result<(Art, String)> {
    // Text nur bei TOML/JSON — DBC (Latin-1 möglich), CSV, ODX/PDX bleiben Bytes bzw. Pfad
    let textartig = pfad.extension().is_some_and(|e| e.eq_ignore_ascii_case("toml") || e.eq_ignore_ascii_case("json"));
    let text: Option<String> = match roh {
        Some(r) if textartig => Some(std::str::from_utf8(r).map_err(|_| anyhow::anyhow!(crate::tr!("{a} lesen: kein UTF-8-Text", a = pfad.display())))?.to_string()),
        _ => None,
    };
    // eigenes Format eines Plugins (nur Endungen, die das Programm nicht selbst kennt)
    let erkannt = erkennen_mit(pfad, text.as_deref());
    if erkannt.is_err() {
        if let Some((p, i)) = crate::plugins::importer_fuer(pfad) {
            let text = crate::plugins::importieren(&p, &i, pfad)?;
            let paket = Datenpaket::aus_text(&text, false)?;
            let e = db.paket_importieren(&paket, QuellArt::User)?;
            return Ok((Art::Datenpaket, crate::tr!("über Plugin „{a}“ ({b}): {c}", a = p.kopf.name, b = i.name, c = e.text())));
        }
    }
    let art = erkannt?;
    let name = pfad.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let lesen = || -> Result<String> {
        match &text {
            Some(t) => Ok(t.clone()),
            None => std::fs::read_to_string(pfad).with_context(|| crate::tr!("{a} lesen", a = pfad.display())),
        }
    };
    let text = match art {
        Art::Dbc => {
            let roh = match roh {
                Some(r) => r.to_vec(),
                None => std::fs::read(pfad).with_context(|| crate::tr!("{a} lesen", a = pfad.display()))?,
            };
            let dbc = crate::dbc::Dbc::lesen(&String::from_utf8_lossy(&roh));
            if dbc.botschaften.is_empty() {
                bail!(crate::tr!("Keine Botschaften in {a} gefunden.", a = name));
            }
            let h = (!hersteller.trim().is_empty()).then(|| db.hersteller(hersteller.trim(), &[], None)).transpose()?;
            db.dbc_importieren(&dbc, &name, lizenz, &pfad.display().to_string(), h)?.text()
        }
        Art::Datenpaket => {
            let t = lesen()?;
            let json = pfad.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) || t.trim_start().starts_with('{');
            let p = Datenpaket::aus_text(&t, json).with_context(|| crate::tr!("{a} ist kein gültiges Datenpaket", a = pfad.display()))?;
            db.paket_importieren(&p, QuellArt::User)?.text()
        }
        Art::Label => {
            let lf = crate::labels::LabelFile::parse(&lesen()?).with_context(|| crate::tr!("Label-Datei ungültig: {a}", a = pfad.display()))?;
            db.label_speichern(None, &lf)?;
            crate::tr!("1 Steuergerät ({a})", a = if lf.ecu.name.is_empty() { name.clone() } else { lf.ecu.name.clone() })
        }
        Art::Csv => db.csv_importieren(pfad, lizenz)?.text(),
        Art::Textkatalog => {
            let k = super::textkatalog::Textkatalog::aus_text(&lesen()?).with_context(|| crate::tr!("{a} ist kein gültiger Textkatalog", a = pfad.display()))?;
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
    let g = pruefen(pfad, hersteller, lizenz, &|_| {})?;
    Ok((g.art, g.text, g.inhalt))
}

/// Fingerabdruck von Bytes (siehe [`fingerabdruck`]).
fn hash(roh: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    roh.hash(&mut h);
    h.finish()
}

/// Fingerabdruck des Datei-Inhalts — damit genau die geprüfte Fassung übernommen wird.
pub fn fingerabdruck(pfad: &Path) -> Result<u64> {
    let roh = std::fs::read(pfad).with_context(|| crate::tr!("{a} lesen", a = pfad.display()))?;
    Ok(hash(&roh))
}

/// Ergebnis von [`pruefen`]: die geprüfte Datei ohne Bezug zur eigenen Datenbank.
#[derive(Debug, Clone)]
pub struct Geprueft {
    pub art: Art,
    pub text: String,
    pub inhalt: super::inhalt::Inhalt,
    /// Fingerabdruck genau der Bytes, aus denen die Vorschau entstand
    pub fingerabdruck: u64,
}

/// Arbeitsschritt der Prüfung (für eine Fortschrittsanzeige).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schritt {
    Lesen,
    /// Inhalt prüfen und probeweise in eine leere Datenbank im Speicher eintragen
    Probeimport,
    /// Inhalt der Probe zusammenstellen
    Zusammenstellen,
    /// mit der eigenen Datenbank abgleichen (welche Quelle ersetzt würde)
    Abgleich,
    /// in die eigene Datenbank übernehmen
    Uebernehmen,
}

impl Schritt {
    pub fn text(self) -> String {
        match self {
            Schritt::Lesen => crate::tr!("Datei lesen"),
            Schritt::Probeimport => crate::tr!("Inhalt prüfen und probeweise eintragen"),
            Schritt::Zusammenstellen => crate::tr!("Vorschau zusammenstellen"),
            Schritt::Abgleich => crate::tr!("mit der eigenen Datenbank abgleichen"),
            Schritt::Uebernehmen => crate::tr!("in die eigene Datenbank übernehmen"),
        }
    }
}

/// Datei prüfen, ohne die eigene Datenbank zu brauchen: einmal lesen, Fingerabdruck
/// dieser Bytes, Probe-Import genau dieser Bytes in eine leere Datenbank im
/// Speicher. Darf lange dauern (große Kataloge) — darum ohne gemeinsame Verbindung.
pub fn pruefen(pfad: &Path, hersteller: &str, lizenz: &str, melden: &dyn Fn(Schritt)) -> Result<Geprueft> {
    melden(Schritt::Lesen);
    let roh = std::fs::read(pfad).with_context(|| crate::tr!("{a} lesen", a = pfad.display()))?;
    let fp = hash(&roh);
    melden(Schritt::Probeimport);
    let probe = Db::im_speicher()?;
    let (art, text) = datei_mit(&probe, pfad, Some(&roh), hersteller, lizenz)?;
    melden(Schritt::Zusammenstellen);
    let q = probe.quellen()?.into_iter().map(|q| q.id).max().ok_or_else(|| anyhow::anyhow!(crate::tr!("nichts übernommen")))?;
    Ok(Geprueft { art, text, inhalt: probe.inhalt(q)?, fingerabdruck: fp })
}

/// Ergebnis von [`vorschau_gegen`].
#[derive(Debug, Clone)]
pub struct Vorschau {
    pub art: Art,
    pub text: String,
    pub inhalt: super::inhalt::Inhalt,
    /// Vorhandene Quelle, die beim Übernehmen ersetzt würde (gleicher Name, gleiche Art),
    /// mit der Zusammenfassung ihres jetzigen Inhalts.
    pub ersetzt: Option<(super::Quelle, String)>,
    /// Fingerabdruck der geprüften Datei (siehe [`datei_wie_geprueft`])
    pub fingerabdruck: u64,
}

impl Vorschau {
    /// Satz „ersetzt die vorhandene Quelle …“ (None, wenn sie neu dazukommt).
    pub fn ersetzt_text(&self) -> Option<String> {
        let (q, alt) = self.ersetzt.as_ref()?;
        Some(crate::tr!(
            "Ersetzt die vorhandene Quelle „{a}“ (Version {b}, übernommen {c}). Bisher: {d} — danach: {e}",
            a = q.name,
            b = if q.version.is_empty() { "–" } else { &q.version },
            c = q.importiert,
            d = alt,
            e = self.inhalt.zusammenfassung()
        ))
    }
}

/// Geprüfte Datei mit der eigenen Datenbank `db` abgleichen: welche Quelle beim
/// Übernehmen ersetzt würde. Nur lesen, kurz.
pub fn abgleichen(db: &Db, g: Geprueft) -> Result<Vorschau> {
    // nur diese Arten ersetzen beim Übernehmen eine Quelle mit gleichem Namen
    let ersetzt = if matches!(g.art, Art::Datenpaket | Art::Textkatalog | Art::Odx) {
        let import = if g.art == Art::Textkatalog { super::Importart::Textkatalog } else { super::Importart::Paket };
        match db.quellen()?.into_iter().find(|q| q.art == g.inhalt.quelle.art && q.name == g.inhalt.quelle.name && import.ersetzt(q.import)) {
            Some(q) => {
                let alt = db.inhalt(q.id)?.zusammenfassung();
                Some((q, alt))
            }
            None => None,
        }
    } else {
        None
    };
    Ok(Vorschau { art: g.art, text: g.text, inhalt: g.inhalt, ersetzt, fingerabdruck: g.fingerabdruck })
}

/// Vorschau wie [`vorschau`], dazu: welche Quelle der eigenen Datenbank `db` beim
/// Übernehmen ersetzt würde, und der Fingerabdruck der geprüften Datei.
/// (Die GUI ruft [`pruefen`] und [`abgleichen`] getrennt auf, damit die lange
/// Prüfung die gemeinsame Verbindung nicht sperrt.)
pub fn vorschau_gegen(db: &Db, pfad: &Path, hersteller: &str, lizenz: &str) -> Result<Vorschau> {
    abgleichen(db, pruefen(pfad, hersteller, lizenz, &|_| {})?)
}

/// Datei übernehmen — aber nur, wenn sie noch genau so ist wie in der Vorschau.
/// Die Datei wird dafür einmal gelesen; übernommen werden genau die Bytes, deren
/// Fingerabdruck geprüft wurde (DBC, Datenpaket, Textkatalog, Label-Datei).
pub fn datei_wie_geprueft(db: &Db, pfad: &Path, hersteller: &str, lizenz: &str, fp: u64) -> Result<(Art, String)> {
    let roh = std::fs::read(pfad).with_context(|| crate::tr!("{a} lesen", a = pfad.display()))?;
    if hash(&roh) != fp {
        bail!(crate::tr!("{a} hat sich seit der Vorschau geändert — nichts übernommen. Bitte erneut prüfen.", a = pfad.display()));
    }
    datei_mit(db, pfad, Some(&roh), hersteller, lizenz)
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
        // Vorschau gegen die eigene Datenbank: „P“ gibt es schon → wird ersetzt
        let v = vorschau_gegen(&db, &paket, "", "").unwrap();
        let t = v.ersetzt_text().expect("ersetzt vorhandene Quelle");
        assert!(t.contains("„P“"), "{t}");
        assert!(vorschau_gegen(&Db::im_speicher().unwrap(), &paket, "", "").unwrap().ersetzt.is_none());
        // Datei nach der Vorschau geändert: nicht übernehmen
        std::fs::write(&paket, "[quelle]\nname = \"P\"\nlizenz = \"CC0-1.0\"\n").unwrap();
        let e = datei_wie_geprueft(&db, &paket, "", "", v.fingerabdruck).unwrap_err();
        assert!(format!("{e:#}").contains("seit der Vorschau geändert"), "{e:#}");
        assert_eq!(db.inhalt(v.ersetzt.as_ref().unwrap().0.id).unwrap().steuergeraete.len(), 1, "alte Quelle unberührt");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Datenpaket und Textkatalog mit demselben Namen bestehen nebeneinander; ein
    /// Neuimport ersetzt nur die Quelle seiner Importart und behält ihre Nummer.
    #[test]
    fn gleichnamige_quellen_verschiedener_importart() {
        let dir = std::env::temp_dir().join(format!("ecuwb-imp-art-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let w = |n: &str, t: &str| {
            let p = dir.join(n);
            std::fs::write(&p, t).unwrap();
            p
        };
        let paket = w("p.toml", "[quelle]\nname = \"Gleich\"\n[[fehler]]\ncode = \"P0001\"\ntext = \"Prüftext 1\"\n");
        let katalog = w("k.toml", "[quelle]\nname = \"Gleich\"\n[[quelle_datei]]\ndatei = \"Labels/9Z9-907-111.lbl\"\nzeilen = [\"001,1,Prüffeld\"]\n");
        let db = Db::im_speicher().unwrap();
        datei(&db, &paket, "", "").unwrap();
        // Vorschau des Katalogs: ersetzt nichts, obwohl der Name gleich ist
        let v = vorschau_gegen(&db, &katalog, "", "").unwrap();
        assert_eq!(v.art, Art::Textkatalog);
        assert!(v.ersetzt.is_none(), "{:?}", v.ersetzt_text());
        datei(&db, &katalog, "", "").unwrap();
        let q = db.quellen().unwrap();
        assert_eq!(q.iter().map(|q| q.import).collect::<Vec<_>>(), [super::super::Importart::Paket, super::super::Importart::Textkatalog]);
        let (p_id, k_id) = (q[0].id, q[1].id);
        // Neuimport des Pakets: Vorschau nennt nur das Paket, Nummer bleibt, Katalog unberührt
        std::fs::write(&paket, "[quelle]\nname = \"Gleich\"\n[[fehler]]\ncode = \"P0001\"\ntext = \"Prüftext 2\"\n").unwrap();
        let v = vorschau_gegen(&db, &paket, "", "").unwrap();
        assert_eq!(v.ersetzt.as_ref().map(|(q, _)| q.id), Some(p_id));
        datei(&db, &paket, "", "").unwrap();
        assert_eq!(db.fehlertext("P0001").unwrap().as_deref(), Some("Prüftext 2"));
        let q = db.quellen().unwrap();
        assert_eq!(q.iter().map(|q| q.id).collect::<Vec<_>>(), [p_id, k_id]);
        assert_eq!(db.katalog_anzahl(k_id).unwrap().3, 1);
        // Neuimport des Katalogs: dieselbe Nummer, Paket unberührt
        assert_eq!(vorschau_gegen(&db, &katalog, "", "").unwrap().ersetzt.map(|(q, _)| q.id), Some(k_id));
        datei(&db, &katalog, "", "").unwrap();
        assert_eq!(db.quellen().unwrap().iter().map(|q| q.id).collect::<Vec<_>>(), [p_id, k_id]);
        assert_eq!(db.fehlertext("P0001").unwrap().as_deref(), Some("Prüftext 2"));
        // Entfernen trifft nur die gewählte
        assert!(db.quelle_entfernen(k_id).unwrap());
        assert_eq!(db.quellen().unwrap().len(), 1);
        assert_eq!(db.fehlertext("P0001").unwrap().as_deref(), Some("Prüftext 2"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Zeitmessung der Vorschau je Phase, mit einer großen lokalen Datei:
    /// `ECUWB_DATEI=… cargo test --release zeitmessung_vorschau -- --ignored --nocapture`
    /// Misst außerdem, wie lange ein Zugriff wie der der Oberfläche (je Bild
    /// `statistik` und `quellen`) währenddessen auf die gemeinsame Verbindung wartet.
    #[test]
    #[ignore = "braucht eine lokale Datei (ECUWB_DATEI)"]
    fn zeitmessung_vorschau() {
        use std::time::Instant;
        let pfad = std::path::PathBuf::from(std::env::var("ECUWB_DATEI").expect("ECUWB_DATEI setzen"));
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("ecuwb-zeit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("VAG_DATA_DIR", &dir);
        let mess = |name: &str, f: &mut dyn FnMut()| {
            let t = Instant::now();
            f();
            eprintln!("{name:<42} {:>8.0} ms", t.elapsed().as_secs_f64() * 1000.0);
        };
        mess("Fingerabdruck (Datei lesen + Hash)", &mut || {
            fingerabdruck(&pfad).unwrap();
        });
        mess("erkennen (TOML vollständig parsen)", &mut || {
            erkennen(&pfad).unwrap();
        });
        let probe = Db::im_speicher().unwrap();
        mess("datei() in leere Speicher-DB", &mut || {
            datei(&probe, &pfad, "", "").unwrap();
        });
        let q = probe.quellen().unwrap().into_iter().map(|q| q.id).max().unwrap();
        mess("inhalt() der Vorschau-Quelle", &mut || {
            probe.inhalt(q).unwrap();
        });
        mess("statistik() mit Daten", &mut || {
            probe.statistik().unwrap();
        });
        mess("quellen() mit Daten", &mut || {
            probe.quellen().unwrap();
        });
        // Wie in der GUI: Vorschau im Hintergrund unter mit_db, die Oberfläche fragt je Bild
        let gesamt = Instant::now();
        let p2 = pfad.clone();
        let h = std::thread::spawn(move || super::super::eigen::mit_db(|d| vorschau_gegen(d, &p2, "", "")).unwrap());
        std::thread::sleep(std::time::Duration::from_millis(50));
        let t = Instant::now();
        super::super::eigen::mit_db(|d| d.statistik()).unwrap();
        let warte = t.elapsed();
        h.join().unwrap();
        eprintln!("{:<42} {:>8.0} ms", "vorschau_gegen unter mit_db (gesamt)", gesamt.elapsed().as_secs_f64() * 1000.0);
        eprintln!("{:<42} {:>8.0} ms", "UI-Zugriff wartet währenddessen", warte.as_secs_f64() * 1000.0);
        std::env::remove_var("VAG_DATA_DIR");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Abnahme mit lokalen Dateien, die nie ins Repo kommen. Aufruf:
    /// `ECUWB_PAKET=… ECUWB_KATALOG=… cargo test --release abnahme_mit_lokalen_dateien -- --ignored`
    /// Erwartete Zahlen optional über ECUWB_ERWARTET="133,24090,3710,32351,199499,244,171661".
    /// Arbeitet nur in einem eigenen Datenordner (VAG_DATA_DIR) — die echte
    /// Datenbank und die Dateien selbst bleiben unberührt.
    #[test]
    #[ignore = "braucht lokale Dateien (ECUWB_PAKET, ECUWB_KATALOG)"]
    fn abnahme_mit_lokalen_dateien() {
        let (Ok(paket), Ok(katalog)) = (std::env::var("ECUWB_PAKET"), std::env::var("ECUWB_KATALOG")) else { panic!("ECUWB_PAKET und ECUWB_KATALOG setzen") };
        let (paket, katalog) = (std::path::PathBuf::from(paket), std::path::PathBuf::from(katalog));
        let erwartet: Vec<usize> = std::env::var("ECUWB_ERWARTET").unwrap_or_else(|_| "133,24090,3710,32351,199499,244,171661".into()).split(',').map(|z| z.trim().parse().unwrap()).collect();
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
