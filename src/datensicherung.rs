//! Automatische Datensicherung: der ganze Datenordner (Fahrzeuge, Scans,
//! Sicherungen, eigene Texte) und die eigenen Labels als ZIP in einen Ordner
//! nach Wahl — z. B. USB-Stick oder Cloud-Ordner. Die GUI sichert beim Start
//! von selbst, wenn die letzte Sicherung älter als eingestellt ist und der
//! Zielordner erreichbar ist (Stick eingesteckt). Ältere Sicherungen werden
//! bis auf die neuesten N gelöscht.
//!
//! Inhalt des ZIP:
//! - `ecu-werkbank-daten/`: Daten als lesbare Dateien (Fahrzeuge, Dokumente, eigene Texte)
//! - `ecu-werkbank-labels/`: eigene Labels
//! - `ecu-werkbank-datenbank/fahrzeugdaten.sqlite`: stimmige Kopie der ganzen
//!   Fahrzeug-Datenbank, also auch **importierte Diagnosequellen** (ODX/PDX,
//!   Textkataloge, DBC …). Solche Quellen sind oft nur für den eigenen Gebrauch
//!   lizenziert — die Sicherung ist dann **nicht zur Weitergabe** bestimmt
//!   (steht in `LIESMICH.txt` im ZIP). Zum Weitergeben gibt es die Exporte
//!   (`db export`, Fahrzeug-ZIP), die lokale Quellen auslassen.
//!
//! Einspielen: Sicherungen älterer Versionen (ohne Datenbank-Kopie, auch
//! `vag-diag-…`) gehen weiter. Die Datenbank-Kopie ersetzt die vorhandene
//! Datenbank nur, wenn diese noch keine eigenen Inhalte hat (neuer Rechner —
//! die leere Quelle „Eigene Labels“ und reine Einstellungen zählen nicht) oder
//! ausdrücklich überschrieben wird; die Einstellungen dieses Rechners bleiben; die bisherige wird vorher daneben
//! gelegt (`fahrzeugdaten.vor-zurueckspielen-….sqlite`).

use crate::tr;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const PREFIX: &str = "ecu-werkbank-sicherung";
/// Ordnernamen im ZIP
const DATEN: &str = "ecu-werkbank-daten";
const LABELS: &str = "ecu-werkbank-labels";
/// Stimmige Kopie der ganzen Fahrzeug-Datenbank (mit importierten Quellen)
const DATENBANK: &str = "ecu-werkbank-datenbank";
const DB_DATEI: &str = "fahrzeugdaten.sqlite";
/// Namen aus der Zeit vor der Umbenennung (vag-diag) — solche Sicherungen
/// werden weiter erkannt, aufgeräumt und eingespielt.
const ALT_PREFIX: &str = "vag-diag-sicherung";
const ALT_DATEN: &str = "vag-diag-daten";
const ALT_LABELS: &str = "vag-diag-labels";

