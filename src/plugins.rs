//! Plugins (Roadmap 42/60): ein Ordner je Plugin unter `<Datenordner>/plugins/`
//! (oder `VAG_PLUGINS`) mit einer Beschreibung `plugin.toml`.
//!
//! Ein Plugin kann bringen:
//! - **Daten** (Hersteller, Steuergeräte, Fehlertexte, DBC …): Dateien, die wie
//!   ein normaler Import in die Fahrzeug-Datenbank übernommen werden.
//! - **Funktionen** (Analyse): Rhai-Skripte mit denselben Funktionen wie unter
//!   Werkzeuge → Skripte — also **nur lesen** am Auto.
//! - **Decoder**: eine Rhai-Funktion rechnet die Rohbytes einer UDS-Kennung
//!   (DID) in Text um. Ohne Zugriff aufs Auto, mit Rechenzeit-Grenze.
//! - **Importer**: eine Rhai-Funktion wandelt eine Datei in einem eigenen
//!   Format (eigene Endung) in ein Datenpaket um. Ohne Zugriff aufs Auto und
//!   aufs Dateisystem, mit Rechenzeit-Grenze; das Ergebnis wird wie jedes
//!   Datenpaket streng geprüft. Eingebaute Formate (.dbc, .toml …) bleiben
//!   eingebaut.
//!
//! Bewusst nicht: Codierer und Flasher. Fremder Code kann nichts ans Auto
//! schreiben — Schreiben geht nur über die eingebauten Seiten mit Rückfrage.
//! Dateien eines Plugins müssen in seinem Ordner liegen (kein `..`, kein
//! absoluter Pfad).
//!
//! ```toml
//! [plugin]
//! name = "Beispiel"
//! version = "0.1"
//! autor = "Max Muster"
//! beschreibung = "Was das Plugin macht"
//! daten = ["daten.toml"]
//!
//! [[funktion]]
//! name = "Bordspannung"
//! skript = "bordspannung.rhai"
//! beschreibung = "Spannung 10× lesen"
//!
//! [[decoder]]
//! did = "0x2203"          # oder als Zahl
//! adresse = "01"          # optional (hex): nur für dieses Steuergerät
//! name = "Öltemperatur"
//! skript = "decoder.rhai" # muss fn dekodieren(daten) enthalten
//!
//! [[importer]]
//! name = "Werkstatt-Tabelle"
//! endungen = ["wtab"]      # ohne Punkt; nicht dbc/toml/json/csv/txt/odx/pdx
//! skript = "import.rhai"  # muss fn umwandeln(text) enthalten → Datenpaket (TOML-Text)
//! ```

use crate::labels::LabelDb;
use crate::pruefsumme;
use crate::tr;
use crate::transport::Backend;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// Dateiname der Beschreibung in jedem Plugin-Ordner.
pub const BESCHREIBUNG: &str = "plugin.toml";
/// Höchstzahl Rechenschritte je Decoder-Aufruf (gegen Endlosschleifen).
const DECODER_SCHRITTE: u64 = 200_000;
/// Höchstzahl Rechenschritte je Import (größere Dateien brauchen mehr).
const IMPORTER_SCHRITTE: u64 = 50_000_000;
/// Größte Datei, die ein Plugin-Importer liest.
const IMPORTER_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// Endungen, die das Programm selbst liest — kein Plugin darf sie übernehmen.
const EINGEBAUTE_ENDUNGEN: [&str; 9] = ["dbc", "toml", "json", "csv", "txt", "odx", "pdx", "odx-d", "odx-c"];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kopf {
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub autor: String,
    #[serde(default)]
    pub beschreibung: String,
    #[serde(default)]
    pub lizenz: String,
    /// Daten-Dateien (relativ zum Plugin-Ordner)
    #[serde(default)]
    pub daten: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Funktion {
    pub name: String,
    pub skript: String,
    #[serde(default)]
    pub beschreibung: String,
}

/// Zahl oder Text („0x2203“, „2203“ = hex) — für DID und Adresse.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Zahl {
    Zahl(i64),
    Text(String),
}

