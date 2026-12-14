//! Ablage: alle Daten-Dateien des Datenordners liegen in der Fahrzeug-Datenbank
//! (Tabelle `ablage`, Schlüssel = Pfad relativ zum Datenordner).
//!
//! Die Funktionen nehmen dieselben Pfade wie früher `std::fs` — so ändert sich
//! in den Modulen nur der Aufruf. Pfade **außerhalb** des Datenordners (z. B.
//! eine Datei, die man mit `--datei` übergibt) gehen weiter direkt aufs
//! Dateisystem. Dokumente (PDF, CSV, Mitschnitte) bleiben ebenfalls Dateien.
//!
//! Umstieg: Beim ersten Zugriff werden alle vorhandenen Daten-Dateien
//! übernommen und nach `<Datenordner>/vor-datenbank/` verschoben (Sicherung).

use crate::db::eigen::mit_db;
use crate::db::Db;
use rusqlite::{params, OptionalExtension};
use std::io;
use std::path::{Path, PathBuf};

/// Ordner, in den die übernommenen Dateien verschoben werden.
pub const ALT_ORDNER: &str = "vor-datenbank";

/// Diese übernimmt schon [`crate::db::eigen`] (eigene Texte).
const EIGENE_TEXTE: [&str; 5] = ["fehlertexte.toml", "messwerttexte.toml", "codiertexte.toml", "kennungstexte.toml", "wertetexte.toml"];

/// Unterordner des Datenordners, deren TOML-Dateien in die Ablage gehören
/// (`historie`/`codierung`: Aufbau vor den Fahrzeugordnern).
const BEKANNTE_ORDNER: [&str; 4] = ["fahrzeuge", "historie", "codierung", "demo-service"];

/// Einstellungs-Dateien ohne Endung.
const OHNE_ENDUNG: [&str; 3] = ["aktives-fahrzeug", "erkennung-aus", "lbl-ordner"];

/// Gehört der Pfad in die Ablage? Gibt den Schlüssel zurück.
fn schluessel(p: &Path) -> Option<String> {
    let basis = crate::history::data_dir();
    let rel = p.strip_prefix(&basis).ok()?;
    let name = rel.file_name()?.to_str()?;
    let teile: Vec<&str> = rel.iter().filter_map(|c| c.to_str()).collect();
    // Sprache und eigene Sprachdateien bleiben Dateien: Übersetzungen werden überall
    // gebraucht, auch mitten in einem Datenbankzugriff und bevor es eine Datenbank gibt.
    if teile.first() == Some(&ALT_ORDNER) || teile.first() == Some(&"sprachen") || name == "sprache" {
        return None;
    }
    // Die Kontendatei bleibt eine echte Datei: bei vergessener PIN löscht man sie.
    if teile.len() == 1 && name == "benutzer.toml" {
        return None;
    }
    // nur bekannte Datenpfade: Dateien direkt im Datenordner und die Ordner der
    // Fahrzeuge. Alles andere (z. B. `plugins/` mit `plugin.toml` und Datenpaketen)
    // bleibt eine echte Datei am erwarteten Ort.
    if teile.len() > 1 && !BEKANNTE_ORDNER.contains(&teile[0]) {
        return None;
    }
    let passt = name.ends_with(".toml") && !(teile.len() == 1 && EIGENE_TEXTE.contains(&name)) || (teile.len() == 1 && OHNE_ENDUNG.contains(&name));
    passt.then(|| teile.join("/"))
}

fn fehler(e: anyhow::Error) -> io::Error {
    io::Error::other(format!("{e:#}"))
}

/// Alle passenden Dateien einmal übernehmen und nach `vor-datenbank/` verschieben.
fn uebernehmen(db: &Db) -> anyhow::Result<()> {
    const MARKE: &str = "ablage";
    let schon: i64 = db.con.query_row("SELECT COUNT(*) FROM uebernahme WHERE datei = ?1", params![MARKE], |r| r.get(0))?;
    if schon > 0 {
        return Ok(());
    }
    let basis = crate::history::data_dir();
    let mut dateien = Vec::new();
    let mut stapel = vec![basis.clone()];
    while let Some(d) = stapel.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != ALT_ORDNER) {
                    stapel.push(p);
                }
            } else if let Some(k) = schluessel(&p) {
                dateien.push((p, k));
            }
        }
    }
    let jetzt = crate::report::now_local();
    let tx = db.con.unchecked_transaction()?;
    let mut gelesen = Vec::new();
    for (p, k) in dateien {
        // nicht lesbare Dateien (z. B. kein UTF-8) bleiben, wo sie sind
        if let Ok(t) = std::fs::read_to_string(&p) {
            tx.execute("INSERT OR IGNORE INTO ablage (pfad, inhalt, geaendert) VALUES (?1, ?2, ?3)", params![k, t, jetzt])?;
            gelesen.push((p, k, t));
        }
    }
    tx.execute("INSERT INTO uebernahme (datei, zeitpunkt) VALUES (?1, ?2)", params![MARKE, jetzt])?;
    tx.commit()?;
    // erst nach dem Festschreiben verschieben, und nur, was nachweislich mit
    // demselben Inhalt in der Datenbank steht — so geht nie etwas verloren
    for (p, k, t) in gelesen {
        let drin: Option<String> = db.con.query_row("SELECT inhalt FROM ablage WHERE pfad = ?1", params![k], |r| r.get(0)).optional()?;
        if drin.as_deref() != Some(t.as_str()) {
            continue;
        }
        let ziel = basis.join(ALT_ORDNER).join(&k);
        if let Some(d) = ziel.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::rename(&p, &ziel);
    }
    Ok(())
}