/// Datum/Uhrzeit-Teil eines Sicherungsnamens (ohne Präfix), sonst None.
fn zeitstempel(name: &str) -> Option<&str> {
    let rest = name.strip_prefix(PREFIX).or_else(|| name.strip_prefix(ALT_PREFIX))?;
    rest.ends_with(".zip").then_some(rest)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Einstellung {
    /// Zielordner (leer = keine automatische Sicherung)
    #[serde(default)]
    pub ziel: String,
    /// Alle wie viele Tage
    #[serde(default = "sieben")]
    pub tage: u32,
    /// Wie viele Sicherungen bleiben liegen
    #[serde(default = "acht")]
    pub behalten: usize,
    /// Unix-Zeit der letzten Sicherung
    #[serde(default)]
    pub zuletzt: u64,
}

fn sieben() -> u32 {
    7
}
fn acht() -> usize {
    8
}

impl Default for Einstellung {
    fn default() -> Self {
        Self { ziel: String::new(), tage: sieben(), behalten: acht(), zuletzt: 0 }
    }
}

fn pfad() -> PathBuf {
    crate::history::data_dir().join("datensicherung.toml")
}

pub fn laden() -> Einstellung {
    crate::ablage::lesen(pfad()).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
}

pub fn speichern(e: &Einstellung) -> Result<()> {
    let p = pfad();
    std::fs::create_dir_all(p.parent().expect("hat Eltern"))?;
    crate::ablage::schreiben(&p, toml::to_string(e)?).with_context(|| tr!("Schreiben: {a}", a = p.display()))
}

impl Einstellung {
    /// Ist eine Sicherung dran (eingerichtet, Ziel erreichbar, lange genug her)?
    pub fn faellig(&self, jetzt: u64) -> bool {
        !self.ziel.trim().is_empty() && Path::new(self.ziel.trim()).is_dir() && jetzt.saturating_sub(self.zuletzt) >= u64::from(self.tage.max(1)) * 86_400
    }

    /// Wäre fällig, wenn der Ordner da wäre?
    pub fn faellig_ohne_ziel(&self, jetzt: u64) -> bool {
        !self.ziel.trim().is_empty() && jetzt.saturating_sub(self.zuletzt) >= u64::from(self.tage.max(1)) * 86_400
    }

    /// Eingerichtet, aber der Ordner fehlt gerade (z. B. Stick nicht eingesteckt)?
    pub fn ziel_fehlt(&self) -> bool {
        !self.ziel.trim().is_empty() && !Path::new(self.ziel.trim()).is_dir()
    }
}

/// Vorhandene Sicherungen im Ordner, neueste zuerst.
pub fn liste(ziel: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(ziel)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).and_then(zeitstempel).is_some())
        .collect();
    // Name enthält Datum und Uhrzeit → ohne Präfix sortiert = Zeitordnung
    // (alte und neue Namen gemischt); zwei aus derselben Sekunde heißen
    // `…_HHMMSS.zip` und `…_HHMMSS-2.zip` — die Nummer zählt danach
    let key = |p: &PathBuf| {
        let rest = p.file_name().and_then(|n| n.to_str()).and_then(zeitstempel).unwrap_or("");
        let rest = rest.strip_suffix(".zip").unwrap_or(rest);
        match rest.rsplit_once('_') {
            Some((datum, nach)) => {
                let (zeit, n) = nach.split_once('-').map(|(z, n)| (z, n.parse::<u32>().unwrap_or(1))).unwrap_or((nach, 1));
                (format!("{datum}_{zeit}"), n)
            }
            None => (rest.to_string(), 1),
        }
    };
    v.sort_by_key(|p| std::cmp::Reverse(key(p)));
    v
}