impl Zahl {
    fn wert(&self) -> Option<u16> {
        match self {
            Zahl::Zahl(n) => u16::try_from(*n).ok(),
            Zahl::Text(t) => u16::from_str_radix(t.trim().trim_start_matches("0x").trim_start_matches("0X"), 16).ok(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct DecoderRoh {
    did: Zahl,
    #[serde(default)]
    adresse: Option<Zahl>,
    #[serde(default)]
    name: String,
    skript: String,
}

#[derive(Debug, Clone)]
pub struct Decoder {
    pub did: u16,
    pub adresse: Option<u16>,
    pub name: String,
    pub skript: String,
}

/// Importer für ein eigenes Dateiformat.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Importer {
    pub name: String,
    /// Dateiendungen ohne Punkt (klein geschrieben verglichen)
    pub endungen: Vec<String>,
    pub skript: String,
}

/// Roh-Algorithmus aus der TOML-Tabelle `[pruefsumme.algorithmus]`: ein
/// getaggtes „enum“ über `typ` (crc16/crc32/additiv/xor), die übrigen Felder
/// sind je nach Typ nötig oder überflüssig — das prüft erst die Umwandlung
/// in [`pruefsumme::Algorithmus`].
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct AlgorithmusRoh {
    typ: String,
    #[serde(default)]
    poly: Option<u32>,
    #[serde(default)]
    init: Option<u32>,
    #[serde(default)]
    refin: Option<bool>,
    #[serde(default)]
    refout: Option<bool>,
    #[serde(default)]
    xorout: Option<u32>,
    #[serde(default)]
    breite: Option<u8>,
}

/// Roh-Profil aus `[[pruefsumme]]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct PruefsummeRoh {
    #[serde(default)]
    name: String,
    bereiche: Vec<(u32, u32)>,
    algorithmus: AlgorithmusRoh,
    summe_bei: u32,
    breite: u8,
    big_endian: bool,
}

/// Pflichtfeld für einen Algorithmus-Typ: fehlt es, ein verständlicher Fehler.
fn pruefsumme_pflichtfeld<T>(wert: Option<T>, profil_name: &str, typ: &str, feld: &str) -> Result<T> {
    wert.ok_or_else(|| anyhow::anyhow!(tr!("Prüfsumme „{a}“: Typ „{b}“ braucht das Feld „{c}“", a = profil_name, b = typ, c = feld)))
}

/// `u32`-Rohwert auf `u16` einschränken (für die 16-Bit-CRC-Felder).
fn pruefsumme_u16(wert: u32, profil_name: &str, feld: &str) -> Result<u16> {
    u16::try_from(wert).map_err(|_| anyhow::anyhow!(tr!("Prüfsumme „{a}“: „{b}“ passt nicht in 16 Bit", a = profil_name, b = feld)))
}

/// Roh-Algorithmus in den geprüften [`pruefsumme::Algorithmus`] umwandeln.
/// Unbekannter `typ` → Fehler, der den geschriebenen Namen wörtlich nennt.
fn pruefsumme_algorithmus(r: AlgorithmusRoh, profil_name: &str) -> Result<pruefsumme::Algorithmus> {
    match r.typ.as_str() {
        "crc16" => Ok(pruefsumme::Algorithmus::Crc16 {
            poly: pruefsumme_u16(pruefsumme_pflichtfeld(r.poly, profil_name, "crc16", "poly")?, profil_name, "poly")?,
            init: pruefsumme_u16(pruefsumme_pflichtfeld(r.init, profil_name, "crc16", "init")?, profil_name, "init")?,
            refin: pruefsumme_pflichtfeld(r.refin, profil_name, "crc16", "refin")?,
            refout: pruefsumme_pflichtfeld(r.refout, profil_name, "crc16", "refout")?,
            xorout: pruefsumme_u16(pruefsumme_pflichtfeld(r.xorout, profil_name, "crc16", "xorout")?, profil_name, "xorout")?,
        }),
        "crc32" => Ok(pruefsumme::Algorithmus::Crc32 {
            poly: pruefsumme_pflichtfeld(r.poly, profil_name, "crc32", "poly")?,
            init: pruefsumme_pflichtfeld(r.init, profil_name, "crc32", "init")?,
            refin: pruefsumme_pflichtfeld(r.refin, profil_name, "crc32", "refin")?,
            refout: pruefsumme_pflichtfeld(r.refout, profil_name, "crc32", "refout")?,
            xorout: pruefsumme_pflichtfeld(r.xorout, profil_name, "crc32", "xorout")?,
        }),
        "additiv" => Ok(pruefsumme::Algorithmus::Additiv {
            breite: pruefsumme_pflichtfeld(r.breite, profil_name, "additiv", "breite")?,
        }),
        "xor" => Ok(pruefsumme::Algorithmus::Xor),
        other => bail!(tr!("Prüfsumme „{a}“: unbekannter Algorithmus-Typ „{b}“", a = profil_name, b = other)),
    }
}

/// Ergebnisbreite (Bit) eines Algorithmus — für den Lade-Zeit-Abgleich mit
/// der Feldbreite `breite` des Profils. Crc16/Crc32/Xor liefern immer dieselbe
/// Breite; bei Additiv ist es die eigene, ebenfalls geprüfte Breite.
fn algorithmus_breite(algo: &pruefsumme::Algorithmus) -> u8 {
    match *algo {
        pruefsumme::Algorithmus::Crc16 { .. } => 16,
        pruefsumme::Algorithmus::Crc32 { .. } => 32,
        pruefsumme::Algorithmus::Additiv { breite } => breite,
        pruefsumme::Algorithmus::Xor => 8,
    }
}

/// Roh-Profil in den geprüften [`pruefsumme::Profil`] umwandeln.
///
/// Prüft zusätzlich zur reinen Umwandlung, dass die Feldbreite `breite` (und
/// bei Additiv die algorithmuseigene Breite) eine der unterstützten Breiten
/// 8/16/32 Bit ist und dass der Algorithmus nicht mehr Bits liefert, als das
/// Feld aufnehmen kann — sonst schriebe `korrigieren` nichts, zu wenig, oder
/// (bei sehr großer Breite) über das Feld hinaus in die Datei.
fn pruefsumme_profil(r: PruefsummeRoh) -> Result<pruefsumme::Profil> {
    if r.name.trim().is_empty() {
        bail!(tr!("Prüfsumme ohne Namen"));
    }
    let algorithmus = pruefsumme_algorithmus(r.algorithmus, &r.name)?;
    if let pruefsumme::Algorithmus::Additiv { breite } = algorithmus {
        if !matches!(breite, 8 | 16 | 32) {
            bail!(tr!(
                "Prüfsumme „{a}“: additiv-Breite {b} ist ungültig (erlaubt sind nur 8, 16 oder 32 Bit)",
                a = r.name,
                b = breite
            ));
        }
    }
    if !matches!(r.breite, 8 | 16 | 32) {
        bail!(tr!(
            "Prüfsumme „{a}“: Feldbreite {b} ist ungültig (erlaubt sind nur 8, 16 oder 32 Bit)",
            a = r.name,
            b = r.breite
        ));
    }
    let algo_breite = algorithmus_breite(&algorithmus);
    if algo_breite > r.breite {
        bail!(tr!(
            "Prüfsumme „{a}“: Algorithmus liefert {b} Bit, das Feld ist aber nur {c} Bit breit",
            a = r.name,
            b = algo_breite,
            c = r.breite
        ));
    }
    Ok(pruefsumme::Profil { name: r.name, bereiche: r.bereiche, algorithmus, summe_bei: r.summe_bei, breite: r.breite, big_endian: r.big_endian })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Datei {
    plugin: Kopf,
    #[serde(default)]
    funktion: Vec<Funktion>,
    #[serde(default)]
    decoder: Vec<DecoderRoh>,
    #[serde(default)]
    importer: Vec<Importer>,
    /// Prüfsummen-Profile: reine Daten (Bereiche + Algorithmus), kein
    /// Fahrzeugzugriff — siehe `src/pruefsumme.rs`.
    #[serde(default)]
    pruefsumme: Vec<PruefsummeRoh>,
    /// Nur, um eine verständliche Ablehnung zu geben
    #[serde(default)]
    codierer: Option<toml::Value>,
    #[serde(default)]
    flasher: Option<toml::Value>,
}

/// Ein geladenes, geprüftes Plugin.
#[derive(Debug, Clone)]
pub struct Plugin {
    pub ordner: PathBuf,
    pub kopf: Kopf,
    pub funktionen: Vec<Funktion>,
    pub decoder: Vec<Decoder>,
    pub importer: Vec<Importer>,
    pub pruefsummen: Vec<pruefsumme::Profil>,
}

/// Ordner, in dem die Plugins liegen.
pub fn ordner() -> PathBuf {
    std::env::var_os("VAG_PLUGINS").map(PathBuf::from).unwrap_or_else(|| crate::history::data_dir().join("plugins"))
}

/// Pfad im Plugin-Ordner — nur relative Pfade ohne `..`.
fn innen(ordner: &Path, rel: &str) -> Result<PathBuf> {
    let p = Path::new(rel);
    if rel.trim().is_empty() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
        bail!(tr!("Pfad „{a}“ ist nicht erlaubt — nur Dateien im Plugin-Ordner", a = rel));
    }
    let voll = ordner.join(p);
    if !voll.is_file() {
        bail!(tr!("Datei „{a}“ fehlt im Plugin", a = rel));
    }
    // das tatsächliche Ziel prüfen: ein symbolischer Link darf nicht aus dem
    // Plugin-Ordner hinausführen
    let echt = voll.canonicalize().with_context(|| tr!("Datei „{a}“ im Plugin nicht lesbar", a = rel))?;
    let basis = ordner.canonicalize().with_context(|| tr!("Plugin-Ordner {a} nicht lesbar", a = ordner.display()))?;
    if !echt.starts_with(&basis) {
        bail!(tr!("Datei „{a}“ zeigt (symbolischer Link) auf {b} — außerhalb des Plugin-Ordners, nicht erlaubt", a = rel, b = echt.display()));
    }
    Ok(echt)
}

impl Plugin {
    /// Plugin aus einem Ordner lesen und prüfen.
    pub fn laden(ordner: &Path) -> Result<Self> {
        let pfad = innen(ordner, BESCHREIBUNG)?;
        let text = std::fs::read_to_string(&pfad).with_context(|| tr!("{a} lesen", a = pfad.display()))?;
        let d: Datei = toml::from_str(&text).with_context(|| tr!("{a} ist fehlerhaft", a = pfad.display()))?;
        if d.codierer.is_some() || d.flasher.is_some() {
            bail!(tr!("Codierer- und Flasher-Plugins werden nicht unterstützt: Plugins dürfen nur lesen."));
        }
        if d.plugin.name.trim().is_empty() {
            bail!(tr!("Plugin ohne Namen"));
        }
        for x in &d.plugin.daten {
            innen(ordner, x)?;
        }
        for f in &d.funktion {
            if f.name.trim().is_empty() {
                bail!(tr!("Funktion ohne Namen"));
            }
            innen(ordner, &f.skript)?;
        }
        let mut decoder = Vec::new();
        for r in d.decoder {
            innen(ordner, &r.skript)?;
            let did = r.did.wert().ok_or_else(|| anyhow::anyhow!(tr!("Decoder: DID ungültig")))?;
            let adresse = match &r.adresse {
                None => None,
                Some(a) => Some(a.wert().ok_or_else(|| anyhow::anyhow!(tr!("Decoder: Adresse ungültig")))?),
            };
            decoder.push(Decoder { did, adresse, name: r.name, skript: r.skript });
        }
        let mut importer = d.importer;
        for i in &mut importer {
            if i.name.trim().is_empty() {
                bail!(tr!("Importer ohne Namen"));
            }
            innen(ordner, &i.skript)?;
            i.endungen = i.endungen.iter().map(|e| e.trim().trim_start_matches('.').to_lowercase()).filter(|e| !e.is_empty()).collect();
            if i.endungen.is_empty() {
                bail!(tr!("Importer „{a}“: keine Dateiendung angegeben", a = i.name));
            }
            if let Some(e) = i.endungen.iter().find(|e| EINGEBAUTE_ENDUNGEN.contains(&e.as_str())) {
                bail!(tr!("Importer „{a}“: .{b} liest das Programm selbst — bitte eine eigene Endung wählen", a = i.name, b = e));
            }
        }
        let mut pruefsummen = Vec::new();
        for r in d.pruefsumme {
            pruefsummen.push(pruefsumme_profil(r)?);
        }
        Ok(Self { ordner: ordner.to_path_buf(), kopf: d.plugin, funktionen: d.funktion, decoder, importer, pruefsummen })
    }

    /// Datenpakete des Plugins — jedes Ziel wird erneut geprüft (die Dateien
    /// können sich seit dem Laden geändert haben); ein ungültiges Ziel ist ein Fehler.
    pub fn daten_pfade(&self) -> Result<Vec<PathBuf>> {
        self.kopf.daten.iter().map(|d| innen(&self.ordner, d)).collect()
    }

    pub fn funktion(&self, name: &str) -> Option<&Funktion> {
        self.funktionen.iter().find(|f| f.name.eq_ignore_ascii_case(name))
    }

    /// Kurzbeschreibung für Listen.
    pub fn zeile(&self) -> String {
        let v = if self.kopf.version.is_empty() { String::new() } else { format!(" {}", self.kopf.version) };
        let a = if self.kopf.autor.is_empty() { String::new() } else { format!(" — {}", self.kopf.autor) };
        format!("{}{v}{a}", self.kopf.name)
    }
}

/// Alle Plugins im Ordner: geladene und fehlerhafte (Ordner, Grund).
pub fn alle() -> (Vec<Plugin>, Vec<(PathBuf, String)>) {
    alle_in(&ordner())
}

pub fn alle_in(basis: &Path) -> (Vec<Plugin>, Vec<(PathBuf, String)>) {
    let mut gut = Vec::new();
    let mut schlecht = Vec::new();
    let mut ordner: Vec<PathBuf> = std::fs::read_dir(basis).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.join(BESCHREIBUNG).is_file()).collect();
    ordner.sort();
    for o in ordner {
        match Plugin::laden(&o) {
            Ok(p) => gut.push(p),
            Err(e) => schlecht.push((o, format!("{e:#}"))),
        }
    }
    (gut, schlecht)
}

pub fn finden(name: &str) -> Result<Plugin> {
    let (gut, _) = alle();
    gut.into_iter()
        .find(|p| p.kopf.name.eq_ignore_ascii_case(name) || p.ordner.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)))
        .ok_or_else(|| anyhow::anyhow!(tr!("Plugin „{a}“ nicht gefunden (Ordner {o})", a = name, o = ordner().display())))
}