/// Frühere Versionen haben auch Plugin-Dateien (`plugins/**.toml`) in die Ablage
/// übernommen und nach `vor-datenbank/plugins/` verschoben — dort fand das
/// Plugin sie nicht mehr. Einmalig zurückholen: fehlt die Datei am erwarteten
/// Ort, kommt sie aus `vor-datenbank/` (sonst aus der Ablage) zurück; danach
/// wird der Ablage-Eintrag entfernt. Vorhandene Dateien werden nie überschrieben.
fn plugins_zurueckholen(db: &Db) -> anyhow::Result<()> {
    const MARKE: &str = "plugins-zurueck";
    let schon: i64 = db.con.query_row("SELECT COUNT(*) FROM uebernahme WHERE datei = ?1", params![MARKE], |r| r.get(0))?;
    if schon > 0 {
        return Ok(());
    }
    let basis = crate::history::data_dir();
    let eintraege: Vec<(String, String)> = {
        let mut st = db.con.prepare("SELECT pfad, inhalt FROM ablage WHERE pfad LIKE 'plugins/%'")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        v
    };
    // auch Dateien, die nur noch in vor-datenbank/plugins liegen
    let mut aus_ordner = Vec::new();
    let mut stapel = vec![basis.join(ALT_ORDNER).join("plugins")];
    while let Some(d) = stapel.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stapel.push(p);
            } else if let Ok(rel) = p.strip_prefix(basis.join(ALT_ORDNER)) {
                aus_ordner.push(rel.iter().filter_map(|c| c.to_str()).collect::<Vec<_>>().join("/"));
            }
        }
    }
    let mut schluessel: Vec<String> = eintraege.iter().map(|(k, _)| k.clone()).chain(aus_ordner).collect();
    schluessel.sort();
    schluessel.dedup();
    for k in schluessel {
        let ziel = basis.join(&k);
        let alt = basis.join(ALT_ORDNER).join(&k);
        if !ziel.exists() {
            if let Some(d) = ziel.parent() {
                std::fs::create_dir_all(d)?;
            }
            if alt.is_file() {
                std::fs::copy(&alt, &ziel)?;
            } else if let Some((_, t)) = eintraege.iter().find(|(e, _)| *e == k) {
                std::fs::write(&ziel, t)?;
            }
        }
        db.con.execute("DELETE FROM ablage WHERE pfad = ?1", params![k])?;
    }
    db.con.execute("INSERT INTO uebernahme (datei, zeitpunkt) VALUES (?1, ?2)", params![MARKE, crate::report::now_local()])?;
    Ok(())
}

fn mit_ablage<T>(f: impl FnOnce(&Db) -> anyhow::Result<T>) -> io::Result<T> {
    mit_db(|db| {
        plugins_zurueckholen(db)?;
        uebernehmen(db)?;
        if let Err(e) = umbenennen_wiederaufnehmen(db) {
            // nicht alles blockieren — beim nächsten Zugriff erneut versuchen
            eprintln!("Umbenennen fortsetzen: {e:#}");
        }
        f(db)
    })
    .map_err(fehler)
}

/// Vermerk eines laufenden Umbenennens (im Datenordner, keine Ablage-Datei):
/// Prozessnummer, alter und neuer Ordner (relativ, mit `/` am Ende).
const UMBENENNEN_VERMERK: &str = ".umbenennen-laeuft";

fn vermerk_pfad() -> PathBuf {
    crate::history::data_dir().join(UMBENENNEN_VERMERK)
}

fn vermerk_schreiben(von: &str, nach: &str) -> io::Result<()> {
    use std::io::Write;
    let p = vermerk_pfad();
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut f = std::fs::File::create(&p)?;
    // 4. Zeile: Festschreiben wird in der Datenbank vermerkt (siehe [`umbenannt_marke`])
    write!(f, "{}\n{von}\n{nach}\n{VERMERK_V2}\n", std::process::id())?;
    f.sync_all()
}

/// Kennung im Vermerk: das Festschreiben steht als [`umbenannt_marke`] in der Datenbank.
const VERMERK_V2: &str = "marke-in-datenbank";