/// Jetzt sichern. Gibt (ZIP-Datei, Anzahl Dateien) zurück.
pub fn sichern(ziel: &Path, behalten: usize) -> Result<(PathBuf, usize)> {
    let daten = crate::history::data_dir();
    if !ziel.is_dir() {
        bail!(tr!("Sicherungsordner nicht gefunden: {a} (USB-Stick eingesteckt?)", a = ziel.display()));
    }
    let (z, d) = (ziel.canonicalize().unwrap_or_else(|_| ziel.to_path_buf()), daten.canonicalize().unwrap_or_else(|_| daten.clone()));
    if z.starts_with(&d) {
        bail!(tr!("Der Sicherungsordner darf nicht im Datenordner liegen — bitte z. B. einen USB-Stick oder Cloud-Ordner wählen."));
    }
    std::fs::create_dir_all(&daten)?;
    // Fahrzeug-Datenbank: offene Änderungen in die Hauptdatei schreiben, damit die
    // Kopie im ZIP für sich allein stimmig ist (sonst stünde ein Teil nur in *-wal)
    if crate::db::standard_pfad().exists() {
        crate::db::eigen::mit_db(|db| db.festschreiben()).context(tr!("Fahrzeug-Datenbank für die Sicherung vorbereiten"))?;
    }
    // Inhalt wie früher als lesbare Dateien zusammenstellen: Dokumente, Einträge der
    // Ablage, eigene Texte als *.toml und eigene Labels als Label-Dateien — so lässt
    // sich die Sicherung ohne Programm lesen und auch in ältere Versionen einspielen.
    let stufe = std::env::temp_dir().join(format!("ecu-werkbank-sicherung-{}-{}", std::process::id(), crate::report::unix_now()));
    let _ = std::fs::remove_dir_all(&stufe);
    let (s_daten, s_labels) = (stufe.join("daten"), stufe.join("labels"));
    std::fs::create_dir_all(&s_daten)?;
    crate::ablage::als_ordner(&daten, &s_daten)?;
    crate::db::eigen::ausgeben(&s_daten)?;
    let mit_labels = crate::db::labels::ausgeben(&s_labels)? > 0;
    let mut ordner: Vec<(&Path, &str)> = vec![(&s_daten, DATEN)];
    if mit_labels {
        ordner.push((&s_labels, LABELS));
    }
    // ganze Datenbank (importierte Quellen) als stimmige Kopie
    let s_db = stufe.join("datenbank");
    if crate::db::standard_pfad().exists() {
        std::fs::create_dir_all(&s_db)?;
        let lokal = crate::db::eigen::mit_db(|db| {
            db.sichern(&s_db.join(DB_DATEI))?;
            Ok(db.quellen()?.into_iter().filter(|q| !q.ist_teilbar()).map(|q| q.name).collect::<Vec<_>>())
        })
        .context(tr!("Kopie der Fahrzeug-Datenbank anlegen"))?;
        let mut t = tr!("ECUWerkbank-Datensicherung\n\nfahrzeugdaten.sqlite ist eine vollständige Kopie der Fahrzeug-Datenbank, mit allen importierten Diagnosequellen.\nNur zum Zurückspielen auf eigenen Rechnern: ecu-werkbank datensicherung-zurueck <ZIP>\n");
        if !lokal.is_empty() {
            t.push_str(&tr!("\nNICHT WEITERGEBEN: Die Sicherung enthält Quellen, die nur lokal genutzt werden dürfen:\n"));
            for n in &lokal {
                t.push_str(&format!("  - {n}\n"));
            }
        }
        std::fs::write(s_db.join("LIESMICH.txt"), t)?;
        ordner.push((&s_db, DATENBANK));
    }
    // erst in eine eigene Zwischendatei schreiben — eine halbe Datei soll nie wie eine
    // Sicherung aussehen; danach unter einem Namen ablegen, den kein anderes Programm
    // gleichzeitig bekommt (zwei Sicherungen in derselben Sekunde)
    let teil = crate::vehicle::zwischendatei(ziel, PREFIX);
    let n = crate::zip::zip_dirs(&ordner, &teil);
    let _ = std::fs::remove_dir_all(&stufe);
    let n = match n {
        Ok(n) => n,
        Err(e) => {
            let _ = std::fs::remove_file(&teil);
            return Err(e);
        }
    };
    let fertig = match crate::vehicle::ablegen_frei(&teil, ziel, PREFIX, "zip") {
        Ok(p) => p,
        Err(e) => {
            let _ = std::fs::remove_file(&teil);
            return Err(anyhow::Error::from(e).context(tr!("Schreiben: {a}", a = ziel.display())));
        }
    };
    for alt in liste(ziel).into_iter().skip(behalten.max(1)) {
        let _ = std::fs::remove_file(alt);
    }
    let mut e = laden();
    e.zuletzt = crate::report::unix_now();
    speichern(&e)?;
    Ok((fertig, n))
}

/// Was beim Einspielen mit der Datenbank-Kopie der Sicherung passiert ist.
#[derive(Debug, Clone, PartialEq)]
pub enum DbEinspielen {
    /// Sicherung ohne Datenbank-Kopie (ältere Version)
    KeineKopie,
    /// eingespielt; die bisherige Datenbank liegt (falls vorhanden) hier
    Eingespielt(Option<PathBuf>),
    /// nicht eingespielt: die vorhandene Datenbank hat schon eigene Inhalte
    Behalten,
}

/// Ergebnis von [`zurueckspielen`].
#[derive(Debug, Clone, PartialEq)]
pub struct Eingespielt {
    pub ein: usize,
    pub ueber: usize,
    pub datenbank: DbEinspielen,
}

