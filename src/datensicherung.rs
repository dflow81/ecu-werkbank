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

/// Datenbank-Kopie aus der Sicherung übernehmen (siehe Moduldoku). `war_da`: gab es
/// vor dem Einspielen schon eine Datenbank (dann wird sie daneben gelegt)?
fn datenbank_einspielen(kopie: &Path, ueberschreiben: bool, war_da: bool) -> Result<DbEinspielen> {
    let pfad = crate::db::standard_pfad();
    let vorhanden = pfad.exists();
    if vorhanden && !ueberschreiben && crate::db::eigen::mit_db(|db| db.hat_eigene_daten())? {
        return Ok(DbEinspielen::Behalten);
    }
    // Einstellungen dieses Rechners (z. B. gerade eingerichteter Sicherungsordner)
    // behalten — sie gehören nicht zu den gesicherten Daten
    let einstellungen = if vorhanden { crate::db::eigen::mit_db(|db| db.einstellungen())? } else { Vec::new() };
    let alt = if vorhanden && war_da {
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

/// Ist das eine Sicherung von ECUWerkbank? Daten-Ordner oder (auch allein) die
/// Datenbank-Kopie mit ihrer Begleitdatei.
fn ist_sicherung(dateien: &[String]) -> bool {
    dateien.iter().any(|d| d.starts_with(&format!("{DATEN}/")) || d.starts_with(&format!("{ALT_DATEN}/")) || *d == format!("{DATENBANK}/{DB_DATEI}"))
}

/// Datenbank-Kopie vollständig prüfen, ohne die eigene anzufassen (an einer Kopie,
/// mit Schema-Aktualisierung und `integrity_check`).
fn kopie_pruefen(kopie: &Path) -> Result<()> {
    let probe = kopie.with_extension(format!("probe-{}.sqlite", std::process::id()));
    std::fs::copy(kopie, &probe)?;
    let r = (|| -> Result<()> {
        let db = crate::db::Db::oeffnen(&probe)?;
        let befund: String = db.con.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if befund != "ok" {
            bail!(tr!("Die Datenbank-Kopie ist beschädigt ({a}) — nichts übernommen.", a = befund));
        }
        Ok(())
    })();
    for ende in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ende}", probe.display()));
    }
    r.context(tr!("Datenbank-Kopie der Sicherung prüfen"))
}