/// Eine Funktion eines Plugins ausführen (Rhai, nur lesen am Auto).
pub fn ausfuehren(p: &Plugin, funktion: &str, be: Backend, db: Arc<LabelDb>, ausgabe: impl Fn(&str) + Send + Sync + 'static, stopp: Arc<AtomicBool>) -> Result<()> {
    let f = p.funktion(funktion).ok_or_else(|| anyhow::anyhow!(tr!("Funktion „{a}“ gibt es in {b} nicht", a = funktion, b = p.kopf.name)))?;
    let code = std::fs::read_to_string(innen(&p.ordner, &f.skript)?)?;
    crate::skript::ausfuehren(be, db, &code, ausgabe, stopp)
}

/// Die Daten-Dateien eines Plugins in die Fahrzeug-Datenbank übernehmen.
/// Datenpakete ersetzen beim erneuten Übernehmen ihre alte Fassung.
pub fn daten_uebernehmen(p: &Plugin, db: &crate::db::Db) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for pfad in p.daten_pfade()? {
        let (art, text) = crate::db::import::datei(db, &pfad, "", &p.kopf.lizenz)?;
        out.push(format!("{}: {} — {text}", pfad.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), art.text()));
    }
    Ok(out)
}

/// Vorlage für ein neues Plugin anlegen (Ordner darf noch nicht existieren).
pub fn vorlage(name: &str) -> Result<PathBuf> {
    let sauber: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    if sauber.trim_matches('-').is_empty() {
        bail!(tr!("Bitte einen Namen angeben"));
    }
    let o = ordner().join(&sauber);
    if o.exists() {
        bail!(tr!("{a} gibt es schon", a = o.display()));
    }
    std::fs::create_dir_all(&o)?;
    std::fs::write(
        o.join(BESCHREIBUNG),
        format!(
            r#"# Plugin für ECUWerkbank — Beschreibung siehe README, Abschnitt „Plugins“.
[plugin]
name = "{name}"
version = "0.1"
autor = ""
beschreibung = "Beispiel: eine Funktion und ein Decoder"
# Daten, die beim Übernehmen in die Fahrzeug-Datenbank kommen (Datenpaket, DBC, CSV …):
daten = []

[[funktion]]
name = "Drehzahl"
skript = "drehzahl.rhai"
beschreibung = "Drehzahl fünfmal lesen (OBD)"

[[decoder]]
did = "0xF40C"
name = "Drehzahl (OBD über UDS)"
skript = "decoder.rhai"
"#
        ),
    )?;
    std::fs::write(o.join("drehzahl.rhai"), "// Nur lesen: dieselben Funktionen wie unter Werkzeuge → Skripte\nfor i in 0..5 {\n    print(`Drehzahl: ${obd(0x0C)} 1/min`);\n    warte(500);\n}\n")?;
    std::fs::write(
        o.join("decoder.rhai"),
        "// daten = Rohbytes der Kennung (Liste von Zahlen); Rückgabe = Text\nfn dekodieren(daten) {\n    if daten.len() < 2 { return \"\"; }\n    let u = (daten[0] * 256 + daten[1]) / 4;\n    `${u} 1/min`\n}\n",
    )?;
    Ok(o)
}

