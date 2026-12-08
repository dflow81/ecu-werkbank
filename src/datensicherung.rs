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

/// Ein Fahrzeug in einer Sicherung, verglichen mit den Daten hier.
#[derive(Debug, Clone, PartialEq)]
pub struct FahrzeugInhalt {
    /// Ordnername (`fahrzeuge/<schluessel>/`)
    pub schluessel: String,
    /// Kennzeichen · Name · VIN aus der gesicherten `fahrzeug.toml`
    pub bezeichnung: String,
    /// Dateien in der Sicherung
    pub dateien: usize,
    /// hier noch nicht vorhanden
    pub neu: usize,
    /// hier vorhanden und gleich
    pub gleich: usize,
    /// hier vorhanden, aber anders (Konflikt — bleibt beim Einspielen, außer „überschreiben“)
    pub anders: Vec<String>,
}

impl FahrzeugInhalt {
    pub fn zustand(&self) -> String {
        if self.neu == self.dateien {
            tr!("neu — gibt es hier noch nicht")
        } else if self.anders.is_empty() && self.neu == 0 {
            tr!("hier schon vorhanden, alles gleich")
        } else {
            tr!("{a} neu, {b} gleich, {c} anders (Konflikt)", a = self.neu, b = self.gleich, c = self.anders.len())
        }
    }
}

/// Inhalt einer Datensicherung — vor dem Einspielen ansehen ([`inhalt`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SicherungsInhalt {
    pub fahrzeuge: Vec<FahrzeugInhalt>,
    /// übrige Daten (Ansichten, Einstellungen …): (neu, gleich, anders)
    pub sonstiges: (usize, usize, usize),
    /// Dateien mit eigenen Texten (werden beim Einspielen ergänzt, Vorhandenes bleibt)
    pub eigene_texte: usize,
    /// eigene Label-Dateien
    pub labels: usize,
    /// Datenquellen in der Datenbank-Kopie (Name, Art, „nur lokal“); None = keine Kopie (ältere Version)
    pub quellen: Option<Vec<(String, String, bool)>>,
    /// Würde die Datenbank-Kopie beim normalen Einspielen übernommen? (nur, wenn hier noch keine eigenen Daten sind)
    pub datenbank_wird_uebernommen: bool,
}

impl SicherungsInhalt {
    /// Klartext, je Zeile ein Punkt.
    pub fn zeilen(&self) -> Vec<String> {
        let mut z = vec![tr!("Fahrzeuge: {a}", a = self.fahrzeuge.len())];
        for f in &self.fahrzeuge {
            z.push(format!("  {} — {} ({})", f.schluessel, f.bezeichnung, tr!("{a} Datei(en)", a = f.dateien)));
            z.push(format!("      {}", f.zustand()));
            for a in f.anders.iter().take(5) {
                z.push(tr!("      anders: {a}", a = a));
            }
            if f.anders.len() > 5 {
                z.push(tr!("      … und {a} weitere", a = f.anders.len() - 5));
            }
        }
        z.extend(self.zeilen_rest());
        z
    }

    /// Nur der Teil ohne die Fahrzeuge (übrige Daten, Texte, Labels, Datenbank).
    pub fn zeilen_rest(&self) -> Vec<String> {
        let mut z = Vec::new();
        let (n, g, a) = self.sonstiges;
        z.push(tr!("Übrige Daten (Ansichten, Einstellungen …): {a} neu, {b} gleich, {c} anders", a = n, b = g, c = a));
        z.push(tr!("Eigene Texte: {a} Datei(en) — beim Einspielen wird ergänzt, Vorhandenes bleibt", a = self.eigene_texte));
        z.push(tr!("Eigene Labels: {a} Datei(en)", a = self.labels));
        match &self.quellen {
            None => z.push(tr!("Keine Kopie der Fahrzeug-Datenbank (ältere Sicherung).")),
            Some(q) => {
                z.push(tr!("Fahrzeug-Datenbank: {a} Datenquelle(n)", a = q.len()));
                for (name, art, lokal) in q {
                    z.push(format!("  {name} ({art}){}", if *lokal { tr!(" — nur lokal, nicht weitergeben") } else { String::new() }));
                }
                z.push(if self.datenbank_wird_uebernommen {
                    tr!("  → wird beim Einspielen übernommen (hier gibt es noch keine eigenen Daten).")
                } else {
                    tr!("  → wird beim Einspielen NICHT übernommen, weil hier schon eigene Daten sind (nur mit „überschreiben“).")
                });
            }
        }
        z
    }
}