/// Ein vorbereiteter Schritt des Einspielens (Inhalt schon gelesen und geprüft).
enum Schritt {
    EigeneTexte { bereich: &'static str, text: String },
    Ablage { ziel: PathBuf, inhalt: Vec<u8> },
    Datei { ziel: PathBuf, inhalt: Vec<u8> },
    Label { text: Option<String> },
}

/// Alles lesen und auf Zielkonflikte prüfen — ändert nichts.
fn planen(tmp: &Path, dateien: &[String]) -> Result<Vec<Schritt>> {
    let daten = crate::history::data_dir();
    let mut plan = Vec::new();
    for rel in dateien {
        let quelle = tmp.join(rel);
        match rel.split_once('/') {
            Some((DATEN | ALT_DATEN, r)) if crate::db::eigen::bereich_zur_datei(r).is_some() => {
                let bereich = crate::db::eigen::bereich_zur_datei(r).expect("geprüft");
                let text = std::fs::read_to_string(&quelle).with_context(|| tr!("Lesen: {a}", a = rel))?;
                plan.push(Schritt::EigeneTexte { bereich, text });
            }
            Some((DATEN | ALT_DATEN, r)) => {
                let ziel = daten.join(r);
                let inhalt = std::fs::read(&quelle).with_context(|| tr!("Lesen: {a}", a = rel))?;
                if crate::ablage::ist_daten(&ziel) {
                    plan.push(Schritt::Ablage { ziel, inhalt });
                } else {
                    // Zielkonflikt: an der Stelle steht ein Ordner, oder ein Teil des Wegs ist eine Datei
                    if ziel.is_dir() {
                        bail!(tr!("Zielkonflikt: {a} ist ein Ordner — nichts eingespielt.", a = ziel.display()));
                    }
                    let mut p = ziel.parent();
                    while let Some(d) = p.filter(|d| d.starts_with(&daten) && *d != daten) {
                        if d.is_file() {
                            bail!(tr!("Zielkonflikt: {a} ist eine Datei, kein Ordner — nichts eingespielt.", a = d.display()));
                        }
                        p = d.parent();
                    }
                    plan.push(Schritt::Datei { ziel, inhalt });
                }
            }
            Some((LABELS | ALT_LABELS, _)) => plan.push(Schritt::Label { text: std::fs::read_to_string(&quelle).ok() }),
            _ => {}
        }
    }
    Ok(plan)
}

#[cfg(test)]
thread_local! {
    /// Test: Schreibfehler beim n-ten Schritt des Einspielens auslösen.
    static FEHLER_BEI_SCHRITT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Stand vor dem Einspielen: Kopie der Datenbank und je geschriebener Datei ihr
/// voriger Inhalt (None = gab es nicht).
struct Vorher {
    db: PathBuf,
    dateien: Vec<(PathBuf, Option<Vec<u8>>)>,
}

impl Vorher {
    fn sichern() -> Result<Self> {
        let pfad = crate::db::standard_pfad();
        let dir = pfad.parent().unwrap_or(Path::new(".")).to_path_buf();
        std::fs::create_dir_all(&dir)?;
        let db = crate::vehicle::zwischendatei(&dir, "fahrzeugdaten.vor-einspielen");
        crate::db::eigen::mit_db(|d| d.sichern(&db)).context(tr!("Stand vor dem Einspielen sichern"))?;
        Ok(Vorher { db, dateien: Vec::new() })
    }

    /// Datei schreiben und den vorigen Inhalt merken.
    fn datei(&mut self, ziel: &Path, inhalt: &[u8]) -> Result<()> {
        self.dateien.push((ziel.to_path_buf(), std::fs::read(ziel).ok()));
        if let Some(p) = ziel.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(ziel, inhalt).with_context(|| tr!("Schreiben: {a}", a = ziel.display()))
    }

    /// Alles auf den Stand vorher zurück.
    fn zurueck(&self) -> Result<()> {
        let mut fehler = Vec::new();
        for (p, alt) in self.dateien.iter().rev() {
            let r = match alt {
                Some(b) => std::fs::write(p, b),
                None => std::fs::remove_file(p).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
            };
            if let Err(e) = r {
                fehler.push(format!("{}: {e}", p.display()));
            }
        }
        if let Err(e) = crate::db::eigen::mit_db(|d| d.ersetzen_durch(&self.db)) {
            fehler.push(format!("{e:#}"));
        }
        if fehler.is_empty() {
            Ok(())
        } else {
            bail!(fehler.join("; "))
        }
    }

    fn aufraeumen(&self) {
        for ende in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ende}", self.db.display()));
        }
    }
}

// der Schrittzähler wird nur im Test (Fehler auslösen) gebraucht
#[cfg_attr(not(test), allow(clippy::unused_enumerate_index))]
fn anwenden(plan: Vec<Schritt>, kopie: &Path, ueberschreiben: bool, db_war_da: bool, vorher: &mut Vorher) -> Result<Eingespielt> {
    // zuerst die Datenbank (darin stehen auch Ablage und eigene Texte), dann die Dateien
    let datenbank = if kopie.is_file() { datenbank_einspielen(kopie, ueberschreiben, db_war_da)? } else { DbEinspielen::KeineKopie };
    let (mut ein, mut ueber) = (0, 0);
    for (_i, s) in plan.into_iter().enumerate() {
        #[cfg(test)]
        if FEHLER_BEI_SCHRITT.with(|f| f.get()) == Some(_i) {
            bail!("Testfehler beim Schreiben (Schritt {_i})");
        }
        match s {
            Schritt::EigeneTexte { bereich, text } => {
                let (e, u) = crate::db::eigen::datei_einspielen(bereich, &text, ueberschreiben)?;
                ein += e;
                ueber += u;
            }
            Schritt::Ablage { ziel, inhalt } => {
                if crate::ablage::existiert(&ziel) && !ueberschreiben {
                    ueber += 1;
                    continue;
                }
                crate::ablage::schreiben(&ziel, inhalt)?;
                ein += 1;
            }
            Schritt::Datei { ziel, inhalt } => {
                if ziel.exists() && !ueberschreiben {
                    ueber += 1;
                    continue;
                }
                vorher.datei(&ziel, &inhalt)?;
                ein += 1;
            }
            Schritt::Label { text } => match text.map(|t| crate::db::labels::datei_einspielen(&t, ueberschreiben)) {
                Some(Ok(true)) => ein += 1,
                Some(Err(e)) => return Err(e),
                _ => ueber += 1,
            },
        }
    }
    Ok(Eingespielt { ein, ueber, datenbank })
}