/// Eintrag in `uebernahme`, der **in derselben Transaktion** wie die neuen Pfade
/// geschrieben wird: steht er da, ist das Umbenennen festgeschrieben — auch bei
/// Ordnern ganz ohne Einträge in der Ablage (nur Dokumente).
fn umbenannt_marke(von: &str, nach: &str) -> String {
    format!("umbenannt:{von}=>{nach}")
}

/// Läuft der Prozess, der den Vermerk geschrieben hat, vielleicht noch?
fn vermerk_aktiv(pid: u32) -> bool {
    if pid == std::process::id() {
        // eigener Prozess: Umbenennen läuft nur unter der Datenbank-Sperre,
        // ein hier gefundener Vermerk ist also liegen geblieben
        return false;
    }
    #[cfg(target_os = "linux")]
    if !Path::new(&format!("/proc/{pid}")).exists() {
        return false;
    }
    // sonst (oder Prozess lebt): nur ein frischer Vermerk gilt als aktiv
    std::fs::metadata(vermerk_pfad()).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|a| a < std::time::Duration::from_secs(60))
}

/// Nach einem Abbruch mitten im Umbenennen (zwischen Verschieben der Dokumente
/// und Festschreiben der Datenbank) Dokumente und Datenbank wieder
/// zusammenbringen. Maßgeblich ist die Datenbank: stehen ihre Einträge beim
/// neuen Ordner, kommen die Dokumente dorthin, sonst zurück zum alten.
fn umbenennen_wiederaufnehmen(db: &Db) -> anyhow::Result<Option<String>> {
    let p = vermerk_pfad();
    let Ok(text) = std::fs::read_to_string(&p) else { return Ok(None) };
    let z: Vec<&str> = text.lines().collect();
    let (Some(pid), Some(&a), Some(&b)) = (z.first().and_then(|s| s.trim().parse::<u32>().ok()), z.get(1), z.get(2)) else {
        let _ = std::fs::remove_file(&p);
        return Ok(None);
    };
    if a.is_empty() || b.is_empty() || vermerk_aktiv(pid) {
        return Ok(None);
    }
    let zahl = |praefix: &str| -> anyhow::Result<usize> {
        let mut st = db.con.prepare("SELECT pfad FROM ablage")?;
        let n = st.query_map([], |r| r.get::<_, String>(0))?.filter_map(|k| k.ok()).filter(|k| k.starts_with(praefix)).count();
        Ok(n)
    };
    let basis = crate::history::data_dir();
    let (von, nach) = (basis.join(a.trim_end_matches('/')), basis.join(b.trim_end_matches('/')));
    let marke = umbenannt_marke(a, b);
    let v2 = z.get(3).is_some_and(|l| l.trim() == VERMERK_V2);
    let festgeschrieben = if v2 {
        Some(db.con.query_row("SELECT COUNT(*) FROM uebernahme WHERE datei = ?1", params![marke], |r| r.get::<_, i64>(0))? > 0)
    } else {
        // Vermerk einer älteren Version: aus den Einträgen schließen
        match (zahl(a)?, zahl(b)?) {
            (0, n) if n > 0 => Some(true),
            (n, 0) if n > 0 => Some(false),
            _ => None,
        }
    };
    let mut meldung = None;
    let ziehen = |q: &Path, z: &Path| -> io::Result<bool> {
        if q.exists() && !z.exists() {
            if let Some(d) = z.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::rename(q, z)?;
            return Ok(true);
        }
        Ok(false)
    };
    match festgeschrieben {
        Some(true) => {
            // festgeschrieben: Dokumente gehören zum neuen Ordner
            if ziehen(&von, &nach)? {
                meldung = Some(format!("{} → {}", von.display(), nach.display()));
            }
        }
        Some(false) => {
            // nicht festgeschrieben: Dokumente zurück zum alten Ordner
            if ziehen(&nach, &von)? {
                meldung = Some(format!("{} → {}", nach.display(), von.display()));
            }
        }
        None if von.exists() && nach.exists() => {
            // unklar und Dokumente in beiden Ordnern: nichts raten, Vermerk behalten
            eprintln!("Abgebrochenes Umbenennen {} → {}: Stand unklar, bitte beide Ordner prüfen.", von.display(), nach.display());
            return Ok(None);
        }
        None => {} // nur ein Ordner da: nichts zusammenzuführen
    }
    // Dokumente liegen jetzt beim Ordner der Datenbank (sonst Fehler oben, Vermerk bleibt)
    if (festgeschrieben == Some(true) && von.exists()) || (festgeschrieben == Some(false) && nach.exists()) {
        anyhow::bail!("Abgebrochenes Umbenennen: {} und {} sind beide belegt — bitte prüfen", von.display(), nach.display());
    }
    db.con.execute("DELETE FROM uebernahme WHERE datei = ?1", params![marke])?;
    std::fs::remove_file(&p)?;
    if let Some(m) = &meldung {
        eprintln!("Abgebrochenes Umbenennen fortgesetzt: {m}");
    }
    Ok(meldung)
}