// ---------------------------------------------------------------- Importer

/// Plugin-Importer für eine Datei (nach Endung). Gibt es mehrere, gilt der
/// erste in Ordner-Reihenfolge.
pub fn importer_fuer(pfad: &Path) -> Option<(Plugin, Importer)> {
    let endung = pfad.extension()?.to_string_lossy().to_lowercase();
    alle().0.into_iter().find_map(|p| {
        let i = p.importer.iter().find(|i| i.endungen.contains(&endung))?.clone();
        Some((p, i))
    })
}

/// Endungen aller Plugin-Importer (für Dateiauswahl und Ablegen).
pub fn importer_endungen() -> Vec<String> {
    let mut v: Vec<String> = alle().0.iter().flat_map(|p| p.importer.iter().flat_map(|i| i.endungen.clone())).collect();
    v.sort();
    v.dedup();
    v
}

fn importer_engine() -> rhai::Engine {
    let mut e = rhai::Engine::new();
    e.set_max_operations(IMPORTER_SCHRITTE);
    e.set_max_call_levels(64);
    e.set_max_string_size(IMPORTER_MAX_BYTES as usize * 4);
    e.set_max_array_size(1_000_000);
    e.set_max_map_size(1_000_000);
    e.on_print(|_| {});
    e
}

/// Datei mit dem Importer eines Plugins in den Text eines Datenpakets (TOML)
/// umwandeln. Kein Zugriff aufs Auto oder aufs Dateisystem; das Ergebnis muss
/// ein gültiges Datenpaket sein (wird hier schon geprüft).
pub fn importieren(p: &Plugin, i: &Importer, pfad: &Path) -> Result<String> {
    let groesse = std::fs::metadata(pfad).with_context(|| tr!("{a} lesen", a = pfad.display()))?.len();
    if groesse > IMPORTER_MAX_BYTES {
        bail!(tr!("{a} ist zu groß für einen Plugin-Importer ({b} MB, höchstens {c} MB)", a = pfad.display(), b = groesse / 1024 / 1024, c = IMPORTER_MAX_BYTES / 1024 / 1024));
    }
    let roh = std::fs::read(pfad).with_context(|| tr!("{a} lesen", a = pfad.display()))?;
    let text = String::from_utf8_lossy(&roh).to_string();
    let code = std::fs::read_to_string(innen(&p.ordner, &i.skript)?)?;
    let e = importer_engine();
    let ast = e.compile(&code).map_err(|x| anyhow::anyhow!(tr!("Importer „{a}“ ({b}): {c}", a = i.name, b = p.kopf.name, c = x)))?;
    let r: rhai::Dynamic = e
        .call_fn(&mut rhai::Scope::new(), &ast, "umwandeln", (text,))
        .map_err(|x| anyhow::anyhow!(tr!("Importer „{a}“ ({b}): {c}", a = i.name, b = p.kopf.name, c = x)))?;
    let paket = r.into_string().map_err(|t| anyhow::anyhow!(tr!("Importer „{a}“ ({b}): umwandeln() muss Text liefern, nicht {c}", a = i.name, b = p.kopf.name, c = t)))?;
    // nur Datenpakete — keine Label-Dateien, Kataloge oder anderes
    crate::db::paket::Datenpaket::aus_text(&paket, false).with_context(|| tr!("Importer „{a}“ ({b}) lieferte kein gültiges Datenpaket", a = i.name, b = p.kopf.name))?;
    Ok(paket)
}