/// Sicherung einspielen. Vorhandene Dateien bleiben, außer `ueberschreiben`.
///
/// Alles oder nichts: zuerst wird die ganze Sicherung geprüft (Archiv, Datenbank-
/// Kopie, Zielkonflikte), dann der jetzige Stand gesichert. Scheitert ein Schritt,
/// werden Datenbank und geschriebene Dateien zurückgesetzt; ein erneuter Versuch
/// beginnt wieder beim selben Stand. Gelingt das Zurücksetzen nicht, nennt die
/// Meldung die Kopie des vorigen Stands.
pub fn zurueckspielen(zip: &Path, ueberschreiben: bool) -> Result<Eingespielt> {
    let tmp = std::env::temp_dir().join(format!("ecu-werkbank-zurueck-{}-{}", std::process::id(), crate::report::unix_now()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let r = (|| -> Result<Eingespielt> {
        // prüft das ganze Archiv (Inhaltsverzeichnis, lokale Köpfe, Eintragsgrenzen,
        // Größen, Prüfsummen), bevor etwas übernommen wird
        let dateien = crate::zip::unzip_to(zip, &tmp, true).with_context(|| tr!("Die Sicherung {a} ist beschädigt oder unvollständig — nichts eingespielt", a = zip.display()))?;
        if !ist_sicherung(&dateien) {
            bail!(tr!("Das ist keine ECUWerkbank-Datensicherung: {a}", a = zip.display()));
        }
        let kopie = tmp.join(DATENBANK).join(DB_DATEI);
        if kopie.is_file() {
            kopie_pruefen(&kopie)?;
        }
        let plan = planen(&tmp, &dateien)?;
        let db_war_da = crate::db::standard_pfad().exists();
        let mut vorher = Vorher::sichern()?;
        match anwenden(plan, &kopie, ueberschreiben, db_war_da, &mut vorher) {
            Ok(e) => {
                vorher.aufraeumen();
                Ok(e)
            }
            Err(e) => match vorher.zurueck() {
                Ok(()) => {
                    vorher.aufraeumen();
                    Err(e.context(tr!("Einspielen abgebrochen — der vorige Stand ist wiederhergestellt, ein neuer Versuch ist möglich")))
                }
                Err(z) => Err(e.context(tr!(
                    "Einspielen abgebrochen, Zurücksetzen unvollständig ({a}). Die Fahrzeug-Datenbank vor dem Einspielen liegt in {b} — nicht löschen; erneutes Einspielen oder Zurückkopieren ist möglich",
                    a = format!("{z:#}"),
                    b = vorher.db.display()
                ))),
            },
        }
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
    /// Datenquellen in der Datenbank-Kopie, verglichen mit dem Bestand hier
    /// (neu, gleich, Konflikt; „nur lokal“); None = keine Kopie (ältere Version)
    pub quellen: Option<Vec<crate::db::umzug::FremdeQuelle>>,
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
                for f in q {
                    z.push(format!("  [{}] {} — {}", f.quelle.id, f.text(), f.zustand()));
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
        if !ist_sicherung(&dateien) {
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
            let pfad = crate::db::standard_pfad();
            // ohne Datenbank hier gegen eine leere vergleichen (nichts anlegen, nur ansehen)
            erg.quellen = Some(if pfad.exists() { crate::db::eigen::mit_db(|hier| hier.fremde_quellen(&db))? } else { crate::db::Db::im_speicher()?.fremde_quellen(&db)? });
            erg.datenbank_wird_uebernommen = !pfad.exists() || !crate::db::eigen::mit_db(|db| db.hat_eigene_daten())?;
        }
        Ok(erg)
    })
}

/// Nur eine Diagnosequelle aus der Datenbank-Kopie einer Sicherung übernehmen
/// (Umzug auf einen neuen Rechner; siehe [`crate::db::umzug`]). `id` = Nummer der
/// Quelle in der Sicherung (aus [`inhalt`]). Gibt es hier dieselbe Quelle, nur mit
/// `ersetzen`. Herkunft, Lizenz und „nur lokal“ bleiben erhalten.
pub fn quelle_zurueckspielen(zip: &Path, id: i64, ersetzen: bool) -> Result<crate::db::umzug::Uebernommen> {
    entpackt(zip, |tmp, _| {
        let kopie = tmp.join(DATENBANK).join(DB_DATEI);
        if !kopie.is_file() {
            bail!(tr!("Keine Kopie der Fahrzeug-Datenbank (ältere Sicherung)."));
        }
        kopie_pruefen(&kopie)?;
        // ältere Sicherung: Kopie auf den aktuellen Stand bringen (nur im Hilfsordner)
        drop(crate::db::Db::oeffnen(&kopie)?);
        crate::db::eigen::mit_db(|d| {
            let u = d.quelle_uebernehmen_aus(&kopie, id, ersetzen)?;
            d.festschreiben()?;
            Ok(u)
        })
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

    /// Umzug: einzelne Quelle aus einer älteren Sicherung (Datenbank-Kopie mit
    /// Schema 8) übernehmen. Darin zwei gleichnamige Quellen (Textkatalog und ein
    /// altes Datenpaket); hier schon ein Bestand mit einem gleichnamigen Paket.
    #[test]
    fn quelle_aus_alter_sicherung_uebernehmen() {
        use crate::db::umzug::QuellStand;
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let wurzel = std::env::temp_dir().join(format!("vag-ds-umzug-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        let daten = wurzel.join("daten");
        std::fs::create_dir_all(&daten).unwrap();
        std::env::set_var("VAG_DATA_DIR", &daten);
        std::env::set_var("XDG_CONFIG_HOME", wurzel.join("config"));
        // Sicherung eines älteren Programmstands
        let q = wurzel.join("quelle");
        let qdb = wurzel.join("quelle-db");
        std::fs::create_dir_all(q.join("fahrzeuge/ALT")).unwrap();
        std::fs::create_dir_all(&qdb).unwrap();
        std::fs::write(q.join("fahrzeuge/ALT/fahrzeug.toml"), "kennzeichen = \"A 1\"\n").unwrap();
        {
            let con = crate::db::Db::alte_datei(&qdb.join(DB_DATEI), 8).unwrap();
            con.execute_batch(
                "INSERT INTO data_source (id, source_type, source_name, version, license, origin, imported_at, local_only) VALUES
                   (5, 'USER', 'Werkstatt', '3', 'proprietär', 'Werkstatt-Installation', '2026-01-02 10:00', 1),
                   (6, 'USER', 'Werkstatt', '1', 'CC0-1.0', 'eigene Messung', '2026-01-03 10:00', 0);
                 INSERT INTO text_catalog (source_id, kind, file, category, ident, ident_key, line_no, text, text_key)
                   VALUES (5, 'LABEL', 'Labels/9Z9-937-081.clb', 'Labeltext', '', '', 1, '001,1,Feld Umzug', '001,1,feld umzug');
                 INSERT INTO manufacturer (id, name, created_at, updated_at) VALUES (7, 'Volkswagen', '2026-01-01', '2026-01-01');
                 INSERT INTO ecu (id, manufacturer_id, ecu_name, software_number, diagnostic_address, source_id) VALUES (40, 7, 'Motor', '9Z9906021A', 1, 6);
                 INSERT INTO dtc (ecu_id, dtc_code, title, source_id) VALUES (40, 'P0101', 'Luftmasse Sicherung', 6);
                 INSERT INTO adaptation (ecu_id, channel, name, source_id) VALUES (40, 5, 'Leerlauf', 6);",
            )
            .unwrap();
        }
        let zip = wurzel.join("sicherung.zip");
        crate::zip::zip_dirs(&[(q.as_path(), DATEN), (qdb.as_path(), DATENBANK)], &zip).unwrap();
        // Bestand hier: gleichnamiges Datenpaket (Importart Paket)
        let paket = crate::db::paket::Datenpaket::aus_text(
            "[quelle]\nname = \"Werkstatt\"\nversion = \"9\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 0x01\nname = \"Motor\"\nteilenummer = \"9Z9906021B\"\nfehler = [{ code = \"P0101\", text = \"Luftmasse hier\" }]\n",
            false,
        )
        .unwrap();
        crate::db::eigen::mit_db(|d| d.paket_importieren(&paket, crate::db::QuellArt::User).map(|_| ())).unwrap();
        let vorher = crate::db::eigen::mit_db(|d| d.quellen()).unwrap();

        // ansehen: Textkatalog neu, altes Paket (Importart leer) trifft das Paket hier
        let inh = inhalt(&zip).unwrap();
        let qs = inh.quellen.clone().unwrap();
        assert_eq!(qs.len(), 2, "{qs:?}");
        let k = qs.iter().find(|f| f.quelle.id == 5).unwrap();
        let p = qs.iter().find(|f| f.quelle.id == 6).unwrap();
        assert_eq!(k.stand, QuellStand::Neu, "Schema 9 erkennt den Katalog an seinen Zeilen");
        assert!(matches!(p.stand, QuellStand::Konflikt(_)), "{p:?}");
        assert!(inh.zeilen_rest().iter().any(|z| z.contains("nur lokal") && z.contains("neu")), "{:?}", inh.zeilen_rest());
        assert!(inh.zeilen_rest().iter().any(|z| z.contains("Konflikt")));
        assert_eq!(crate::db::eigen::mit_db(|d| d.quellen()).unwrap(), vorher, "Ansehen ändert nichts");

        // nur den Katalog übernehmen
        let u = quelle_zurueckspielen(&zip, 5, false).unwrap();
        assert_eq!(u.eintraege, 1);
        let nach = crate::db::eigen::mit_db(|d| d.quellen()).unwrap();
        let neu = nach.iter().find(|x| x.id == u.id).unwrap();
        assert_eq!((neu.nur_lokal, neu.herkunft.as_str(), neu.lizenz.as_str(), neu.import), (true, "Werkstatt-Installation", "proprietär", crate::db::Importart::Textkatalog));
        assert_eq!(nach.len(), vorher.len() + 1);
        // das Paket nicht ohne „ersetzen“; Fahrzeuge bleiben unberührt
        assert!(quelle_zurueckspielen(&zip, 6, false).is_err());
        assert!(!crate::ablage::existiert(daten.join("fahrzeuge/ALT/fahrzeug.toml")));
        let alt_id = vorher.iter().find(|x| x.name == "Werkstatt").unwrap().id;
        let u = quelle_zurueckspielen(&zip, 6, true).unwrap();
        assert_eq!(u.id, alt_id, "ersetzte Quelle behält ihre Nummer");
        let w = crate::db::eigen::mit_db(|d| d.wissen_zur_teilenummer_an("9Z9906021A", Some(1))).unwrap().unwrap();
        assert_eq!((w.fehler[0].text.as_str(), w.anpassung.get(&5).map(String::as_str)), ("Luftmasse Sicherung", Some("Leerlauf")));
        let inh = inhalt(&zip).unwrap();
        assert!(inh.quellen.unwrap().iter().all(|f| matches!(f.stand, QuellStand::Gleich(_))));
        std::env::remove_var("VAG_DATA_DIR");
        std::env::remove_var("XDG_CONFIG_HOME");
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// Später Schreibfehler: alles (Dokumente, Ablage, eigene Texte) zurück auf den
    /// Stand vorher; ein neuer Versuch klappt. Dazu eine reine Datenbank-Sicherung.
    #[test]
    fn einspielen_alles_oder_nichts_und_reine_datenbanksicherung() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let wurzel = std::env::temp_dir().join(format!("vag-ds-aon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        let daten = wurzel.join("daten");
        std::fs::create_dir_all(daten.join("fahrzeuge/TEST")).unwrap();
        std::env::set_var("VAG_DATA_DIR", &daten);
        std::env::set_var("XDG_CONFIG_HOME", wurzel.join("config"));
        // Sicherungsinhalt: Dokument, Ablage-Eintrag, eigener Text
        let q = wurzel.join("quelle");
        std::fs::create_dir_all(q.join("fahrzeuge/TEST")).unwrap();
        std::fs::write(q.join("fahrzeuge/TEST/bericht.pdf"), b"%PDF neu").unwrap();
        std::fs::write(q.join("fahrzeuge/TEST/fahrzeug.toml"), "kennzeichen = \"T 9\"\n").unwrap();
        std::fs::write(q.join("fahrzeuge/TEST/zweit.pdf"), b"%PDF zwei").unwrap();
        std::fs::write(q.join("fehlertexte.toml"), "\"01627\" = \"aus Sicherung\"\n").unwrap();
        let zip = wurzel.join("sicherung.zip");
        crate::zip::zip_dirs(&[(q.as_path(), DATEN)], &zip).unwrap();
        // Stand hier
        std::fs::write(daten.join("fahrzeuge/TEST/bericht.pdf"), b"%PDF alt").unwrap();
        crate::ablage::schreiben(daten.join("fahrzeuge/TEST/fahrzeug.toml"), "kennzeichen = \"T 1\"\n").unwrap();
        crate::fehlertexte::setzen("01627", "hier").unwrap();
        let stand = || {
            (
                std::fs::read(daten.join("fahrzeuge/TEST/bericht.pdf")).unwrap(),
                daten.join("fahrzeuge/TEST/zweit.pdf").exists(),
                crate::ablage::lesen(daten.join("fahrzeuge/TEST/fahrzeug.toml")).unwrap(),
                crate::fehlertexte::alle().get("01627").cloned(),
            )
        };
        let vorher = stand();
        // Fehler beim letzten Schritt: alles Geschriebene wird zurückgesetzt
        FEHLER_BEI_SCHRITT.with(|f| f.set(Some(3)));
        let e = zurueckspielen(&zip, true).unwrap_err();
        FEHLER_BEI_SCHRITT.with(|f| f.set(None));
        assert!(format!("{e:#}").contains("vorige Stand ist wiederhergestellt"), "{e:#}");
        assert_eq!(stand(), vorher);
        assert!(std::fs::read_dir(daten.parent().unwrap().join("daten")).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains("vor-einspielen")), "Hilfskopie aufgeräumt");
        // neuer Versuch: klappt
        let ok = zurueckspielen(&zip, true).unwrap();
        assert_eq!(ok.ein, 4);
        assert_eq!(std::fs::read(daten.join("fahrzeuge/TEST/bericht.pdf")).unwrap(), b"%PDF neu");
        assert!(crate::ablage::lesen(daten.join("fahrzeuge/TEST/fahrzeug.toml")).unwrap().contains("T 9"));
        assert_eq!(crate::fehlertexte::alle().get("01627").map(String::as_str), Some("aus Sicherung"));

        // reine Datenbank-Sicherung (Kopie + LIESMICH, keine Daten-Dateien): ansehen und einspielen
        let dbq = wurzel.join("dbq");
        std::fs::create_dir_all(&dbq).unwrap();
        let kopie = crate::db::Db::oeffnen(&dbq.join(DB_DATEI)).unwrap();
        kopie.paket_importieren(&crate::db::paket::Datenpaket::aus_text("[quelle]\nname = \"Gesichert\"\n[[fehler]]\ncode = \"P0001\"\ntext = \"t\"\n", false).unwrap(), crate::db::QuellArt::User).unwrap();
        kopie.festschreiben().unwrap();
        drop(kopie);
        for ende in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(dbq.join(format!("{DB_DATEI}{ende}")));
        }
        std::fs::write(dbq.join("LIESMICH.txt"), "x").unwrap();
        let nur_db = wurzel.join("nur-db.zip");
        crate::zip::zip_dirs(&[(dbq.as_path(), DATENBANK)], &nur_db).unwrap();
        let i = inhalt(&nur_db).unwrap();
        assert_eq!(i.quellen.as_ref().map(|q| q.iter().any(|f| f.quelle.name == "Gesichert")), Some(true));
        let e = zurueckspielen(&nur_db, true).unwrap();
        assert!(matches!(e.datenbank, DbEinspielen::Eingespielt(_)), "{e:?}");
        assert!(crate::db::eigen::mit_db(|d| d.quellen()).unwrap().iter().any(|q| q.name == "Gesichert"));
        // fremdes ZIP bleibt abgelehnt
        let fremd = wurzel.join("fremd.zip");
        crate::zip::zip_dirs(&[(q.as_path(), "irgendwas")], &fremd).unwrap();
        assert!(format!("{:#}", zurueckspielen(&fremd, false).unwrap_err()).contains("keine ECUWerkbank-Datensicherung"));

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