/// Wie `std::fs::read_to_string`.
pub fn lesen(p: impl AsRef<Path>) -> io::Result<String> {
    let p = p.as_ref();
    let Some(k) = schluessel(p) else { return std::fs::read_to_string(p) };
    mit_ablage::<Option<String>>(|db| Ok(db.con.query_row("SELECT inhalt FROM ablage WHERE pfad = ?1", params![k], |r| r.get::<_, String>(0)).optional()?))?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{} nicht in der Ablage", p.display())))
}

/// Wie `std::fs::write` (Ordner werden bei Bedarf angelegt).
pub fn schreiben(p: impl AsRef<Path>, inhalt: impl AsRef<[u8]>) -> io::Result<()> {
    let p = p.as_ref();
    let Some(k) = schluessel(p) else {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        return std::fs::write(p, inhalt);
    };
    let text = String::from_utf8_lossy(inhalt.as_ref()).to_string();
    mit_ablage(|db| {
        db.con.execute(
            "INSERT INTO ablage (pfad, inhalt, geaendert) VALUES (?1, ?2, ?3) ON CONFLICT(pfad) DO UPDATE SET inhalt = excluded.inhalt, geaendert = excluded.geaendert",
            params![k, text, crate::report::now_local()],
        )?;
        Ok(())
    })
}

/// Kandidat Nummer `n` für einen neuen Eintrag: `name.toml`, `name-2.toml`, `name-3.toml` …
fn kandidat(p: &Path, n: u32) -> PathBuf {
    if n <= 1 {
        return p.to_path_buf();
    }
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let name = match p.extension().and_then(|e| e.to_str()) {
        Some(e) => format!("{stem}-{n}.{e}"),
        None => format!("{stem}-{n}"),
    };
    p.with_file_name(name)
}

/// Laufende Nummer eines mit [`neu_anlegen`] vergebenen Namens (`1700.toml` → 1,
/// `1700-2.toml` → 2) — für die Reihenfolge bei gleichem Zeitstempel.
pub fn folge(p: &Path) -> u32 {
    p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.rsplit_once('-')).and_then(|(_, n)| n.parse().ok()).unwrap_or(1)
}

/// Neuen Eintrag anlegen, **ohne** einen vorhandenen zu überschreiben: ist
/// `p` schon belegt (z. B. gleicher Zeitstempel), wird `name-2`, `name-3` …
/// genommen. Sicher auch bei gleichzeitigem Speichern (die Datenbank vergibt
/// jeden Pfad nur einmal; außerhalb des Datenordners: `create_new`).
/// Gibt den tatsächlich verwendeten Pfad zurück.
pub fn neu_anlegen(p: impl AsRef<Path>, inhalt: impl AsRef<[u8]>) -> io::Result<PathBuf> {
    let p = p.as_ref();
    let inhalt = inhalt.as_ref();
    for n in 1..=10_000 {
        let ziel = kandidat(p, n);
        match schluessel(&ziel) {
            Some(k) => {
                let text = String::from_utf8_lossy(inhalt).to_string();
                let neu = mit_ablage(|db| Ok(db.con.execute("INSERT OR IGNORE INTO ablage (pfad, inhalt, geaendert) VALUES (?1, ?2, ?3)", params![k, text, crate::report::now_local()])? == 1))?;
                if neu {
                    return Ok(ziel);
                }
            }
            None => {
                if let Some(d) = ziel.parent() {
                    std::fs::create_dir_all(d)?;
                }
                match std::fs::OpenOptions::new().write(true).create_new(true).open(&ziel) {
                    Ok(mut f) => {
                        use std::io::Write;
                        f.write_all(inhalt)?;
                        return Ok(ziel);
                    }
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(e),
                }
            }
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("kein freier Name für {}", p.display())))
}

/// Gibt es den Eintrag (bzw. die Datei)?
pub fn existiert(p: impl AsRef<Path>) -> bool {
    let p = p.as_ref();
    match schluessel(p) {
        Some(_) => lesen(p).is_ok(),
        None => p.exists(),
    }
}