// ---------------------------------------------------------------- Decoder

struct Geladen {
    plugin: String,
    decoder: Decoder,
    ast: rhai::AST,
}

static DECODER: Mutex<Option<Arc<Vec<Geladen>>>> = Mutex::new(None);

fn decoder_engine() -> rhai::Engine {
    let mut e = rhai::Engine::new();
    e.set_max_operations(DECODER_SCHRITTE);
    e.set_max_call_levels(32);
    e.set_max_string_size(4096);
    e.set_max_array_size(4096);
    e.on_print(|_| {});
    e
}

fn decoder_laden() -> Arc<Vec<Geladen>> {
    let mut g = DECODER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = &*g {
        return v.clone();
    }
    let e = decoder_engine();
    let mut v = Vec::new();
    for p in alle().0 {
        for d in &p.decoder {
            let Ok(pfad) = innen(&p.ordner, &d.skript) else { continue };
            let Ok(code) = std::fs::read_to_string(pfad) else { continue };
            if let Ok(ast) = e.compile(&code) {
                v.push(Geladen { plugin: p.kopf.name.clone(), decoder: d.clone(), ast });
            }
        }
    }
    let v = Arc::new(v);
    *g = Some(v.clone());
    v
}

/// Nach Änderungen im Plugin-Ordner neu einlesen.
pub fn neu_laden() {
    *DECODER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Rohbytes einer DID mit einem Plugin-Decoder in Text umrechnen. Ein Decoder
/// mit Adresse gilt nur dort; einer ohne Adresse überall. `None` = kein Decoder
/// oder er lieferte nichts / einen Fehler.
pub fn dekodieren(did: u16, adresse: Option<u16>, daten: &[u8]) -> Option<(String, String)> {
    let alle = decoder_laden();
    let passend = alle
        .iter()
        .filter(|g| g.decoder.did == did && (g.decoder.adresse.is_none() || g.decoder.adresse == adresse))
        // einer mit passender Adresse geht vor
        .max_by_key(|g| g.decoder.adresse.is_some())?;
    let e = decoder_engine();
    let arr: rhai::Array = daten.iter().map(|&b| rhai::Dynamic::from(i64::from(b))).collect();
    let mut scope = rhai::Scope::new();
    let r: rhai::Dynamic = e.call_fn(&mut scope, &passend.ast, "dekodieren", (arr,)).ok()?;
    let text = r.to_string();
    let name = if passend.decoder.name.is_empty() { passend.plugin.clone() } else { passend.decoder.name.clone() };
    (!text.trim().is_empty() && !r.is_unit()).then_some((name, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ordner_mit(name: &str, toml: &str, dateien: &[(&str, &str)]) -> (PathBuf, PathBuf) {
        let basis = std::env::temp_dir().join(format!("ecuwb-plugins-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&basis);
        let o = basis.join(name);
        std::fs::create_dir_all(&o).unwrap();
        std::fs::write(o.join(BESCHREIBUNG), toml).unwrap();
        for (n, t) in dateien {
            std::fs::write(o.join(n), t).unwrap();
        }
        (basis, o)
    }

    #[test]
    fn laden_und_pruefen() {
        let (basis, _) = ordner_mit(
            "gut",
            "[plugin]\nname = \"Gut\"\nversion = \"1\"\n\n[[funktion]]\nname = \"Test\"\nskript = \"t.rhai\"\n\n[[decoder]]\ndid = \"0x2203\"\nadresse = \"01\"\nskript = \"d.rhai\"\n",
            &[("t.rhai", "print(\"hallo\");"), ("d.rhai", "fn dekodieren(d) { `${d.len()} Byte` }")],
        );
        let (gut, schlecht) = alle_in(&basis);
        assert!(schlecht.is_empty(), "{schlecht:?}");
        assert_eq!(gut[0].kopf.name, "Gut");
        assert_eq!(gut[0].decoder[0].did, 0x2203);
        assert_eq!(gut[0].decoder[0].adresse, Some(1));
        let _ = std::fs::remove_dir_all(basis);
    }

    #[test]
    fn verboten_wird_abgelehnt() {
        for (name, toml, grund) in [
            ("flash", "[plugin]\nname = \"F\"\n[flasher]\nx = 1\n", "nur lesen"),
            ("pfad", "[plugin]\nname = \"P\"\n[[funktion]]\nname = \"x\"\nskript = \"../../etc/passwd\"\n", "nicht erlaubt"),
            ("abs", "[plugin]\nname = \"A\"\ndaten = [\"/etc/passwd\"]\n", "nicht erlaubt"),
            ("fehlt", "[plugin]\nname = \"B\"\n[[funktion]]\nname = \"x\"\nskript = \"gibtsnicht.rhai\"\n", "fehlt"),
            ("unbekannt", "[plugin]\nname = \"U\"\nschreiben = true\n", "fehlerhaft"),
        ] {
            let (basis, _) = ordner_mit(name, toml, &[]);
            let (gut, schlecht) = alle_in(&basis);
            assert!(gut.is_empty(), "{name}");
            assert!(schlecht[0].1.contains(grund), "{name}: {}", schlecht[0].1);
            let _ = std::fs::remove_dir_all(basis);
        }
    }

    #[cfg(unix)]
    #[test]
    fn symbolischer_link_nach_draussen_wird_abgelehnt() {
        let (basis, o) = ordner_mit("link", "[plugin]\nname = \"L\"\ndaten = [\"d.toml\"]\n[[funktion]]\nname = \"x\"\nskript = \"x.rhai\"\n", &[("x.rhai", "print(1);")]);
        let draussen = basis.with_extension("draussen.toml");
        std::fs::write(&draussen, "geheim = 1\n").unwrap();
        std::os::unix::fs::symlink(&draussen, o.join("d.toml")).unwrap();
        let (gut, schlecht) = alle_in(&basis);
        assert!(gut.is_empty());
        assert!(schlecht[0].1.contains("außerhalb des Plugin-Ordners"), "{}", schlecht[0].1);
        // Link innerhalb des Plugins ist in Ordnung
        std::fs::remove_file(o.join("d.toml")).unwrap();
        std::fs::write(o.join("echt.toml"), "x = 1\n").unwrap();
        std::os::unix::fs::symlink(o.join("echt.toml"), o.join("d.toml")).unwrap();
        assert_eq!(alle_in(&basis).0.len(), 1);
        // auch die Beschreibung selbst
        std::fs::remove_file(o.join(BESCHREIBUNG)).unwrap();
        std::fs::write(&draussen, "[plugin]\nname = \"D\"\n").unwrap();
        std::os::unix::fs::symlink(&draussen, o.join(BESCHREIBUNG)).unwrap();
        assert!(alle_in(&basis).1[0].1.contains("außerhalb"));
        let _ = std::fs::remove_file(draussen);
        let _ = std::fs::remove_dir_all(basis);
    }

    #[test]
    fn funktion_laeuft_nur_lesend() {
        let (basis, o) = ordner_mit(
            "lauf",
            "[plugin]\nname = \"Lauf\"\n[[funktion]]\nname = \"VIN\"\nskript = \"v.rhai\"\n[[funktion]]\nname = \"Schreiben\"\nskript = \"s.rhai\"\n",
            &[("v.rhai", "print(obd_vin());"), ("s.rhai", "uds_schreiben(0x714, 0x0600, [1]);")],
        );
        let p = Plugin::laden(&o).unwrap();
        let zeilen = Arc::new(Mutex::new(Vec::new()));
        let z2 = zeilen.clone();
        ausfuehren(&p, "vin", Backend::Demo, Arc::default(), move |s| z2.lock().unwrap().push(s.to_string()), Arc::default()).unwrap();
        assert!(zeilen.lock().unwrap()[0].starts_with("WVW"));
        assert!(ausfuehren(&p, "Schreiben", Backend::Demo, Arc::default(), |_| {}, Arc::default()).is_err(), "keine Schreibfunktion");
        assert!(ausfuehren(&p, "gibtsnicht", Backend::Demo, Arc::default(), |_| {}, Arc::default()).is_err());
        let _ = std::fs::remove_dir_all(basis);
    }

    #[test]
    fn decoder_rechnet_und_ist_begrenzt() {
        let e = decoder_engine();
        let ast = e.compile("fn dekodieren(d) { (d[0] * 256 + d[1]) / 4 }").unwrap();
        let r: rhai::Dynamic = e.call_fn(&mut rhai::Scope::new(), &ast, "dekodieren", (vec![rhai::Dynamic::from(0x1Fi64), rhai::Dynamic::from(0x40i64)],)).unwrap();
        assert_eq!(r.as_int().unwrap(), 2000);
        let ast = e.compile("fn dekodieren(d) { loop { } }").unwrap();
        assert!(e.call_fn::<rhai::Dynamic>(&mut rhai::Scope::new(), &ast, "dekodieren", (rhai::Array::new(),)).is_err(), "Endlosschleife wird abgebrochen");
        // ohne Busfunktionen
        let ast = e.compile("fn dekodieren(d) { obd(0x0C) }").unwrap();
        assert!(e.call_fn::<rhai::Dynamic>(&mut rhai::Scope::new(), &ast, "dekodieren", (rhai::Array::new(),)).is_err());
    }

    const IMPORT_SKRIPT: &str = r#"
// Format: je Zeile "Code;Text"  →  Datenpaket mit Fehlertexten
fn umwandeln(text) {
    let aus = "[quelle]\nname = \"Werkstatt-Tabelle\"\nlizenz = \"CC0-1.0\"\n";
    for zeile in text.split("\n") {
        let teile = zeile.split(";");
        if teile.len() == 2 {
            let code = teile[0];
            code.trim();
            let t = teile[1];
            t.trim();
            aus += "\n[[fehler]]\ncode = \"" + code + "\"\ntext = \"" + t + "\"\n";
        }
    }
    aus
}
"#;

    #[test]
    fn importer_wandelt_eigenes_format_um() {
        let (basis, o) = ordner_mit(
            "imp",
            "[plugin]\nname = \"Imp\"\n[[importer]]\nname = \"Tabelle\"\nendungen = [\".WTAB\"]\nskript = \"i.rhai\"\n",
            &[("i.rhai", IMPORT_SKRIPT)],
        );
        let p = Plugin::laden(&o).unwrap();
        assert_eq!(p.importer[0].endungen, ["wtab"], "ohne Punkt, klein");
        let datei = basis.join("liste.wtab");
        std::fs::write(&datei, "P0300;Zündaussetzer erkannt\nP0171;Gemisch zu mager\n").unwrap();
        let paket = importieren(&p, &p.importer[0], &datei).unwrap();
        assert!(paket.contains("P0300") && paket.contains("Gemisch zu mager"), "{paket}");
        // übernimmt wie ein normales Datenpaket
        let db = crate::db::Db::im_speicher().unwrap();
        let pk = crate::db::paket::Datenpaket::aus_text(&paket, false).unwrap();
        db.paket_importieren(&pk, crate::db::QuellArt::User).unwrap();
        let _ = std::fs::remove_dir_all(basis);
    }

    #[test]
    fn importer_ist_begrenzt() {
        // eingebaute Endung: abgelehnt
        let (basis, _) = ordner_mit("impdbc", "[plugin]\nname = \"D\"\n[[importer]]\nname = \"X\"\nendungen = [\"dbc\"]\nskript = \"i.rhai\"\n", &[("i.rhai", IMPORT_SKRIPT)]);
        assert!(alle_in(&basis).1[0].1.contains("liest das Programm selbst"));
        let _ = std::fs::remove_dir_all(basis);
        // ohne Endung: abgelehnt
        let (basis, _) = ordner_mit("impleer", "[plugin]\nname = \"L\"\n[[importer]]\nname = \"X\"\nendungen = []\nskript = \"i.rhai\"\n", &[("i.rhai", IMPORT_SKRIPT)]);
        assert!(alle_in(&basis).1[0].1.contains("keine Dateiendung"));
        let _ = std::fs::remove_dir_all(basis);
        // Endlosschleife, falsches Ergebnis, kein Dateizugriff, keine Busfunktionen
        for (skript, grund) in [
            ("fn umwandeln(t) { loop { } }", "Imp2"),
            ("fn umwandeln(t) { 42 }", "Text liefern"),
            ("fn umwandeln(t) { \"kein toml [\" }", "kein gültiges Datenpaket"),
            ("fn umwandeln(t) { \"[ecu]\" }", "kein gültiges Datenpaket"),
            ("fn umwandeln(t) { obd(0x0C) }", "Imp2"),
            ("fn umwandeln(t) { open_file(\"/etc/passwd\") }", "Imp2"),
        ] {
            let (basis, o) = ordner_mit("imp2", "[plugin]\nname = \"Imp2\"\n[[importer]]\nname = \"T\"\nendungen = [\"wtab\"]\nskript = \"i.rhai\"\n", &[("i.rhai", skript)]);
            let p = Plugin::laden(&o).unwrap();
            let datei = basis.join("x.wtab");
            std::fs::write(&datei, "a;b\n").unwrap();
            let e = format!("{:#}", importieren(&p, &p.importer[0], &datei).unwrap_err());
            assert!(e.contains(grund), "{skript}: {e}");
            let _ = std::fs::remove_dir_all(basis);
        }
    }

    #[test]
    fn plugin_mit_pruefsumme_profil_laedt() {
        let (basis, o) = ordner_mit(
            "pruef",
            r#"[plugin]
name = "Pruef"

[[pruefsumme]]
name = "beispiel"
bereiche = [[0, 100], [200, 300]]
summe_bei = 300
breite = 16
big_endian = true
[pruefsumme.algorithmus]
typ = "crc16"
poly = 0x1021
init = 0xFFFF
refin = false
refout = false
xorout = 0x0000
"#,
            &[],
        );
        let p = Plugin::laden(&o).unwrap();
        assert_eq!(p.pruefsummen.len(), 1);
        let profil = &p.pruefsummen[0];
        assert_eq!(profil.name, "beispiel");
        assert_eq!(profil.bereiche, vec![(0, 100), (200, 300)]);
        assert_eq!(profil.summe_bei, 300);
        assert_eq!(profil.breite, 16);
        assert!(profil.big_endian);
        match profil.algorithmus {
            crate::pruefsumme::Algorithmus::Crc16 { poly, init, refin, refout, xorout } => {
                assert_eq!(poly, 0x1021);
                assert_eq!(init, 0xFFFF);
                assert!(!refin);
                assert!(!refout);
                assert_eq!(xorout, 0x0000);
            }
            _ => panic!("falscher Algorithmus: {:?}", profil.algorithmus),
        }
        let _ = std::fs::remove_dir_all(basis);
    }

    #[test]
    fn ungueltige_feldbreite_wird_beim_laden_abgelehnt() {
        let (basis, o) = ordner_mit(
            "pruefbreite",
            r#"[plugin]
name = "PruefBreite"

[[pruefsumme]]
name = "beispiel"
bereiche = [[0, 4]]
summe_bei = 4
breite = 4
big_endian = true
[pruefsumme.algorithmus]
typ = "xor"
"#,
            &[],
        );
        let e = Plugin::laden(&o).unwrap_err();
        let text = format!("{e:#}");
        assert!(text.contains("beispiel"), "{text}");
        let _ = std::fs::remove_dir_all(basis);
    }

    #[test]
    fn breitere_algorithmus_ausgabe_als_feldbreite_wird_beim_laden_abgelehnt() {
        let (basis, o) = ordner_mit(
            "pruefzubreit",
            r#"[plugin]
name = "PruefZuBreit"

[[pruefsumme]]
name = "beispiel"
bereiche = [[0, 4]]
summe_bei = 4
breite = 16
big_endian = true
[pruefsumme.algorithmus]
typ = "crc32"
poly = 0x04C11DB7
init = 0xFFFFFFFF
refin = true
refout = true
xorout = 0xFFFFFFFF
"#,
            &[],
        );
        let e = Plugin::laden(&o).unwrap_err();
        let text = format!("{e:#}");
        assert!(text.contains("beispiel"), "{text}");
        let _ = std::fs::remove_dir_all(basis);
    }

    #[test]
    fn ungueltige_additiv_breite_wird_beim_laden_abgelehnt() {
        let (basis, o) = ordner_mit(
            "pruefadditivbreite",
            r#"[plugin]
name = "PruefAdditivBreite"

[[pruefsumme]]
name = "beispiel"
bereiche = [[0, 4]]
summe_bei = 4
breite = 8
big_endian = true
[pruefsumme.algorithmus]
typ = "additiv"
breite = 4
"#,
            &[],
        );
        let e = Plugin::laden(&o).unwrap_err();
        let text = format!("{e:#}");
        assert!(text.contains("beispiel"), "{text}");
        let _ = std::fs::remove_dir_all(basis);
    }

    #[test]
    fn sehr_grosse_feldbreite_wird_beim_laden_abgelehnt() {
        let (basis, o) = ordner_mit(
            "pruefriesig",
            r#"[plugin]
name = "PruefRiesig"

[[pruefsumme]]
name = "beispiel"
bereiche = [[0, 4]]
summe_bei = 4
breite = 80
big_endian = true
[pruefsumme.algorithmus]
typ = "xor"
"#,
            &[],
        );
        let e = Plugin::laden(&o).unwrap_err();
        let text = format!("{e:#}");
        assert!(text.contains("beispiel"), "{text}");
        let _ = std::fs::remove_dir_all(basis);
    }

    #[test]
    fn unbekannter_algorithmus_name_wird_beim_laden_abgelehnt() {
        let (basis, o) = ordner_mit(
            "pruefunbekannt",
            r#"[plugin]
name = "PruefUnbekannt"

[[pruefsumme]]
name = "beispiel"
bereiche = [[0, 100]]
summe_bei = 100
breite = 16
big_endian = true
[pruefsumme.algorithmus]
typ = "irgendwas-unbekanntes"
"#,
            &[],
        );
        let e = Plugin::laden(&o).unwrap_err();
        let text = format!("{e:#}");
        assert!(text.contains("irgendwas-unbekanntes"), "{text}");
        let _ = std::fs::remove_dir_all(basis);
    }

    #[test]
    fn vorlage_ist_gueltig() {
        let basis = std::env::temp_dir().join(format!("ecuwb-vorlage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&basis);
        std::env::set_var("VAG_PLUGINS", &basis);
        let o = vorlage("Mein Plugin").unwrap();
        let p = Plugin::laden(&o).unwrap();
        assert_eq!(p.funktionen.len(), 1);
        neu_laden();
        let (name, text) = dekodieren(0xF40C, Some(1), &[0x1F, 0x40]).expect("Decoder der Vorlage");
        assert!(name.contains("Drehzahl"));
        assert_eq!(text, "2000 1/min");
        assert!(dekodieren(0x1234, None, &[1]).is_none());
        std::env::remove_var("VAG_PLUGINS");
        neu_laden();
        let _ = std::fs::remove_dir_all(basis);
    }
}