impl Eingespielt {
    /// Meldung für Terminal und Oberfläche.
    pub fn text(&self) -> String {
        let mut t = tr!("Eingespielt: {a} Datei(en), {b} schon vorhanden (unverändert).", a = self.ein, b = self.ueber);
        match &self.datenbank {
            DbEinspielen::KeineKopie => {}
            DbEinspielen::Eingespielt(None) => t.push_str(&tr!(" Fahrzeug-Datenbank (mit importierten Quellen) eingespielt.")),
            DbEinspielen::Eingespielt(Some(p)) => t.push_str(&tr!(" Fahrzeug-Datenbank (mit importierten Quellen) eingespielt; die bisherige liegt in {a}.", a = p.display())),
            DbEinspielen::Behalten => t.push_str(&tr!(" Die Fahrzeug-Datenbank der Sicherung (importierte Quellen) wurde nicht eingespielt, weil hier schon eigene Daten sind. Zum Ersetzen (die jetzige wird vorher gesichert): ecu-werkbank datensicherung-zurueck <ZIP> --ueberschreiben")),
        }
        t
    }
}

/// Datenbank-Kopie aus der Sicherung übernehmen (siehe Moduldoku).
fn datenbank_einspielen(kopie: &Path, ueberschreiben: bool) -> Result<DbEinspielen> {
    let pfad = crate::db::standard_pfad();
    let vorhanden = pfad.exists();
    if vorhanden && !ueberschreiben && crate::db::eigen::mit_db(|db| db.hat_eigene_daten())? {
        return Ok(DbEinspielen::Behalten);
    }
    // Einstellungen dieses Rechners (z. B. gerade eingerichteter Sicherungsordner)
    // behalten — sie gehören nicht zu den gesicherten Daten
    let einstellungen = if vorhanden { crate::db::eigen::mit_db(|db| db.einstellungen())? } else { Vec::new() };
    let alt = if vorhanden {
        let dir = pfad.parent().unwrap_or(Path::new("."));
        let teil = crate::vehicle::zwischendatei(dir, "fahrzeugdaten");
        let a = crate::db::eigen::mit_db(|db| db.sichern(&teil))
            .and_then(|()| Ok(crate::vehicle::ablegen_frei(&teil, dir, "fahrzeugdaten.vor-zurueckspielen", "sqlite")?))
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&teil);
            })
            .context(tr!("Bisherige Fahrzeug-Datenbank sichern"))?;
        Some(a)
    } else {
        None
    };
    crate::db::eigen::mit_db(|db| {
        db.ersetzen_durch(kopie)?;
        db.einstellungen_setzen(&einstellungen)
    })
    .context(tr!("Fahrzeug-Datenbank aus der Sicherung einspielen"))?;
    Ok(DbEinspielen::Eingespielt(alt))
}