/// Gibt es den Ordner — als echten Ordner **oder** mit Einträgen in der Ablage?
/// Nach dem Einspielen einer Sicherung stehen Fahrzeuge ohne eigene Dokumente
/// nur in der Datenbank; ein leerer Ordner auf der Platte fehlt dann.
pub fn ordner_da(p: impl AsRef<Path>) -> bool {
    let p = p.as_ref();
    if p.is_dir() {
        return true;
    }
    let basis = crate::history::data_dir();
    let Ok(rel) = p.strip_prefix(&basis) else { return false };
    let praefix = rel.iter().filter_map(|c| c.to_str()).collect::<Vec<_>>().join("/");
    if praefix.is_empty() || schluessel(&p.join("x.toml")).is_none() {
        return false; // kein Datenpfad der Ablage
    }
    let muster = format!("{}/%", praefix.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    mit_ablage(|db| Ok(db.con.query_row("SELECT EXISTS(SELECT 1 FROM ablage WHERE pfad LIKE ?1 ESCAPE '\\')", params![muster], |r| r.get::<_, bool>(0))?)).unwrap_or(false)
}

/// Wie `std::fs::remove_file`.
pub fn entfernen(p: impl AsRef<Path>) -> io::Result<()> {
    let p = p.as_ref();
    let Some(k) = schluessel(p) else { return std::fs::remove_file(p) };
    mit_ablage(|db| Ok(db.con.execute("DELETE FROM ablage WHERE pfad = ?1", params![k])?)).map(|_| ())
}

/// Daten-Einträge direkt in einem Ordner (ohne Unterordner), als volle Pfade,
/// sortiert. Außerhalb des Datenordners: die Dateien des Ordners.
pub fn liste(ordner: &Path) -> Vec<PathBuf> {
    let basis = crate::history::data_dir();
    let Ok(rel) = ordner.strip_prefix(&basis) else {
        let mut v: Vec<PathBuf> = std::fs::read_dir(ordner).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        v.sort();
        return v;
    };
    let praefix = rel.iter().filter_map(|c| c.to_str()).collect::<Vec<_>>().join("/");
    let praefix = if praefix.is_empty() { String::new() } else { format!("{praefix}/") };
    let mut v: Vec<PathBuf> = mit_ablage(|db| {
        let mut st = db.con.prepare("SELECT pfad FROM ablage WHERE pfad LIKE ?1 ESCAPE '\\'")?;
        let muster = format!("{}%", praefix.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let v = st
            .query_map(params![muster], |r| r.get::<_, String>(0))?
            .filter_map(|k| k.ok())
            .filter(|k| !k[praefix.len()..].contains('/'))
            .map(|k| basis.join(k))
            .collect();
        Ok(v)
    })
    .unwrap_or_default();
    v.sort();
    v
}

/// Unterordner, die Einträge enthalten (z. B. alle Fahrzeuge unter `fahrzeuge/`).
pub fn unterordner(ordner: &Path) -> Vec<PathBuf> {
    let basis = crate::history::data_dir();
    let Ok(rel) = ordner.strip_prefix(&basis) else { return Vec::new() };
    let praefix = rel.iter().filter_map(|c| c.to_str()).collect::<Vec<_>>().join("/");
    let praefix = if praefix.is_empty() { String::new() } else { format!("{praefix}/") };
    let mut namen: Vec<String> = mit_ablage(|db| {
        let mut st = db.con.prepare("SELECT pfad FROM ablage")?;
        let v = st.query_map([], |r| r.get::<_, String>(0))?.filter_map(|k| k.ok()).collect::<Vec<_>>();
        Ok(v)
    })
    .unwrap_or_default()
    .into_iter()
    .filter_map(|k| k.strip_prefix(&praefix).and_then(|r| r.split_once('/')).map(|(o, _)| o.to_string()))
    .collect();
    namen.sort();
    namen.dedup();
    namen.into_iter().map(|n| ordner.join(n)).collect()
}

#[cfg(test)]
thread_local! {
    /// Test: Festschreiben nach dem Verschieben scheitern lassen
    static FESTSCHREIBEN_SCHEITERT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Test: Festschreiben-Marke eines Umbenennens setzen (wie nach dem Commit, vor dem Aufräumen).
#[cfg(test)]
pub(crate) fn test_umbenannt_markieren(von: &Path, nach: &Path) {
    let basis = crate::history::data_dir();
    let rel = |p: &Path| format!("{}/", p.strip_prefix(&basis).unwrap().iter().filter_map(|c| c.to_str()).collect::<Vec<_>>().join("/"));
    mit_db(|db| {
        db.con.execute("INSERT OR REPLACE INTO uebernahme (datei, zeitpunkt) VALUES (?1, '')", params![umbenannt_marke(&rel(von), &rel(nach))])?;
        Ok(())
    })
    .unwrap();
}

/// Test: das nächste Festschreiben beim Umbenennen scheitern lassen (dieser Thread).
#[cfg(test)]
pub(crate) fn festschreiben_scheitern_lassen() {
    FESTSCHREIBEN_SCHEITERT.with(|f| f.set(true));
}

/// Ordner umbenennen: Einträge in der Ablage und echte Dateien (PDFs …) gleich mit.
pub fn ordner_umbenennen(von: &Path, nach: &Path) -> io::Result<()> {
    ordner_umbenennen_mit(von, nach, &[])
}

/// Ordner umbenennen — ausfallsicher:
/// 1. Ziel muss frei sein (kein Ordner, keine Einträge) — vorhandene Daten bleiben unberührt;
/// 2. in **einer** Datenbank-Transaktion: alle Pfade umstellen und `neu`
///    (z. B. die aktualisierte `fahrzeug.toml` unter dem neuen Pfad) schreiben;
/// 3. noch vor dem Festschreiben die echten Dateien verschieben — scheitert das,
///    wird die Transaktion verworfen (alles wie vorher);
/// 4. festschreiben — scheitert das, werden die Dateien zurückverschoben.
///
/// Datenbank und Dokumente liegen danach also immer im selben Ordner.
pub fn ordner_umbenennen_mit(von: &Path, nach: &Path, neu: &[(PathBuf, String)]) -> io::Result<()> {
    if nach.exists() || ordner_da(nach) {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} gibt es schon", nach.display())));
    }
    let basis = crate::history::data_dir();
    let rel = |p: &Path| p.strip_prefix(&basis).ok().map(|r| format!("{}/", r.iter().filter_map(|c| c.to_str()).collect::<Vec<_>>().join("/")));
    let verschieben = |a: &Path, b: &Path| -> io::Result<()> {
        if a.exists() {
            if let Some(d) = b.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::rename(a, b)?;
        }
        Ok(())
    };
    let (Some(a), Some(b)) = (rel(von), rel(nach)) else {
        // außerhalb des Datenordners: nur Dateisystem
        return verschieben(von, nach);
    };
    mit_ablage(|db| {
        let tx = db.con.unchecked_transaction()?;
        let alte: Vec<String> = {
            let mut st = tx.prepare("SELECT pfad FROM ablage")?;
            let v = st.query_map([], |r| r.get::<_, String>(0))?.filter_map(|k| k.ok()).filter(|k| k.starts_with(&a)).collect();
            v
        };
        for k in alte {
            tx.execute("UPDATE ablage SET pfad = ?1 WHERE pfad = ?2", params![format!("{b}{}", &k[a.len()..]), k])?;
        }
        for (p, inhalt) in neu {
            let k = schluessel(p).ok_or_else(|| anyhow::anyhow!("{} ist kein Eintrag der Ablage", p.display()))?;
            tx.execute(
                "INSERT INTO ablage (pfad, inhalt, geaendert) VALUES (?1, ?2, ?3) ON CONFLICT(pfad) DO UPDATE SET inhalt = excluded.inhalt, geaendert = excluded.geaendert",
                params![k, inhalt, crate::report::now_local()],
            )?;
        }
        // eindeutiger Abschlusszustand: diese Marke wird mit den Pfaden festgeschrieben
        tx.execute("INSERT OR REPLACE INTO uebernahme (datei, zeitpunkt) VALUES (?1, ?2)", params![umbenannt_marke(&a, &b), crate::report::now_local()])?;
        // Vermerk für den Fall eines Abbruchs (Absturz, Strom weg) zwischen
        // Verschieben und Festschreiben — siehe `umbenennen_wiederaufnehmen`
        vermerk_schreiben(&a, &b)?;
        // Dateien verschieben, solange die Transaktion noch offen ist (Fehler → Rollback beim Verlassen)
        if let Err(e) = verschieben(von, nach) {
            let _ = std::fs::remove_file(vermerk_pfad());
            return Err(e.into());
        }
        #[cfg(test)]
        let commit = if FESTSCHREIBEN_SCHEITERT.with(|f| f.replace(false)) { Err(anyhow::anyhow!("Test: Festschreiben scheitert")) } else { tx.commit().map_err(anyhow::Error::from) };
        #[cfg(not(test))]
        let commit = tx.commit().map_err(anyhow::Error::from);
        if let Err(e) = commit {
            // Datenbank bleibt beim alten Pfad → Dateien zurück
            if let Err(z) = verschieben(nach, von) {
                // Vermerk bleibt: beim nächsten Zugriff wird es erneut versucht
                anyhow::bail!("{e:#}; Dateien konnten nicht zurückverschoben werden ({z}) — sie liegen in {}", nach.display());
            }
            let _ = std::fs::remove_file(vermerk_pfad());
            return Err(e);
        }
        // erledigt: erst Vermerk weg, dann Marke (bleibt sie liegen, stört sie nicht)
        let _ = std::fs::remove_file(vermerk_pfad());
        let _ = db.con.execute("DELETE FROM uebernahme WHERE datei = ?1", params![umbenannt_marke(&a, &b)]);
        Ok(())
    })
}

/// Einträge unter `ordner` als echte Dateien nach `ziel` schreiben (für ZIP-Exporte).
/// Gibt die Zahl geschriebener Dateien zurück.
pub fn ausgeben(ordner: &Path, ziel: &Path) -> io::Result<usize> {
    let basis = crate::history::data_dir();
    let Ok(rel) = ordner.strip_prefix(&basis) else { return Ok(0) };
    let praefix = rel.iter().filter_map(|c| c.to_str()).collect::<Vec<_>>().join("/");
    let praefix = if praefix.is_empty() { String::new() } else { format!("{praefix}/") };
    let eintraege: Vec<(String, String)> = mit_ablage(|db| {
        let mut st = db.con.prepare("SELECT pfad, inhalt FROM ablage")?;
        let v = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.filter_map(|k| k.ok()).filter(|(k, _)| k.starts_with(&praefix)).collect();
        Ok(v)
    })?;
    for (k, inhalt) in &eintraege {
        let p = ziel.join(&k[praefix.len()..]);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(p, inhalt)?;
    }
    Ok(eintraege.len())
}

/// Dateien aus einem Ordner (z. B. frisch entpackte Sicherung) in die Ablage holen.
/// `ueberschreiben` = false: vorhandene Einträge bleiben. Gibt die Zahl übernommener zurück.
pub fn einlesen(ordner: &Path, ueberschreiben: bool) -> io::Result<usize> {
    let basis = crate::history::data_dir();
    let mut n = 0;
    let mut stapel = vec![ordner.to_path_buf()];
    while let Some(d) = stapel.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stapel.push(p);
                continue;
            }
            let Ok(rel) = p.strip_prefix(ordner) else { continue };
            let ziel = basis.join(rel);
            if schluessel(&ziel).is_none() {
                continue;
            }
            if !ueberschreiben && existiert(&ziel) {
                continue;
            }
            if let Ok(t) = std::fs::read_to_string(&p) {
                schreiben(&ziel, t)?;
                n += 1;
            }
        }
    }
    Ok(n)
}