/// Sicherung entpacken (mit voller Prüfung) und `f` mit dem Ordner und der Dateiliste aufrufen.
fn entpackt<T>(zip: &Path, f: impl FnOnce(&Path, &[String]) -> Result<T>) -> Result<T> {
    let tmp = std::env::temp_dir().join(format!("ecu-werkbank-ansehen-{}-{}", std::process::id(), crate::report::unix_now()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let r = (|| {
        let dateien = crate::zip::unzip_to(zip, &tmp, true).with_context(|| tr!("Die Sicherung {a} ist beschädigt oder unvollständig — nichts eingespielt", a = zip.display()))?;
        if !dateien.iter().any(|d| d.starts_with(&format!("{DATEN}/")) || d.starts_with(&format!("{ALT_DATEN}/"))) {
            bail!(tr!("Das ist keine ECUWerkbank-Datensicherung: {a}", a = zip.display()));
        }
        f(&tmp, &dateien)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

/// Pfad im Datenordner zu einer Datei der Sicherung (`ecu-werkbank-daten/…`), sonst None.
fn daten_rel(rel: &str) -> Option<&str> {
    rel.strip_prefix(&format!("{DATEN}/")).or_else(|| rel.strip_prefix(&format!("{ALT_DATEN}/")))
}

/// Inhalt hier (Ablage-Eintrag oder Datei), None = nicht vorhanden.
fn hier_lesen(ziel: &Path) -> Option<Vec<u8>> {
    if crate::ablage::ist_daten(ziel) {
        crate::ablage::lesen(ziel).ok().map(String::into_bytes)
    } else {
        std::fs::read(ziel).ok()
    }
}

/// Was in einer Sicherung steckt und was davon hier schon (gleich oder anders) vorhanden ist.
/// Ändert nichts.
pub fn inhalt(zip: &Path) -> Result<SicherungsInhalt> {
    entpackt(zip, |tmp, dateien| {
        let daten = crate::history::data_dir();
        let mut erg = SicherungsInhalt::default();
        let mut fz: std::collections::BTreeMap<String, FahrzeugInhalt> = Default::default();
        for rel in dateien {
            if rel.starts_with(&format!("{LABELS}/")) || rel.starts_with(&format!("{ALT_LABELS}/")) {
                erg.labels += 1;
                continue;
            }
            let Some(r) = daten_rel(rel) else { continue };
            // Einstellung der Sicherung selbst (Zeitpunkt der letzten) — gehört zu diesem Rechner
            if r == "datensicherung.toml" {
                continue;
            }
            // eigene Texte (oberste Ebene) stehen hier in der Datenbank — eigene Zeile
            if crate::db::eigen::bereich_zur_datei(r).is_some() {
                erg.eigene_texte += 1;
                continue;
            }
            let gesichert = std::fs::read(tmp.join(rel))?;
            let hier = hier_lesen(&daten.join(r));
            let zustand = match &hier {
                None => 0,
                Some(h) if *h == gesichert => 1,
                Some(_) => 2,
            };
            match r.strip_prefix("fahrzeuge/").and_then(|x| x.split_once('/')) {
                Some((key, datei)) => {
                    let f = fz.entry(key.to_string()).or_insert_with(|| FahrzeugInhalt {
                        schluessel: key.to_string(),
                        bezeichnung: String::new(),
                        dateien: 0,
                        neu: 0,
                        gleich: 0,
                        anders: Vec::new(),
                    });
                    f.dateien += 1;
                    match zustand {
                        0 => f.neu += 1,
                        1 => f.gleich += 1,
                        _ => f.anders.push(datei.to_string()),
                    }
                    if datei == "fahrzeug.toml" {
                        if let Ok(v) = toml::from_str::<crate::vehicle::Vehicle>(&String::from_utf8_lossy(&gesichert)) {
                            f.bezeichnung = v.label();
                        }
                    }
                }
                None => match zustand {
                    0 => erg.sonstiges.0 += 1,
                    1 => erg.sonstiges.1 += 1,
                    _ => erg.sonstiges.2 += 1,
                },
            }
        }
        erg.fahrzeuge = fz.into_values().collect();
        let kopie = tmp.join(DATENBANK).join(DB_DATEI);
        if kopie.is_file() {
            let db = crate::db::Db::oeffnen(&kopie)?;
            erg.quellen = Some(db.quellen()?.into_iter().map(|q| (q.name.clone(), q.art.text().to_string(), !q.ist_teilbar())).collect());
            let pfad = crate::db::standard_pfad();
            erg.datenbank_wird_uebernommen = !pfad.exists() || !crate::db::eigen::mit_db(|db| db.hat_eigene_daten())?;
        }
        Ok(erg)
    })
}

/// Wohin [`fahrzeug_zurueckspielen`] ein Fahrzeug einspielt.
#[derive(Debug, Clone, PartialEq)]
pub enum FahrzeugZiel {
    /// in die Daten hier; vorhandene Dateien bleiben, außer `ueberschreiben`
    Hier { ueberschreiben: bool },
    /// als lesbare Dateien in einen eigenen Ordner (`<ordner>/fahrzeuge/<schluessel>/…`) —
    /// zum Ansehen, ohne die Daten hier anzufassen; mit `VAG_DATA_DIR=<ordner>` auch als
    /// eigener Datenordner nutzbar
    Ordner(PathBuf),
}

/// Nur ein Fahrzeug aus einer Sicherung einspielen. Liefert (eingespielt, übersprungen).
pub fn fahrzeug_zurueckspielen(zip: &Path, schluessel: &str, ziel: &FahrzeugZiel) -> Result<(usize, usize)> {
    if schluessel.is_empty() || schluessel.contains(['/', '\\']) || schluessel.starts_with('.') {
        bail!(tr!("Ungültiger Fahrzeugordner: {a}", a = schluessel));
    }
    entpackt(zip, |tmp, dateien| {
        let praefix = format!("fahrzeuge/{schluessel}/");
        let eigene: Vec<(&String, &str)> = dateien.iter().filter_map(|rel| daten_rel(rel).filter(|r| r.starts_with(&praefix)).map(|r| (rel, r))).collect();
        if eigene.is_empty() {
            bail!(tr!("Fahrzeug {a} ist nicht in der Sicherung.", a = schluessel));
        }
        if let FahrzeugZiel::Ordner(o) = ziel {
            if o.starts_with(crate::history::data_dir()) || crate::history::data_dir().starts_with(o) {
                bail!(tr!("Bitte einen Ordner außerhalb des Datenordners wählen."));
            }
        }
        let daten = crate::history::data_dir();
        let (mut ein, mut ueber) = (0, 0);
        for (rel, r) in eigene {
            let inhalt = std::fs::read(tmp.join(rel))?;
            match ziel {
                FahrzeugZiel::Ordner(o) => {
                    let p = o.join(r);
                    if p.exists() {
                        ueber += 1;
                        continue;
                    }
                    if let Some(d) = p.parent() {
                        std::fs::create_dir_all(d)?;
                    }
                    std::fs::write(&p, inhalt).with_context(|| tr!("Schreiben: {a}", a = p.display()))?;
                }
                FahrzeugZiel::Hier { ueberschreiben } => {
                    let p = daten.join(r);
                    if hier_lesen(&p).is_some() && !ueberschreiben {
                        ueber += 1;
                        continue;
                    }
                    if crate::ablage::ist_daten(&p) {
                        crate::ablage::schreiben(&p, inhalt)?;
                    } else {
                        if let Some(d) = p.parent() {
                            std::fs::create_dir_all(d)?;
                        }
                        std::fs::write(&p, inhalt).with_context(|| tr!("Schreiben: {a}", a = p.display()))?;
                    }
                }
            }
            ein += 1;
        }
        Ok((ein, ueber))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sichern_aufraeumen_zurueckspielen() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
    fn inhalt_ansehen_und_ein_fahrzeug_einspielen() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let wurzel = std::env::temp_dir().join(format!("vag-ds-inhalt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        let daten = wurzel.join("daten");
        let ziel = wurzel.join("stick");
        std::fs::create_dir_all(&ziel).unwrap();
        std::env::set_var("VAG_DATA_DIR", &daten);
        std::env::set_var("XDG_CONFIG_HOME", wurzel.join("config"));
        let fz = |k: &str| daten.join("fahrzeuge").join(k);
        crate::ablage::schreiben(fz("T-A").join("fahrzeug.toml"), "key = \"T-A\"\nkennzeichen = \"T A 1\"\nname = \"Golf\"\n").unwrap();
        crate::ablage::schreiben(fz("T-A").join("historie/1.toml"), "x = 1\n").unwrap();
        crate::ablage::schreiben(fz("T-B").join("fahrzeug.toml"), "key = \"T-B\"\nkennzeichen = \"T B 2\"\n").unwrap();
        std::fs::create_dir_all(fz("T-B").join("berichte")).unwrap();
        std::fs::write(fz("T-B").join("berichte/r.pdf"), b"%PDF").unwrap();
        let (zip, _) = sichern(&ziel, 3).unwrap();

        // hier: T-A geändert, T-B ganz weg
        crate::ablage::schreiben(fz("T-A").join("historie/1.toml"), "x = 2\n").unwrap();
        crate::ablage::entfernen(fz("T-B").join("fahrzeug.toml")).unwrap();
        std::fs::remove_dir_all(fz("T-B")).unwrap();
        let i = inhalt(&zip).unwrap();
        let a = i.fahrzeuge.iter().find(|f| f.schluessel == "T-A").unwrap();
        let b = i.fahrzeuge.iter().find(|f| f.schluessel == "T-B").unwrap();
        assert_eq!((a.dateien, a.gleich, a.anders.clone()), (2, 1, vec!["historie/1.toml".to_string()]), "{a:?}");
        assert!(a.bezeichnung.contains("T A 1"), "{}", a.bezeichnung);
        assert_eq!((b.dateien, b.neu), (2, 2));
        assert!(b.zustand().starts_with("neu"));
        assert!(i.quellen.is_some());
        assert!(!i.datenbank_wird_uebernommen, "hier sind eigene Daten");
        assert!(i.zeilen().iter().any(|z| z.contains("anders: historie/1.toml")));

        // nur T-B einspielen; T-A bleibt unberührt
        assert_eq!(fahrzeug_zurueckspielen(&zip, "T-B", &FahrzeugZiel::Hier { ueberschreiben: false }).unwrap(), (2, 0));
        assert!(crate::ablage::existiert(fz("T-B").join("fahrzeug.toml")));
        assert!(fz("T-B").join("berichte/r.pdf").exists());
        assert_eq!(crate::ablage::lesen(fz("T-A").join("historie/1.toml")).unwrap(), "x = 2\n");
        // T-A: Konflikt bleibt ohne „überschreiben“
        assert_eq!(fahrzeug_zurueckspielen(&zip, "T-A", &FahrzeugZiel::Hier { ueberschreiben: false }).unwrap(), (0, 2));
        assert_eq!(crate::ablage::lesen(fz("T-A").join("historie/1.toml")).unwrap(), "x = 2\n");
        // in einen eigenen Ordner: lesbare Dateien, Daten hier unverändert
        let extra = wurzel.join("ansehen");
        assert_eq!(fahrzeug_zurueckspielen(&zip, "T-A", &FahrzeugZiel::Ordner(extra.clone())).unwrap(), (2, 0));
        assert_eq!(std::fs::read_to_string(extra.join("fahrzeuge/T-A/historie/1.toml")).unwrap(), "x = 1\n");
        assert_eq!(crate::ablage::lesen(fz("T-A").join("historie/1.toml")).unwrap(), "x = 2\n");
        // Schutz: unbekanntes Fahrzeug, Pfad-Tricks, Ordner im Datenordner
        assert!(fahrzeug_zurueckspielen(&zip, "GIBTS-NICHT", &FahrzeugZiel::Hier { ueberschreiben: false }).is_err());
        assert!(fahrzeug_zurueckspielen(&zip, "../T-A", &FahrzeugZiel::Hier { ueberschreiben: false }).is_err());
        assert!(fahrzeug_zurueckspielen(&zip, "T-A", &FahrzeugZiel::Ordner(daten.join("x"))).is_err());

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