/// Sicherung einspielen. Vorhandene Dateien bleiben, außer `ueberschreiben`.
pub fn zurueckspielen(zip: &Path, ueberschreiben: bool) -> Result<Eingespielt> {
    let tmp = std::env::temp_dir().join(format!("ecu-werkbank-zurueck-{}-{}", std::process::id(), crate::report::unix_now()));
    std::fs::create_dir_all(&tmp)?;
    let r = (|| -> Result<Eingespielt> {
        // prüft das ganze Archiv (Inhaltsverzeichnis, lokale Köpfe, Eintragsgrenzen,
        // Größen, Prüfsummen), bevor etwas übernommen wird; die Datenbank-Kopie
        // wird beim Einspielen zusätzlich auf Beschädigung geprüft
        // ([`crate::db::Db::ersetzen_durch`])
        let dateien = crate::zip::unzip_to(zip, &tmp, true).with_context(|| tr!("Die Sicherung {a} ist beschädigt oder unvollständig — nichts eingespielt", a = zip.display()))?;
        if !dateien.iter().any(|d| d.starts_with(&format!("{DATEN}/")) || d.starts_with(&format!("{ALT_DATEN}/"))) {
            bail!(tr!("Das ist keine ECUWerkbank-Datensicherung: {a}", a = zip.display()));
        }
        // zuerst die Datenbank (darin stehen auch Ablage und eigene Texte), dann die Dateien
        let kopie = tmp.join(DATENBANK).join(DB_DATEI);
        let datenbank = if kopie.is_file() { datenbank_einspielen(&kopie, ueberschreiben)? } else { DbEinspielen::KeineKopie };
        let (mut ein, mut ueber) = (0, 0);
        let daten = crate::history::data_dir();
        for rel in &dateien {
            let quelle = tmp.join(rel);
            match rel.split_once('/') {
                // eigene Texte (oberste Ebene) → Datenbank
                Some((DATEN | ALT_DATEN, r)) if crate::db::eigen::bereich_zur_datei(r).is_some() => {
                    let b = crate::db::eigen::bereich_zur_datei(r).expect("geprüft");
                    let (e, u) = crate::db::eigen::datei_einspielen(b, &std::fs::read_to_string(&quelle)?, ueberschreiben)?;
                    ein += e;
                    ueber += u;
                }
                // Daten-Einträge → Ablage, Dokumente → Dateien
                Some((DATEN | ALT_DATEN, r)) => {
                    let ziel = daten.join(r);
                    let vorhanden = if crate::ablage::ist_daten(&ziel) { crate::ablage::existiert(&ziel) } else { ziel.exists() };
                    if vorhanden && !ueberschreiben {
                        ueber += 1;
                        continue;
                    }
                    if crate::ablage::ist_daten(&ziel) {
                        crate::ablage::schreiben(&ziel, std::fs::read(&quelle)?)?;
                    } else {
                        if let Some(p) = ziel.parent() {
                            std::fs::create_dir_all(p)?;
                        }
                        std::fs::copy(&quelle, &ziel).with_context(|| tr!("Schreiben: {a}", a = ziel.display()))?;
                    }
                    ein += 1;
                }
                // eigene Labels → Datenbank
                Some((LABELS | ALT_LABELS, _)) => match std::fs::read_to_string(&quelle).ok().map(|t| crate::db::labels::datei_einspielen(&t, ueberschreiben)) {
                    Some(Ok(true)) => ein += 1,
                    _ => ueber += 1,
                },
                _ => continue,
            }
        }
        Ok(Eingespielt { ein, ueber, datenbank })
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sichern_aufraeumen_zurueckspielen() {
        let _g = crate::history::TEST_LOCK.lock().unwrap();
        let wurzel = std::env::temp_dir().join(format!("vag-ds-{}", std::process::id()));
        let daten = wurzel.join("daten");
        let ziel = wurzel.join("stick");
        std::fs::create_dir_all(daten.join("fahrzeuge/TEST")).unwrap();
        std::fs::create_dir_all(&ziel).unwrap();
        std::env::set_var("VAG_DATA_DIR", &daten);
        std::env::set_var("XDG_CONFIG_HOME", wurzel.join("config"));
        crate::ablage::schreiben(daten.join("fahrzeuge/TEST/fahrzeug.toml"), "kennzeichen = \"T 1\"\n").unwrap();
        crate::fehlertexte::setzen("01627", "x").unwrap();
        // ein Dokument bleibt Datei und kommt mit
        std::fs::write(daten.join("fahrzeuge/TEST/bericht.pdf"), b"%PDF").unwrap();

        let e = Einstellung { ziel: ziel.display().to_string(), ..Default::default() };
        assert!(e.faellig(10 * 86_400));
        assert!(!Einstellung { zuletzt: 9 * 86_400, ..e.clone() }.faellig(10 * 86_400));
        assert!(Einstellung { ziel: "/gibt/es/nicht".into(), ..e.clone() }.ziel_fehlt());
        // nicht in den Datenordner selbst
        assert!(sichern(&daten, 3).is_err());

        let (zip, n) = sichern(&ziel, 2).unwrap();
        assert_eq!(n, 5, "Fahrzeug, Dokument, eigene Texte, Datenbank-Kopie, LIESMICH");
        assert!(laden().zuletzt > 0);
        // ältere werden aufgeräumt (behalten = 2)
        for i in 0..3 {
            std::fs::write(ziel.join(format!("{PREFIX}-2000-01-0{i}_000000.zip")), b"alt").unwrap();
        }
        // Sicherung unter dem alten Namen (vor der Umbenennung) zählt mit
        std::fs::write(ziel.join(format!("{ALT_PREFIX}-2001-01-01_000000.zip")), b"alt").unwrap();
        let (zweite, _) = sichern(&ziel, 3).unwrap();
        // drei bleiben, die neueste vorn; zwei aus derselben Sekunde ersetzen sich
        // nicht (`…-2.zip`), die zweite zählt als neuer
        let l = liste(&ziel);
        assert_eq!(l.len(), 3, "{l:?}");
        assert_ne!(zweite, zip, "zweite Sicherung derselben Sekunde unter eigenem Namen");
        assert_eq!(l[0], zweite, "die zuletzt angelegte ist die neueste");
        assert_eq!(l[1], zip);
        assert!(!ziel.join(format!("{PREFIX}-2000-01-00_000000.zip")).exists());
        // nach Datum sortiert, nicht nach Name: die alte Sicherung von 2001 ist
        // die drittneueste und bleibt, die von 2000 sind weg
        assert!(l[2].to_string_lossy().contains(ALT_PREFIX));

        // zurückspielen: Fehlendes kommt wieder, Vorhandenes bleibt
        crate::fehlertexte::setzen("01627", "").unwrap();
        std::fs::remove_file(daten.join("fahrzeuge/TEST/bericht.pdf")).unwrap();
        crate::ablage::schreiben(daten.join("fahrzeuge/TEST/fahrzeug.toml"), "geaendert").unwrap();
        let zip = if zip.exists() { zip } else { liste(&ziel)[0].clone() };
        let Eingespielt { ein, ueber, datenbank } = zurueckspielen(&zip, false).unwrap();
        assert_eq!(datenbank, DbEinspielen::Behalten, "eigene Daten vorhanden: Datenbank bleibt");
        assert!(ein >= 2 && ueber >= 1, "{ein} {ueber}");
        assert_eq!(crate::fehlertexte::alle().get("01627").map(String::as_str), Some("x"));
        assert!(daten.join("fahrzeuge/TEST/bericht.pdf").exists());
        assert_eq!(crate::ablage::lesen(daten.join("fahrzeuge/TEST/fahrzeug.toml")).unwrap(), "geaendert");
        zurueckspielen(&zip, true).unwrap();
        assert!(crate::ablage::lesen(daten.join("fahrzeuge/TEST/fahrzeug.toml")).unwrap().contains("T 1"));
        assert!(zurueckspielen(&ziel.join("gibtsnicht.zip"), false).is_err());

        // alte Sicherung (Ordnernamen vag-diag-…) lässt sich einspielen
        let altquelle = wurzel.join("altquelle");
        std::fs::create_dir_all(&altquelle).unwrap();
        std::fs::write(altquelle.join("wissen.toml"), "alt = 1\n").unwrap();
        let altzip = wurzel.join(format!("{ALT_PREFIX}-1999-01-01_000000.zip"));
        crate::zip::zip_dirs(&[(altquelle.as_path(), ALT_DATEN)], &altzip).unwrap();
        let alt = zurueckspielen(&altzip, false).unwrap();
        assert_eq!((alt.ein, alt.datenbank), (1, DbEinspielen::KeineKopie));
        assert!(crate::ablage::existiert(daten.join("wissen.toml")), "landet in der Datenbank");

        std::env::remove_var("VAG_DATA_DIR");
        std::env::remove_var("XDG_CONFIG_HOME");
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    #[test]
    fn importierte_quellen_kommen_auf_einen_neuen_rechner_mit() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let wurzel = std::env::temp_dir().join(format!("vag-ds-quellen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        let (alt, neu, ziel) = (wurzel.join("alt"), wurzel.join("neu"), wurzel.join("stick"));
        std::fs::create_dir_all(&ziel).unwrap();
        std::env::set_var("XDG_CONFIG_HOME", wurzel.join("config"));
        // alter Rechner: eine lokale (gekaufte) Quelle und eine eigene Fahrzeugdatei
        std::env::set_var("VAG_DATA_DIR", &alt);
        crate::ablage::schreiben(alt.join("fahrzeuge/TEST/fahrzeug.toml"), "kennzeichen = \"T 2\"\n").unwrap();
        crate::db::eigen::mit_db(|db| {
            let q = db.quelle_anlegen(crate::db::QuellArt::Odx, "Gekaufte ODX", "1", "eigene Lizenz", "Test")?;
            db.con.execute("INSERT INTO dtc (dtc_code, title, source_id) VALUES ('P0001', 'Testtext', ?1)", [q])?;
            Ok(())
        })
        .unwrap();
        let (zip, _) = sichern(&ziel, 5).unwrap();
        // im ZIP: Datenbank-Kopie und Hinweis „nicht weitergeben“
        let blick = wurzel.join("blick");
        crate::zip::unzip_to(&zip, &blick, false).unwrap();
        assert!(blick.join(DATENBANK).join(DB_DATEI).is_file());
        let liesmich = std::fs::read_to_string(blick.join(DATENBANK).join("LIESMICH.txt")).unwrap();
        assert!(liesmich.contains("NICHT WEITERGEBEN") && liesmich.contains("Gekaufte ODX"), "{liesmich}");

        // neuer Rechner, frischer Datenordner: dort schon eine Einstellung und die
        // leere Standardquelle „Eigene Labels“ — beides darf nicht blockieren
        std::env::set_var("VAG_DATA_DIR", &neu);
        speichern(&Einstellung { ziel: "/neuer/stick".into(), ..Default::default() }).unwrap();
        crate::db::eigen::mit_db(|db| db.quelle_anlegen(crate::db::QuellArt::User, crate::db::labels::QUELLE, "", "", "").map(|_| ())).unwrap();
        let e = zurueckspielen(&zip, false).unwrap();
        assert!(matches!(e.datenbank, DbEinspielen::Eingespielt(Some(_))), "{}", e.text());
        assert_eq!(laden().ziel, "/neuer/stick", "Einstellung dieses Rechners bleibt");
        let titel: String = crate::db::eigen::mit_db(|db| Ok(db.con.query_row("SELECT title FROM dtc WHERE dtc_code = 'P0001'", [], |r| r.get(0))?)).unwrap();
        assert_eq!(titel, "Testtext");
        assert!(crate::ablage::lesen(neu.join("fahrzeuge/TEST/fahrzeug.toml")).unwrap().contains("T 2"));
        // noch einmal: jetzt sind eigene Daten da → bleibt, außer überschreiben
        assert_eq!(zurueckspielen(&zip, false).unwrap().datenbank, DbEinspielen::Behalten);
        match zurueckspielen(&zip, true).unwrap().datenbank {
            DbEinspielen::Eingespielt(Some(p)) => assert!(p.is_file(), "bisherige Datenbank daneben gelegt"),
            x => panic!("{x:?}"),
        }
        // gültiges ZIP, aber beschädigte Datenbank-Kopie: Abbruch, Datenbank unverändert
        let stufe = wurzel.join("kaputte-db");
        crate::zip::unzip_to(&zip, &stufe, false).unwrap();
        let db_kopie = stufe.join(DATENBANK).join(DB_DATEI);
        let mut roh = std::fs::read(&db_kopie).unwrap();
        for b in roh.iter_mut().skip(4096).take(4096) {
            *b = 0x5A;
        }
        std::fs::write(&db_kopie, roh).unwrap();
        let kaputte_db = ziel.join("kaputte-db.zip");
        crate::zip::zip_dirs(&[(stufe.join(DATEN).as_path(), DATEN), (stufe.join(DATENBANK).as_path(), DATENBANK)], &kaputte_db).unwrap();
        assert!(zurueckspielen(&kaputte_db, true).is_err());
        let titel: String = crate::db::eigen::mit_db(|db| Ok(db.con.query_row("SELECT title FROM dtc WHERE dtc_code = 'P0001'", [], |r| r.get(0))?)).unwrap();
        assert_eq!(titel, "Testtext", "vorhandene Datenbank unverändert");
        // beschädigte Sicherung: verständlicher Abbruch, nichts übernommen
        let mut roh = std::fs::read(&zip).unwrap();
        let mitte = roh.len() / 2;
        roh[mitte] ^= 0xFF;
        let kaputt = ziel.join("kaputt.zip");
        std::fs::write(&kaputt, roh).unwrap();
        let fehler = format!("{:#}", zurueckspielen(&kaputt, true).unwrap_err());
        assert!(fehler.contains("beschädigt"), "{fehler}");
        std::env::remove_var("VAG_DATA_DIR");
        std::env::remove_var("XDG_CONFIG_HOME");
        let _ = std::fs::remove_dir_all(&wurzel);
    }
}