/// Ist das ein Daten-Eintrag (liegt in der Datenbank statt als Datei)?
pub fn ist_daten(p: impl AsRef<Path>) -> bool {
    schluessel(p.as_ref()).is_some()
}

/// Ordner samt seinen Daten-Einträgen als echte Dateien nach `ziel` kopieren
/// (Dokumente wie PDF/CSV + Einträge aus der Datenbank) — für ZIP-Exporte.
pub fn als_ordner(ordner: &Path, ziel: &Path) -> io::Result<usize> {
    let mut n = 0;
    let mut stapel = vec![ordner.to_path_buf()];
    while let Some(d) = stapel.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().and_then(|x| x.to_str()).unwrap_or("");
            if p.is_dir() {
                if name != ALT_ORDNER {
                    stapel.push(p);
                }
                continue;
            }
            if name.starts_with("fahrzeugdaten.sqlite") || name.ends_with(".uebernommen") || ist_daten(&p) {
                continue;
            }
            let Ok(rel) = p.strip_prefix(ordner) else { continue };
            let z = ziel.join(rel);
            if let Some(d) = z.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::copy(&p, &z)?;
            n += 1;
        }
    }
    Ok(n + ausgeben(ordner, ziel)?)
}

/// Ordner (mit Daten-Einträgen) als ZIP schreiben; `praefix` = Ordner im ZIP.
pub fn ordner_zippen(ordner: &Path, out: &Path, praefix: &str) -> anyhow::Result<usize> {
    let stufe = std::env::temp_dir().join(format!("ecu-werkbank-zip-{}-{}", std::process::id(), crate::report::unix_now()));
    let _ = std::fs::remove_dir_all(&stufe);
    std::fs::create_dir_all(&stufe)?;
    let r = als_ordner(ordner, &stufe).map_err(anyhow::Error::from).and_then(|_| crate::zip::zip_dir(&stufe, out, praefix));
    let _ = std::fs::remove_dir_all(&stufe);
    r
}

/// Dateien aus `quelle` (z. B. entpackte Sicherung) nach `ziel_basis` einspielen:
/// Daten-Einträge in die Datenbank, Dokumente als Dateien. Vorhandenes bleibt,
/// außer `ueberschreiben`. Gibt (eingespielt, übersprungen, relative Pfade) zurück.
pub fn einspielen(quelle: &Path, ziel_basis: &Path, ueberschreiben: bool) -> io::Result<(usize, usize, Vec<String>)> {
    let (mut ein, mut ueber, mut pfade) = (0, 0, Vec::new());
    let mut stapel = vec![quelle.to_path_buf()];
    while let Some(d) = stapel.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stapel.push(p);
                continue;
            }
            let Ok(rel) = p.strip_prefix(quelle) else { continue };
            let ziel = ziel_basis.join(rel);
            let vorhanden = if ist_daten(&ziel) { existiert(&ziel) } else { ziel.exists() };
            if vorhanden && !ueberschreiben {
                ueber += 1;
                continue;
            }
            if ist_daten(&ziel) {
                schreiben(&ziel, std::fs::read(&p)?)?;
            } else {
                if let Some(d) = ziel.parent() {
                    std::fs::create_dir_all(d)?;
                }
                std::fs::copy(&p, &ziel)?;
            }
            ein += 1;
            pfade.push(rel.iter().filter_map(|c| c.to_str()).collect::<Vec<_>>().join("/"));
        }
    }
    Ok((ein, ueber, pfade))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Kontendatei bleibt eine echte Datei (bei vergessener PIN löscht man sie).
    #[test]
    fn kontendatei_bleibt_datei() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let basis = crate::history::data_dir();
        assert_eq!(schluessel(&basis.join("benutzer.toml")), None);
        assert!(schluessel(&basis.join("fahrzeuge/X/benutzer.toml")).is_some(), "nur oben im Datenordner");
    }

    #[test]
    fn schluessel_nur_fuer_daten_im_datenordner() {
        // andere Tests stellen den Datenordner um
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let b = crate::history::data_dir();
        assert_eq!(schluessel(&b.join("fahrzeuge/X/historie/1.toml")).as_deref(), Some("fahrzeuge/X/historie/1.toml"));
        assert_eq!(schluessel(&b.join("aktives-fahrzeug")).as_deref(), Some("aktives-fahrzeug"));
        assert!(schluessel(&b.join("sprache")).is_none(), "Sprache bleibt Datei");
        assert!(schluessel(&b.join("sprachen/en.toml")).is_none());
        assert!(schluessel(&b.join("fahrzeuge/X/berichte/a.pdf")).is_none(), "Dokumente bleiben Dateien");
        assert!(schluessel(&b.join("fehlertexte.toml")).is_none(), "macht db::eigen");
        assert!(schluessel(&b.join("vor-datenbank/fahrzeuge/X/fahrzeug.toml")).is_none());
        assert!(schluessel(Path::new("/irgendwo/datei.toml")).is_none(), "außerhalb: Dateisystem");
        assert!(schluessel(&b.join("plugins/p/plugin.toml")).is_none(), "Plugins bleiben Dateien");
        assert!(schluessel(&b.join("plugins/p/daten/x.toml")).is_none());
        assert!(schluessel(&b.join("unbekannt/x.toml")).is_none(), "nur bekannte Datenpfade");
        assert_eq!(schluessel(&b.join("demo-service/s.toml")).as_deref(), Some("demo-service/s.toml"));
    }

    #[test]
    fn umstieg_laesst_plugins_und_unlesbares_liegen_und_holt_alte_plugins_zurueck() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("vag-ablage-umstieg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("VAG_DATA_DIR", &dir);
        let w = |rel: &str, inhalt: &[u8]| {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, inhalt).unwrap();
        };
        w("fahrzeuge/X/fahrzeug.toml", b"kennzeichen = \"T\"\n");
        w("fahrzeuge/X/kaputt.toml", &[0xFF, 0xFE, 0x00]); // kein UTF-8
        w("plugins/neu/plugin.toml", b"[plugin]\nname = \"N\"\n");
        // so hatte eine frühere Version ein Plugin verschoben:
        w("vor-datenbank/plugins/alt/plugin.toml", b"[plugin]\nname = \"A\"\n");
        w("vor-datenbank/plugins/alt/daten/d.toml", b"x = 1\n");
        crate::db::eigen::mit_db(|db| {
            db.con.execute("INSERT INTO ablage (pfad, inhalt, geaendert) VALUES ('plugins/alt/plugin.toml', 'x', '')", [])?;
            Ok(())
        })
        .unwrap();
        assert_eq!(lesen(dir.join("fahrzeuge/X/fahrzeug.toml")).unwrap(), "kennzeichen = \"T\"\n");
        assert!(!dir.join("fahrzeuge/X/fahrzeug.toml").exists(), "übernommen und verschoben");
        assert!(dir.join("vor-datenbank/fahrzeuge/X/fahrzeug.toml").exists());
        assert!(dir.join("fahrzeuge/X/kaputt.toml").exists(), "nicht lesbar: bleibt liegen");
        assert!(dir.join("plugins/neu/plugin.toml").exists(), "Plugin bleibt Datei");
        assert_eq!(std::fs::read_to_string(dir.join("plugins/alt/plugin.toml")).unwrap(), "[plugin]\nname = \"A\"\n", "aus vor-datenbank zurückgeholt");
        assert!(dir.join("plugins/alt/daten/d.toml").exists());
        let rest: i64 = crate::db::eigen::mit_db(|db| Ok(db.con.query_row("SELECT COUNT(*) FROM ablage WHERE pfad LIKE 'plugins/%'", [], |r| r.get(0))?)).unwrap();
        assert_eq!(rest, 0);
        let (gut, schlecht) = crate::plugins::alle_in(&dir.join("plugins"));
        assert_eq!(gut.len() + schlecht.len(), 2, "beide Plugins wieder an ihrem Ort");
        std::env::remove_var("VAG_DATA_DIR");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
