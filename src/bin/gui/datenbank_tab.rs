//! GUI: Werkzeuge → Fahrzeug-Datenbank. Übersicht, Quellen, Import
//! (Dateiart wird erkannt), mitgelieferte Daten, Messwert-Texte lernen, Export.

use super::*;
use ecu_werkbank::db::{self, eigen::mit_db};
use ecu_werkbank::db::inhalt::{CanBotschaft, Inhalt};
use ecu_werkbank::db::textkatalog::Suchfeld;
use ecu_werkbank::db::paket::{PaketAnpassung, PaketCodierung, PaketDid, PaketFehler, PaketFehlerart, PaketSteuergeraet, FEHLERART_PROTOKOLLE};

type Vorschau = db::import::Stapel;

/// Laufende Prüfung oder Übernahme von Dateien (eigener Thread, eigene
/// Verbindung — die gemeinsame Verbindung der Oberfläche bleibt frei).
pub(super) struct DbAuftrag {
    /// „Vorschau erstellen“, „Dateien übernehmen“
    was: String,
    /// Arbeitsstand: „Datei 1 von 2 (klartext.toml): Datei lesen“
    stand: std::sync::Arc<std::sync::Mutex<String>>,
    start: std::time::Instant,
    pub(super) rx: mpsc::Receiver<Box<dyn FnOnce(&mut App) + Send>>,
}

impl DbAuftrag {
    /// Arbeit in einem eigenen Thread starten; `arbeit` bekommt eine Funktion zum Melden des Stands.
    fn starten(was: String, arbeit: impl FnOnce(&dyn Fn(String)) -> Box<dyn FnOnce(&mut App) + Send> + Send + 'static) -> Self {
        let stand = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let (tx, rx) = mpsc::channel();
        let s2 = stand.clone();
        std::thread::Builder::new()
            .name("datenbank-import".into())
            .stack_size(crate::hintergrund::STAPEL)
            .spawn(move || {
                let melden = move |t: String| *s2.lock().unwrap_or_else(|e| e.into_inner()) = t;
                let e = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| arbeit(&melden))).unwrap_or_else(|_| {
                    Box::new(|app: &mut App| app.status = tr!("Interner Fehler beim Datenbank-Import."))
                });
                let _ = tx.send(e);
            })
            .expect("Thread starten");
        Self { was, stand, start: std::time::Instant::now(), rx }
    }
}

/// Was nach der Prüfung „Datenbestand seit der Vorschau unverändert?“ geschieht.
#[derive(Debug, PartialEq)]
enum Standpruefung {
    /// unverändert: übernehmen
    Weiter,
    /// geändert: nichts übernehmen, Vorschau neu erstellen
    NeuVergleichen,
    /// Prüfung gescheitert: nichts übernehmen, Fehler melden
    Fehler(String),
}

fn nach_standpruefung(r: anyhow::Result<bool>) -> Standpruefung {
    match r {
        Ok(true) => Standpruefung::Weiter,
        Ok(false) => Standpruefung::NeuVergleichen,
        Err(e) => Standpruefung::Fehler(tr!("✗ Datenbestand nicht prüfbar — nichts übernommen: {e}", e = format!("{e:#}"))),
    }
}

/// Stand einer Datei im Auftrag: „Datei 1 von 2 (a.toml): Datei lesen“.
fn stand_text(nr: usize, von: usize, p: &std::path::Path, schritt: db::import::Schritt) -> String {
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    tr!("Datei {n} von {m} ({d}): {s}", n = nr, m = von, d = name, s = schritt.text())
}

/// Eigene Verbindung zur Datenbank des Datenordners für einen Auftrag (nicht
/// die gemeinsame der Oberfläche). WAL: Lesen der Oberfläche geht weiter,
/// während hier geschrieben wird; ein gleichzeitiger Schreiber wartet.
fn eigene_verbindung() -> anyhow::Result<db::Db> {
    let d = db::Db::oeffnen(&db::standard_pfad())?;
    d.busy_timeout(std::time::Duration::from_secs(60))?;
    Ok(d)
}

/// Was gerade bearbeitet wird.
enum Bearbeitung {
    Sg { id: i64, s: PaketSteuergeraet, adresse: String, tx: String, rx: String, kennung: String, loeschen: bool },
    /// Eigene Texte eines Bereichs (fehler, messwert, codier, kennung, wert): (Schlüssel, Text), Stand beim Öffnen
    Eigene { bereich: &'static str, liste: Vec<(String, String)>, vorher: Vec<String> },
    Fehler { quelle: i64, liste: Vec<PaketFehler> },
    Fehlerarten { quelle: i64, liste: Vec<PaketFehlerart> },
    Can(CanBotschaft),
}

pub(super) struct DatenbankSeite {
    hersteller: String,
    lizenz: String,
    export_name: String,
    export_lizenz: String,
    entfernen: Option<i64>,
    blockmap: Option<PathBuf>,
    adresse: String,
    gelernt: Option<ecu_werkbank::wertetexte::Gelernt>,
    pub(super) meldungen: Vec<String>,
    /// Vorschau vor dem Übernehmen
    pub(super) vorschau: Option<Vorschau>,
    /// gewählte Quelle zum Ansehen/Bearbeiten und ihr Inhalt
    quelle: Option<i64>,
    inhalt: Option<Inhalt>,
    /// weitere ZIP-Sicherungen aus „Datei importieren…“, nacheinander nach dem Schließen der Ansicht
    pub(super) zip_warteschlange: Vec<PathBuf>,
    /// Ergebnisse der geöffneten Sicherung(en): (gelungen?, Text) je Übernahme oder Lesefehler —
    /// bleiben stehen, bis eine andere Sicherung gewählt oder die Liste ausgeblendet wird
    pub(super) zip_meldungen: Vec<(bool, String)>,
    /// zur gerade gewählten Sicherung rollen (die Seite ist lang)
    zip_hinrollen: bool,
    filter: String,
    bearbeitung: Option<Bearbeitung>,
    teil_suche: String,
    teil_adresse: String,
    teil_ergebnis: Vec<String>,
    /// Motorkennung für die Labelzuordnung (optional)
    teil_motor: String,
    /// Labelzuordnung zur nachgeschlagenen Teilenummer und Adresse
    teil_zuordnung: Option<db::labelwahl::Labelzuordnung>,
    /// Textkatalog-Zuordnung (ASAM) je Referenz — Teilenummer und Adresse, wie sie
    /// beim letzten Nachschlagen tatsächlich verwendet wurden (Review-Fund: NICHT
    /// aus `teil_suche`/`teil_adresse` live ableiten, die können der Nutzer schon
    /// weitergeändert haben, bevor er „Bestätigen“ klickt — siehe Vorbild
    /// `Labelzuordnung`, die ebenfalls `z.teil`/`z.adressen` statt der Live-Felder
    /// verwendet). `None`, solange nicht mit Adresse nachgeschlagen wurde.
    teil_asam: Option<(String, u16, Vec<(db::diagnosedaten::AsamZuordnung, db::asam_katalog::AsamZuordnungsErgebnis)>)>,
    fehler_suche: String,
    fehler_ergebnis: Vec<String>,
    katalog_suche: String,
    katalog_feld: Suchfeld,
    katalog_ergebnis: Vec<String>,
    /// Anzahl eigener Texte je Bereich (zwischengespeichert)
    eigene_anzahl: Option<Vec<usize>>,
    /// laufende Prüfung/Übernahme von Dateien
    pub(super) auftrag: Option<DbAuftrag>,
    /// Zählungen und Quellen für die Übersicht (nicht je Bild neu zählen).
    /// Die letzte Komponente ist die live gezählte Zeilenzahl externer
    /// Kataloge (Quelle-Id → Zahl oder Fehlertext) — ebenfalls nur bei jedem
    /// Neuzählen neu ermittelt, nicht bei jedem Bild, sonst öffnet jede
    /// Mausbewegung über dem Fenster erneut die (womöglich riesige) externe
    /// Datei und zählt sie komplett neu.
    uebersicht: Option<(std::time::Instant, Vec<(&'static str, u64)>, Vec<db::Quelle>, Option<(String, String)>, HashMap<i64, Result<u64, String>>)>,
    /// per Dateiauswahl gewählter externer Katalog, noch nicht bestätigt (Name editierbar)
    katalog_pfad_vorschlag: Option<PathBuf>,
    katalog_name_vorschlag: String,
    /// Suche im externen Diagnosekatalog (Task 5): gewählte Quelle (eigene
    /// Auswahl, nicht `quelle` oben — die ist für die allgemeine
    /// Inhaltsansicht) und die vier Filterfelder plus Freitext.
    katalog_ext_quelle: Option<i64>,
    katalog_ext_freitext: String,
    katalog_ext_datei: String,
    katalog_ext_kennung: String,
    katalog_ext_abschnitt: String,
    /// "" = alle
    katalog_ext_status: String,
    /// Ergebnis der letzten Suche/Seite (Keyset-Paginierung, siehe „weiter“); None = noch nicht gesucht
    katalog_ext_ergebnis: Option<Result<KatalogSuchergebnis, String>>,
    /// laufende Suche im Hintergrund (ein Durchlauf der Datei kann Sekunden dauern)
    katalog_such_job: Option<mpsc::Receiver<Result<KatalogSuchergebnis, String>>>,
    /// Detailansicht des angeklickten Exports: Kopfdaten und eine Seite Zeilen
    katalog_ext_details: Option<Result<KatalogAnsicht, String>>,
    /// Detailansicht wird im Hintergrund geladen
    katalog_ansicht_job: Option<mpsc::Receiver<Result<KatalogAnsicht, String>>>,
    /// Addendum: Originaltext eines Exports (`original_txt`), erst nach Klick auf
    /// „Quelltext anzeigen" geladen (kann mehrere MB groß sein).
    katalog_original_txt: Option<Result<KatalogGrosstext, String>>,
    katalog_original_txt_job: Option<mpsc::Receiver<Result<KatalogGrosstext, String>>>,
    /// Addendum: Referenzdokumente (`quellendokument`) — gewähltes Dokument und sein
    /// Inhalt, ebenfalls erst nach Klick geladen.
    katalog_doc_gewaehlt: String,
    katalog_doc_text: Option<Result<KatalogGrosstext, String>>,
    katalog_doc_job: Option<mpsc::Receiver<Result<KatalogGrosstext, String>>>,
    /// Addendum: UDS-Belege (`uds_beleg`) nach DID, gruppiert nach Kontext —
    /// `uds_beleg` ist eine kleine Tabelle (9 Zeilen real geprüft), daher synchron.
    katalog_uds_did: String,
    katalog_uds_ergebnis: Option<Result<Vec<(String, Vec<db::katalog_extern::UdsBeleg>)>, String>>,
}

impl Default for DatenbankSeite {
    fn default() -> Self {
        Self {
            hersteller: "Volkswagen".into(),
            lizenz: String::new(),
            export_name: tr!("Eigene Fahrzeugdaten"),
            export_lizenz: "CC0-1.0".into(),
            entfernen: None,
            blockmap: None,
            adresse: "20".into(),
            gelernt: None,
            meldungen: Vec::new(),
            vorschau: None,
            quelle: None,
            inhalt: None,
            zip_warteschlange: Vec::new(),
            zip_meldungen: Vec::new(),
            zip_hinrollen: false,
            filter: String::new(),
            bearbeitung: None,
            teil_suche: String::new(),
            teil_adresse: String::new(),
            teil_ergebnis: Vec::new(),
            teil_motor: String::new(),
            teil_zuordnung: None,
            teil_asam: None,
            fehler_suche: String::new(),
            fehler_ergebnis: Vec::new(),
            katalog_suche: String::new(),
            katalog_feld: Suchfeld::Alles,
            katalog_ergebnis: Vec::new(),
            eigene_anzahl: None,
            auftrag: None,
            uebersicht: None,
            katalog_pfad_vorschlag: None,
            katalog_name_vorschlag: String::new(),
            katalog_ext_quelle: None,
            katalog_ext_freitext: String::new(),
            katalog_ext_datei: String::new(),
            katalog_ext_kennung: String::new(),
            katalog_ext_abschnitt: String::new(),
            katalog_ext_status: String::new(),
            katalog_ext_ergebnis: None,
            katalog_such_job: None,
            katalog_ext_details: None,
            katalog_ansicht_job: None,
            katalog_original_txt: None,
            katalog_original_txt_job: None,
            katalog_doc_gewaehlt: String::new(),
            katalog_doc_text: None,
            katalog_doc_job: None,
            katalog_uds_did: String::new(),
            katalog_uds_ergebnis: None,
        }
    }
}

/// Treffer je Suche im externen Katalog
const KATALOG_TREFFER: u32 = 300;
/// Zeilen je Seite der Detailansicht eines Katalog-Exports
const KATALOG_SEITE: u32 = 200;

/// Was eine Suche im externen Katalog gefunden hat.
enum KatalogTreffer {
    Zeilen(Vec<db::katalog_extern::KatalogZeile>),
    /// Status „Inhalt offen“: diese Abschnitte haben keine Zeilen, gelistet werden sie selbst
    Offen(Vec<db::katalog_extern::OffenerAbschnitt>),
}

struct KatalogSuchergebnis {
    /// Filter dieser Suche — „weiter“ blättert damit, auch wenn die Eingabefelder inzwischen anders sind
    filter: db::katalog_extern::KatalogFilter,
    treffer: KatalogTreffer,
    /// Seite nach „weiter“, nicht der Anfang der Suche
    folgeseite: bool,
}

impl KatalogSuchergebnis {
    fn anzahl(&self) -> usize {
        match &self.treffer {
            KatalogTreffer::Zeilen(v) => v.len(),
            KatalogTreffer::Offen(v) => v.len(),
        }
    }

    /// Startpunkt der nächsten Seite; None, wenn diese nicht voll war.
    fn weiter_ab(&self) -> Option<i64> {
        if self.anzahl() < KATALOG_TREFFER as usize {
            return None;
        }
        match &self.treffer {
            KatalogTreffer::Zeilen(v) => v.last().map(|z| z.id),
            KatalogTreffer::Offen(v) => v.last().map(|o| o.id),
        }
    }
}

/// Wo die Detailansicht eines Exports einsteigt.
#[derive(Clone, Copy)]
enum KatalogEinstieg {
    Seite(u64),
    /// Seite, auf der diese Zeile (`zeile.id`) steht
    Zeile(i64),
}

/// Detailansicht eines Katalog-Exports: Kopfdaten und **eine** Seite Zeilen mit
/// ihren aufgelösten Hinweisen — einzelne Exporte haben über 200 000 Zeilen.
struct KatalogAnsicht {
    export_id: i64,
    /// angeklickte Zeile (wird hervorgehoben)
    zeile: Option<i64>,
    /// beim ersten Bild zur angeklickten Zeile rollen
    hinrollen: bool,
    details: db::katalog_extern::KatalogExportDetails,
    /// Seitennummer ab 0
    seite: u64,
    zeilen: Vec<db::katalog_extern::KatalogSeitenzeile>,
}

/// Großer Text (Originaltext eines Exports oder Referenzdokument), der
/// mehrere MB groß sein kann (siehe `original_txt_lesen`/`quellendokument_lesen`) —
/// mit den Zeilen-Grenzen (Byte-Bereiche, `\r` am Zeilenende ausgenommen),
/// einmalig beim Laden berechnet statt bei jedem Bild neu (Review-Fund N1).
/// Damit kann `katalog_text_zeilen` mit `ScrollArea::show_rows` nur die
/// sichtbaren Zeilen zeichnen, statt den ganzen Text in ein einziges
/// `TextEdit` zu geben (kostete bei ~13 MB entpacktem Text mehrere Sekunden
/// fürs erste Bild und mehrere Hundert MB RAM für die Text-Form).
struct KatalogGrosstext {
    /// Dateiname (`original_txt.datei`) bzw. Dokumentname (`quellendokument.name`)
    name: String,
    text: String,
    zeilen: Vec<std::ops::Range<usize>>,
}

impl KatalogGrosstext {
    /// Zeilen-Grenzen wie `str::lines()` (ein `\r` direkt vor `\n` gehört nicht
    /// zur Zeile, eine letzte leere Zeile nach einem abschließenden `\n`
    /// entfällt) — nur eben als Byte-Bereiche in `text`, ohne zu kopieren.
    fn neu(name: String, text: String) -> Self {
        let bytes = text.as_bytes();
        let mut zeilen = Vec::new();
        let mut start = 0usize;
        for i in 0..bytes.len() {
            if bytes[i] == b'\n' {
                let ende = if i > start && bytes[i - 1] == b'\r' { i - 1 } else { i };
                zeilen.push(start..ende);
                start = i + 1;
            }
        }
        if start < bytes.len() {
            zeilen.push(start..bytes.len());
        }
        Self { name, text, zeilen }
    }

    fn zeile(&self, i: usize) -> &str {
        &self.text[self.zeilen[i].clone()]
    }
}

/// Einen `KatalogGrosstext` zeilenweise zeichnen, aber nur die gerade
/// sichtbaren Zeilen (Review-Fund N1) — Render- und Speicherkosten bleiben
/// damit proportional zum sichtbaren Ausschnitt, nicht zur Gesamtgröße.
/// `id_source` muss je Aufrufstelle eindeutig sein (wie bei `ScrollArea` sonst auch).
fn katalog_text_zeilen(ui: &mut egui::Ui, id_source: impl std::hash::Hash, text: &KatalogGrosstext) {
    let zeilenhoehe = ui.text_style_height(&egui::TextStyle::Monospace);
    egui::ScrollArea::vertical().id_source(id_source).max_height(180.0).show_rows(ui, zeilenhoehe, text.zeilen.len(), |ui, bereich| {
        for i in bereich {
            ui.add(egui::Label::new(egui::RichText::new(text.zeile(i)).monospace()).selectable(true));
        }
    });
}

/// Ergebnis der Prüfung einer Dateiauswahl auf ECUWerkbank-Sicherungs-ZIPs.
#[derive(Debug, PartialEq)]
enum ZipAuswahl {
    /// keine der Dateien ist eine ZIP-Datei: normaler Import
    KeineZip,
    /// nur ZIP-Dateien (Reihenfolge der Auswahl bleibt erhalten)
    NurZip(Vec<PathBuf>),
    /// ZIPs zusammen mit anderen Dateien: wird abgelehnt, nicht aufgeteilt
    Gemischt,
}

/// Erkennt, ob eine Dateiauswahl ZIP-Sicherungen enthält (Endung ohne Rücksicht auf Groß-/Kleinschreibung).
fn zip_auswahl_art(dateien: &[PathBuf]) -> ZipAuswahl {
    let ist_zip = |p: &PathBuf| p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    let zips: Vec<PathBuf> = dateien.iter().filter(|p| ist_zip(p)).cloned().collect();
    if zips.is_empty() {
        ZipAuswahl::KeineZip
    } else if zips.len() == dateien.len() {
        ZipAuswahl::NurZip(zips)
    } else {
        ZipAuswahl::Gemischt
    }
}

impl App {
    /// Dateien prüfen: Vorschau in einer leeren Datenbank im Speicher (eigene Daten bleiben unberührt).
    /// Läuft in einem eigenen Thread; die lange Prüfung braucht die eigene
    /// Datenbank gar nicht, nur der kurze Abgleich (welche Quelle ersetzt würde)
    /// liest sie über eine eigene Verbindung.
    pub(super) fn db_dateien_importieren(&mut self, dateien: Vec<PathBuf>) {
        if dateien.is_empty() {
            return;
        }
        match zip_auswahl_art(&dateien) {
            ZipAuswahl::Gemischt => {
                self.status = tr!("ZIP-Sicherungen bitte einzeln auswählen, nicht zusammen mit anderen Dateien.");
                return;
            }
            ZipAuswahl::NurZip(mut zips) => {
                self.tab = Tab::Datenbank;
                // `sicherung_ansehen` tut nichts, solange eine Sicherung gelesen wird: dann
                // die ganze Auswahl abweisen, statt die erste ZIP stillschweigend zu verlieren
                if self.ds_inhalt_job.is_some() {
                    self.status = tr!("Bitte warten, bis die aktuelle Sicherung gelesen ist, und dann erneut auswählen.");
                    return;
                }
                let erstes = zips.remove(0);
                self.dbs.zip_warteschlange = zips;
                self.dbs.zip_meldungen.clear();
                self.dbs.zip_hinrollen = true;
                self.sicherung_ansehen(erstes);
                return;
            }
            ZipAuswahl::KeineZip => {}
        }
        self.tab = Tab::Datenbank;
        if let Some(a) = &self.dbs.auftrag {
            self.status = tr!("„{a}“ läuft noch — bitte warten.", a = a.was);
            return;
        }
        let (h, l) = (self.dbs.hersteller.clone(), self.dbs.lizenz.clone());
        self.status = tr!("Vorschau erstellen …");
        self.dbs.auftrag = Some(DbAuftrag::starten(tr!("Vorschau erstellen"), move |melden| {
            let n = dateien.len();
            // nur lesen; ohne Datenbank gibt es nichts zu ersetzen (leere zum Vergleich)
            let lesend = || -> anyhow::Result<db::Db> {
                let p = db::standard_pfad();
                if !p.exists() {
                    return db::Db::im_speicher();
                }
                db::Db::nur_lesen(&p).or_else(|_| eigene_verbindung())
            };
            // Prüfen, Abgleich und Vergleich je Steuergerät (in einer Kopie im Speicher)
            let r = lesend().and_then(|basis| db::import::stapel_pruefen(&basis, dateien, &h, &l, &|i, p, s| melden(stand_text(i + 1, n, p, s))));
            Box::new(move |app: &mut App| match r {
                Ok(v) => {
                    app.status = tr!("Vorschau fertig — prüfen und „Übernehmen“ drücken.");
                    app.dbs.vorschau = Some(v);
                }
                Err(e) => app.status = tr!("Vorschau nicht möglich: {e}", e = format!("{e:#}")),
            })
        }));
    }

    /// Dateien wirklich übernehmen (nach der Vorschau) — nur in der geprüften
    /// Fassung. Eigener Thread mit eigener Verbindung; jede Quelle wird in einer
    /// Transaktion ersetzt (ganz oder gar nicht).
    pub(super) fn db_dateien_uebernehmen(&mut self, stapel: Vorschau) {
        let dateien = stapel.gut();
        if dateien.is_empty() {
            return;
        }
        if let Some(a) = &self.dbs.auftrag {
            self.status = tr!("„{a}“ läuft noch — bitte warten.", a = a.was);
            return;
        }
        let (h, l) = (self.dbs.hersteller.clone(), self.dbs.lizenz.clone());
        self.status = tr!("Dateien in die Datenbank übernehmen …");
        self.dbs.auftrag = Some(DbAuftrag::starten(tr!("Dateien in die Datenbank übernehmen"), move |melden| {
            let n = dateien.len();
            let d = eigene_verbindung();
            // betroffener Datenbestand seit der Vorschau geändert: erst neu vergleichen
            if let Ok(d) = &d {
                melden(tr!("Datenbestand seit der Vorschau prüfen"));
                match nach_standpruefung(db::import::stand_unveraendert(d, &stapel)) {
                    Standpruefung::Weiter => {}
                    Standpruefung::NeuVergleichen => {
                        let alle: Vec<PathBuf> = stapel.dateien.iter().map(|(p, _)| p.clone()).collect();
                        return Box::new(move |app: &mut App| {
                            app.dbs.meldungen = vec![tr!("⚠ Die Datenbank hat sich seit der Vorschau geändert — nichts übernommen, die Vorschau wird neu erstellt.")];
                            app.db_dateien_importieren(alle);
                        });
                    }
                    Standpruefung::Fehler(t) => return Box::new(move |app: &mut App| app.dbs.meldungen = vec![t]),
                }
            }
            let zeilen: Vec<String> = match d {
                Err(e) => vec![tr!("✗ Datenbank öffnen: {e}", e = format!("{e:#}"))],
                Ok(d) => dateien
                    .iter()
                    .enumerate()
                    .map(|(i, (p, fp))| {
                        melden(stand_text(i + 1, n, p, db::import::Schritt::Uebernehmen));
                        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        match db::import::datei_wie_geprueft(&d, p, &h, &l, *fp) {
                            Ok((art, text)) => tr!("✓ {a} — {b}: {c}", a = name, b = art.text(), c = text),
                            Err(e) => tr!("✗ {a}: {e}", a = name, e = format!("{e:#}")),
                        }
                    })
                    .collect(),
            };
            Box::new(move |app: &mut App| {
                app.status = zeilen.last().cloned().unwrap_or_default();
                app.dbs.meldungen = zeilen;
                app.dbs.inhalt = None;
                app.reload_labels();
                app.tab = Tab::Datenbank;
            })
        }));
    }

    /// Je Bild: Ergebnis eines Datenbank-Auftrags abholen (auch in anderen Reitern).
    pub(super) fn datenbank_tick(&mut self, ctx: &egui::Context) {
        self.katalog_ext_tick(ctx);
        let Some(a) = &self.dbs.auftrag else { return };
        match a.rx.try_recv() {
            Ok(e) => {
                self.dbs.auftrag = None;
                e(self);
                ctx.request_repaint();
            }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(150)),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.dbs.auftrag = None;
                self.status = tr!("Datenbank-Auftrag ohne Ergebnis beendet.");
            }
        }
    }

    /// Über „Datei importieren…“ gewählte Sicherungs-ZIP: Lesestand, Quellenliste, Ergebnisse.
    fn ui_db_sicherung(&mut self, ui: &mut egui::Ui) {
        if std::mem::take(&mut self.dbs.zip_hinrollen) {
            ui.scroll_to_cursor(Some(egui::Align::Min));
        }
        self.ui_sicherung_ansicht(ui);
    }

    /// Arbeitsstand eines laufenden Auftrags (auf der Datenbank-Seite).
    fn ui_db_auftrag(&self, ui: &mut egui::Ui) {
        let Some(a) = &self.dbs.auftrag else { return };
        let stand = a.stand.lock().map(|s| s.clone()).unwrap_or_default();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                ui.strong(&a.was);
                ui.weak(tr!("seit {a} s", a = a.start.elapsed().as_secs()));
            });
            if !stand.is_empty() {
                ui.label(stand);
            }
            ui.weak(tr!("Läuft im Hintergrund — die anderen Seiten bleiben bedienbar. Die eigene Datenbank wird erst beim Übernehmen geändert, jede Quelle ganz oder gar nicht."));
        });
    }

    pub(super) fn ui_datenbank(&mut self, ui: &mut egui::Ui) {
        ui.heading(tr!("Fahrzeug-Datenbank"));
        if self.dbs.auftrag.is_some() {
            // Arbeitsstand statt der Seite: so ändert hier niemand gleichzeitig die Quellen
            self.ui_db_auftrag(ui);
            return;
        }
        if self.dbs.vorschau.is_some() {
            self.ui_db_vorschau(ui);
            self.ui_db_sicherung(ui);
            return;
        }
        ui.label(tr!("Hier liegt dein ganzes Fahrzeugwissen: eigene Labels und Texte, übernommene Datenpakete, CAN-Datenbanken. Jede Quelle mit Herkunft und Lizenz — und lässt sich als Ganzes wieder entfernen."));
        // höchstens alle 2 s neu zählen (bei Änderungen sofort, siehe dbs_zaehler_neu);
        // das gilt auch für die Zeilenzahl externer Kataloge (s. u.) — die Datei wird
        // sonst bei jedem Bild (z. B. jeder Mausbewegung) neu geöffnet und gezählt
        if self.dbs.uebersicht.as_ref().is_none_or(|(t, ..)| t.elapsed() > std::time::Duration::from_secs(2)) {
            let s = mit_db(|d| d.statistik()).unwrap_or_default();
            let q = mit_db(|d| d.quellen()).unwrap_or_default();
            let b = mit_db(|d| d.bevorzugte_quelle()).unwrap_or_default();
            let k = q
                .iter()
                .filter(|q| q.import == db::Importart::Katalog)
                .map(|q| (q.id, db::katalog_extern::zeilenzahl(std::path::Path::new(&q.herkunft)).map_err(|e| format!("{e:#}"))))
                .collect();
            self.dbs.uebersicht = Some((std::time::Instant::now(), s, q, b, k));
        }
        let (_, statistik, quellen, bevorzugt, katalog_zeilen) = self.dbs.uebersicht.clone().expect("gerade gesetzt");
        let zahl = |n: &str| statistik.iter().find(|(t, _)| *t == n).map(|(_, v)| *v).unwrap_or(0);
        ui.weak(tr!(
            "{a} Steuergeräte · {b} Fehlertexte · {c} Messwerte · {d} Codier-Einträge · {e} Anpassungen · {f} CAN-Botschaften · {g} CAN-Signale",
            a = zahl("ecu"),
            b = zahl("dtc"),
            c = zahl("measurement") + zahl("did"),
            d = zahl("coding_item"),
            e = zahl("adaptation"),
            f = zahl("can_message"),
            g = zahl("can_signal")
        ));

        // --- Quellen
        ui.add_space(6.0);
        ui.strong(tr!("Quellen"));
        let mut entfernen = None;
        let mut bevorzugen: Option<Option<db::Quelle>> = None;
        egui::Grid::new("db_quellen").striped(true).spacing([10.0, 3.0]).show(ui, |ui| {
            for h in [trn!("Art"), trn!("Name"), trn!("Lizenz"), trn!("Einträge"), trn!("übernommen"), trn!("Namen"), ""] {
                ui.strong(ecu_werkbank::i18n::t(h));
            }
            ui.end_row();
            for q in &quellen {
                if q.import == db::Importart::Katalog {
                    ui.monospace("KATALOG");
                } else {
                    ui.monospace(q.art.text());
                }
                ui.label(&q.name);
                if q.ist_teilbar() {
                    ui.label(if q.lizenz.is_empty() { "–".to_string() } else { q.lizenz.clone() });
                } else {
                    ui.weak(tr!("bleibt lokal")).on_hover_text(tr!("Ohne Lizenz oder selbst gekaufte Herstellerdaten: wird nie exportiert oder über die Schnittstelle ausgegeben."));
                }
                if q.import == db::Importart::Katalog {
                    match katalog_zeilen.get(&q.id) {
                        Some(Ok(n)) => ui.label(n.to_string()),
                        // die lokale Auflösung läuft ohne ihn weiter — der Grund steht nur hier
                        Some(Err(e)) => ui.colored_label(stufe_color(Stufe::Hinweis), tr!("⚠ nicht nutzbar")).on_hover_text(e),
                        None => ui.weak(tr!("nicht erreichbar")),
                    };
                } else {
                    ui.label(q.zeilen.to_string());
                }
                ui.weak(&q.importiert);
                // bevorzugte Quelle für Namen von Kanälen, Codier-Bits und Messwertfeldern
                let ist = bevorzugt.as_ref().is_some_and(|(a, n)| *a == q.art.text() && *n == q.name);
                let hilfe = tr!("Bevorzugte Quelle für Namen von Anpassungskanälen, Codier-Bits und Messwertfeldern, wenn Quellen sich widersprechen. Vorrang: eigene Texte, dann „Eigene Labels“, dann diese Quelle, sonst die zuletzt übernommene. Abweichende Namen bleiben am Feld sichtbar.");
                if ist {
                    if ui.small_button("⭐").on_hover_text(format!("{hilfe}\n\n{}", tr!("Klick: keine Vorgabe mehr"))).clicked() {
                        bevorzugen = Some(None);
                    }
                } else if ui.small_button("☆").on_hover_text(hilfe).clicked() {
                    bevorzugen = Some(Some(q.clone()));
                }
                if self.dbs.entfernen == Some(q.id) {
                    ui.horizontal(|ui| {
                        if ui.button(tr!("Ja, entfernen")).clicked() {
                            entfernen = Some(q.id);
                        }
                        if ui.button(tr!("Abbrechen")).clicked() {
                            self.dbs.entfernen = None;
                        }
                    });
                } else if ui.small_button("🗑").on_hover_text(tr!("Diese Quelle mit allen ihren Einträgen entfernen")).clicked() {
                    self.dbs.entfernen = Some(q.id);
                }
                ui.end_row();
            }
        });
        if quellen.is_empty() {
            ui.weak(tr!("Noch keine Quellen — unten „Mitgelieferte Daten aktualisieren“ oder eine Datei importieren."));
        }
        if let Some(q) = bevorzugen {
            self.status = match mit_db(|d| d.bevorzugte_quelle_setzen(q.as_ref())) {
                Ok(()) => match &q {
                    Some(q) => tr!("Bevorzugte Quelle für Namen: {a}", a = q.name),
                    None => tr!("Keine bevorzugte Quelle — bei verschiedenen Namen gewinnt die zuletzt übernommene."),
                },
                Err(e) => format!("{e:#}"),
            };
            self.reload_labels();
        }
        if let Some(id) = entfernen {
            self.dbs.entfernen = None;
            self.status = match mit_db(|d| d.quelle_entfernen(id)) {
                Ok(_) => tr!("Quelle entfernt."),
                Err(e) => tr!("Entfernen: {e}", e = format!("{e:#}")),
            };
            self.reload_labels();
        }

        ui.horizontal_wrapped(|ui| {
            if ui
                .button(tr!("🔗 Externen Katalog registrieren…"))
                .on_hover_text(tr!("Öffnet eine externe ECUWerkbank-Diagnosekatalog-Datei (.sqlite3) schreibgeschützt — die Daten bleiben dort, nur ein Zeiger wird gespeichert."))
                .clicked()
            {
                if let Some(p) = rfd::FileDialog::new().add_filter(tr!("Diagnosekatalog"), &["sqlite3", "sqlite", "db"]).pick_file() {
                    let name = p.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    self.dbs.katalog_name_vorschlag = name;
                    self.dbs.katalog_pfad_vorschlag = Some(p);
                }
            }
        });
        if let Some(p) = self.dbs.katalog_pfad_vorschlag.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr!("Name:"));
                ui.add(egui::TextEdit::singleline(&mut self.dbs.katalog_name_vorschlag).desired_width(220.0));
                if ui.button(tr!("Registrieren")).clicked() {
                    let name = self.dbs.katalog_name_vorschlag.clone();
                    self.status = match mit_db(|d| d.katalog_registrieren(&p, &name)) {
                        Ok(_) => tr!("Katalog registriert."),
                        Err(e) => format!("{e:#}"),
                    };
                    self.dbs.katalog_pfad_vorschlag = None;
                    self.dbs_zaehler_neu();
                }
                if ui.button(tr!("Abbrechen")).clicked() {
                    self.dbs.katalog_pfad_vorschlag = None;
                }
            });
        }

        // --- Inhalt ansehen und bearbeiten
        ui.add_space(8.0);
        ui.separator();
        self.ui_db_inhalt(ui, &quellen);

        // --- Eigene Texte (früher „Eigene Namen“ und „Eigene Fehlertexte“)
        ui.add_space(8.0);
        ui.separator();
        self.ui_db_eigene_texte(ui);

        // --- Import
        ui.add_space(8.0);
        ui.separator();
        ui.strong(tr!("Importieren"));
        ui.weak(tr!("Die Art wird erkannt: DBC, Datenpaket (TOML/JSON), Textkatalog (TOML), Label-Datei, CSV (code;text oder did;name;…), ODX/PDX. Dateien lassen sich auch einfach ins Fenster ziehen."));
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("Hersteller:"));
            ui.add(egui::TextEdit::singleline(&mut self.dbs.hersteller).desired_width(120.0)).on_hover_text(tr!("Für DBC und ODX/PDX"));
            ui.label(tr!("Lizenz:"));
            ui.add(egui::TextEdit::singleline(&mut self.dbs.lizenz).desired_width(100.0).hint_text(tr!("z. B. MIT"))).on_hover_text(tr!("Für DBC und CSV. Ohne Angabe bleiben die Daten nur bei dir."));
            if ui.button(tr!("📂 Datei importieren…")).clicked() {
                let mut endungen: Vec<String> = ["dbc", "toml", "json", "csv", "odx", "pdx", "zip"].map(String::from).to_vec();
                // eigene Formate der Plugin-Importer
                endungen.extend(ecu_werkbank::plugins::importer_endungen());
                if let Some(v) = rfd::FileDialog::new().add_filter(tr!("Fahrzeugdaten"), &endungen).pick_files() {
                    self.db_dateien_importieren(v);
                }
            }
            if ui.button(tr!("🔄 Mitgelieferte Daten aktualisieren")).on_hover_text(tr!("Normdaten und die mit ECUWerkbank gelieferten offenen Daten (z. B. VW-Adressliste) übernehmen bzw. auffrischen")).clicked() {
                let r = mit_db(|d| {
                    d.normdaten_eintragen()?;
                    d.community_uebernehmen()
                });
                self.dbs_zaehler_neu();
                self.status = match r {
                    Ok(l) => tr!("Mitgelieferte Daten aktualisiert: {a}", a = l.iter().map(|(n, e)| format!("{n} ({})", e.text())).collect::<Vec<_>>().join(", ")),
                    Err(e) => tr!("Fehler: {e}", e = format!("{e:#}")),
                };
            }
            if ui.button(tr!("🧹 Aufräumen")).on_hover_text(tr!("Anpassungskanäle ohne echten Namen („Kanal 4“) löschen — die Nummer zeigt das Programm ohnehin")).clicked() {
                self.status = match mit_db(|d| d.platzhalter_entfernen()) {
                    Ok(n) => tr!("{a} Anpassungskanäle ohne echten Namen gelöscht.", a = n),
                    Err(e) => tr!("Fehler: {e}", e = format!("{e:#}")),
                };
                self.dbs.inhalt = None;
                self.reload_labels();
            }
        });
        self.ui_db_sicherung(ui);
        // --- Nachschlagen nach Teilenummer (so findet das Programm die Namen am Auto)
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("🔎 Teilenummer:"));
            let r = ui.add(egui::TextEdit::singleline(&mut self.dbs.teil_suche).desired_width(140.0).hint_text("5K0937086"));
            ui.label(tr!("Adresse:"));
            let r2 = ui.add(egui::TextEdit::singleline(&mut self.dbs.teil_adresse).desired_width(36.0).hint_text("09")).on_hover_text(tr!("Diagnoseadresse (hex), optional. Namen von Kanälen, Codier-Bits und Messwertfeldern gelten nur bei genau gleicher Teilenummer und Adresse; ohne Adresse je Adresse getrennt."));
            ui.label(tr!("Motorkennung:"));
            let r3 = ui
                .add(egui::TextEdit::singleline(&mut self.dbs.teil_motor).desired_width(44.0).hint_text("CAXA"))
                .on_hover_text(tr!("Optional, nur für die Labelzuordnung: Dateien wie „…-CAX.clb“ gelten nur bei dieser Motorkennung; eine Bestätigung mit Motorkennung gilt nur für sie."));
            let enter = (r.lost_focus() || r2.lost_focus() || r3.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button(tr!("Nachschlagen")).clicked() || enter {
                self.teil_nachschlagen();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("Fehlercode und optionale Fehlerart:"));
            let suchfeld = ui.add(egui::TextEdit::singleline(&mut self.dbs.fehler_suche).desired_width(140.0).hint_text("B1054 13"));
            if ui.button(tr!("Fehler suchen")).clicked() || suchfeld.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let mut teile = self.dbs.fehler_suche.split_whitespace();
                let code = teile.next().unwrap_or_default();
                let art = teile.next().map(|a| u8::from_str_radix(a.trim_start_matches("0x").trim_start_matches("0X"), 16)).transpose();
                self.dbs.fehler_ergebnis = match art {
                    Ok(art) if !code.is_empty() && teile.next().is_none() => match mit_db(|d| d.fehlerreferenz(code, art)) {
                        Ok(treffer) => treffer.zeilen(),
                        Err(e) => vec![format!("{e:#}")],
                    },
                    _ => vec![tr!("Bitte einen Fehlercode und optional eine hexadezimale Fehlerart eingeben.")],
                };
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("📚 Textkatalog durchsuchen:"));
            let feld = ui.add(egui::TextEdit::singleline(&mut self.dbs.katalog_suche).desired_width(180.0).hint_text(tr!("Kennung, Datei oder Text")));
            egui::ComboBox::from_id_source("katalog_feld").width(110.0).selected_text(katalog_feld_text(self.dbs.katalog_feld)).show_ui(ui, |ui| {
                for f in [Suchfeld::Alles, Suchfeld::Kennung, Suchfeld::Datei, Suchfeld::Text] {
                    ui.selectable_value(&mut self.dbs.katalog_feld, f, katalog_feld_text(f));
                }
            });
            if ui.button(tr!("Suchen")).clicked() || feld.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let (s, f) = (self.dbs.katalog_suche.clone(), self.dbs.katalog_feld);
                self.dbs.katalog_ergebnis = match mit_db(|d| d.katalog_suchen(&s, f, 300)) {
                    Ok((t, n)) if t.is_empty() => vec![tr!("Kein Eintrag gefunden (Textkatalog: {a} Einträge insgesamt).", a = n)],
                    Ok((t, n)) => {
                        let mut z: Vec<String> = t.iter().map(|t| t.zeile()).collect();
                        if n > t.len() {
                            z.push(tr!("… {a} weitere Treffer — Suche genauer fassen.", a = n - t.len()));
                        }
                        z
                    }
                    Err(e) => vec![format!("{e:#}")],
                };
            }
        });
        if !self.dbs.katalog_ergebnis.is_empty() {
            ui.weak(tr!("Nur Referenz: Katalogtexte sind keinem Steuergerät zugeordnet."));
            egui::ScrollArea::vertical().id_source("katalog_ergebnis").max_height(200.0).show(ui, |ui| {
                for zeile in &self.dbs.katalog_ergebnis {
                    ui.add(egui::Label::new(egui::RichText::new(zeile).monospace()).wrap());
                }
            });
        }
        self.ui_db_katalog_extern(ui, &quellen);
        if !self.dbs.fehler_ergebnis.is_empty() {
            egui::ScrollArea::vertical().id_source("fehlerreferenz").max_height(160.0).show(ui, |ui| {
                for zeile in &self.dbs.fehler_ergebnis {
                    ui.monospace(zeile);
                }
            });
        }
        if !self.dbs.teil_ergebnis.is_empty() {
            egui::ScrollArea::vertical().id_source("teil_ergebnis").max_height(160.0).show(ui, |ui| {
                for z in &self.dbs.teil_ergebnis {
                    ui.monospace(z);
                }
            });
            self.ui_labelzuordnung(ui);
            self.ui_asam_katalog(ui);
        }
        for z in &self.dbs.meldungen {
            ui.monospace(z);
        }

        // --- Messwert-Texte lernen
        ui.add_space(8.0);
        ui.separator();
        ui.strong(tr!("Messwert-Texte lernen"));
        ui.weak(tr!("Aus dem Block-Export deines Werkstattprogramms (blockmap-….CSV) und den Rohwerten, die ECUWerkbank vom selben Steuergerät liest. Übernommen wird nur, was überall gleich angezeigt wurde — die Texte bleiben nur auf deinem Rechner."));
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr!("1. Block-Export wählen…")).clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv", "CSV"]).pick_file() {
                    self.dbs.blockmap = Some(p);
                    self.dbs.gelernt = None;
                }
            }
            if let Some(p) = &self.dbs.blockmap {
                ui.weak(p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
            }
        });
        if let Some(bm) = self.dbs.blockmap.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr!("2. Rohwerte:"));
                ui.label(tr!("TP-2.0-Adresse"));
                ui.add(egui::TextEdit::singleline(&mut self.dbs.adresse).desired_width(40.0));
                if ui.add_enabled(self.backend().supports_tp20(), egui::Button::new(tr!("am Auto lesen"))).on_hover_text(tr!("Liest alle Messwertblöcke dieses Steuergeräts (nur lesen, dauert etwa eine Minute)")).clicked() {
                    match parse_hex(&self.dbs.adresse).filter(|a| *a <= 0xFF) {
                        Some(a) => {
                            let be = self.backend();
                            let bm = bm.clone();
                            self.im_hintergrund(tr!("Messwertblöcke lesen"), move || {
                                let r = ecu_werkbank::kwp::blockscan(&be, a as u8, 1, 255, |_| {}).map(|v| {
                                    v.iter()
                                        .flat_map(|(b, w)| w.iter().enumerate().map(move |(i, x)| (*b, i as u8 + 1, x.formula, x.a, x.b)).collect::<Vec<_>>())
                                        .collect::<Vec<_>>()
                                });
                                Box::new(move |app: &mut App| app.dbs_lernen(&bm, r))
                            });
                        }
                        None => self.status = tr!("Adresse ungültig (hex, z. B. 20)."),
                    }
                }
                if ui.button(tr!("aus gespeicherter Lesung…")).on_hover_text(tr!("Ausgabe von „kwp-blockscan“ als Textdatei")).clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Text", &["txt"]).pick_file() {
                        let r = std::fs::read_to_string(&p).map(|t| ecu_werkbank::wertetexte::roh_aus_blockscan(&t)).map_err(anyhow::Error::from);
                        self.dbs_lernen(&bm, r);
                    }
                }
            });
        }
        if let Some(g) = &self.dbs.gelernt {
            ui.label(tr!("{a} Texte eindeutig, {b} widersprüchlich (werden nicht übernommen).", a = g.eindeutig.len(), b = g.widerspruch.len()));
            egui::ScrollArea::vertical().id_source("db_gelernt").max_height(140.0).show(ui, |ui| {
                for (k, t) in &g.eindeutig {
                    ui.monospace(format!("{k}  →  {t}"));
                }
            });
            if !g.eindeutig.is_empty() && ui.button(tr!("3. Übernehmen")).clicked() {
                let liste: Vec<(String, String)> = g.eindeutig.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                self.status = match ecu_werkbank::wertetexte::mehrere_setzen(&liste) {
                    Ok(()) => tr!("{a} Messwert-Texte übernommen.", a = liste.len()),
                    Err(e) => tr!("Fehler: {e}", e = format!("{e:#}")),
                };
                self.dbs.gelernt = None;
            }
        }

        // --- Export
        ui.add_space(8.0);
        ui.separator();
        ui.strong(tr!("Exportieren"));
        ui.weak(tr!("Alles Weitergebbare als Datenpaket — z. B. als Beitrag für andere. Daten ohne Lizenz und gekaufte Herstellerdaten bleiben draußen."));
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("Name:"));
            ui.add(egui::TextEdit::singleline(&mut self.dbs.export_name).desired_width(170.0));
            ui.label(tr!("Lizenz:"));
            ui.add(egui::TextEdit::singleline(&mut self.dbs.export_lizenz).desired_width(90.0));
            if ui.add_enabled(!self.dbs.export_lizenz.trim().is_empty(), egui::Button::new(tr!("💾 Exportieren…"))).clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter("TOML", &["toml"]).add_filter("JSON", &["json"]).set_file_name("fahrzeugdaten.toml").save_file() {
                    let (n, l) = (self.dbs.export_name.clone(), self.dbs.export_lizenz.clone());
                    self.status = match mit_db(|d| d.paket_exportieren(&n, &l)).and_then(|(paket, weg)| paket.schreiben(&p).map(|_| weg)) {
                        Ok(weg) if weg.is_empty() => tr!("Exportiert: {a}", a = p.display()),
                        Ok(weg) => tr!("Exportiert: {a} (nicht enthalten: {b})", a = p.display(), b = weg.join(", ")),
                        Err(e) => tr!("Export: {e}", e = format!("{e:#}")),
                    };
                }
            }
        });
    }

    fn dbs_lernen(&mut self, blockmap: &std::path::Path, roh: anyhow::Result<Vec<ecu_werkbank::wertetexte::Roh>>) {
        match (std::fs::read(blockmap), roh) {
            (Ok(csv), Ok(roh)) => {
                let g = ecu_werkbank::wertetexte::lernen(&roh, &ecu_werkbank::wertetexte::anzeige_aus_csv(&csv));
                self.status = tr!("{a} Texte gefunden — prüfen und übernehmen.", a = g.eindeutig.len());
                self.dbs.gelernt = Some(g);
            }
            (Err(e), _) => self.status = tr!("Block-Export lesen: {e}", e = e),
            (_, Err(e)) => self.status = tr!("Rohwerte: {e}", e = format!("{e:#}")),
        }
    }
}

fn ui_diagnosereferenz(ui: &mut egui::Ui, s: &PaketSteuergeraet) {
    if !s.diagnosereferenz.ist_leer() {
        ui.collapsing(tr!("Diagnosereferenzen ({a})", a = s.diagnosereferenz.anzahl()), |ui| {
            for zeile in s.diagnosereferenz.zeilen() {
                ui.label(zeile);
            }
        });
    }
}

/// Höchstens so viele Detailzeilen je Steuergerät zeichnen (große Pakete bleiben bedienbar).
const DETAILS_MAX: usize = 400;

/// Vergleich je Steuergerät: Zählungen je Kategorie, aufklappbar die Schlüssel mit
/// bisherigem, vorgeschlagenem und danach sichtbarem Namen.
fn vergleich_baum(ui: &mut egui::Ui, v: &db::importvergleich::Vergleich, schluessel: &str) {
    use db::importvergleich::{paketzeile_text, rohlabel_text, sichtzeile_text, Kategorie};
    egui::CollapsingHeader::new(v.kurz()).id_source((schluessel, "kopf")).default_open(true).show(ui, |ui| {
        for h in &v.hinweise {
            ui.weak(h);
        }
        if v.geraete.is_empty() {
            ui.label(tr!("Keine Namen ändern sich."));
        }
        ui.weak(tr!("„Paket“: Änderung in der Datei gegenüber der ersetzten Quelle. „Sichtbar“: was danach tatsächlich angezeigt wird (eigene Labels, bevorzugte und neueste Quelle, Rohlabels) — eigene Texte eines Fahrzeugs gehen in der Anzeige weiter vor."));
        for (i, g) in v.geraete.iter().enumerate() {
            let mut kurz = Vec::new();
            for k in Kategorie::ALLE {
                let [n, ge, w] = g.zaehlung(k);
                let [sn, sg, sw] = g.sicht_zaehlung(k);
                if n + ge + w + sn + sg + sw > 0 {
                    kurz.push(format!("{} +{n} ~{ge} −{w} / {} +{sn} ~{sg} −{sw}", k.text(), tr!("sichtbar")));
                }
            }
            egui::CollapsingHeader::new(format!("{}   {}", g.kopf(), kurz.join(" · "))).id_source((schluessel, "sg", i)).show(ui, |ui| {
                if let Some(q) = &g.ersetzt {
                    ui.weak(tr!("Bisher in „{a}“, neu aus „{b}“.", a = q, b = &g.quelle));
                } else {
                    ui.weak(tr!("Neu aus „{a}“.", a = &g.quelle));
                }
                for z in g.zaehlzeilen() {
                    ui.label(z);
                }
                for h in &g.hinweise {
                    ui.colored_label(stufe_color(Stufe::Hinweis), format!("⚠ {h}"));
                }
                let n = g.paket.len() + g.sichtbar.iter().map(|s| s.zeilen.len()).sum::<usize>();
                egui::CollapsingHeader::new(tr!("Details ({a} Zeilen)", a = n)).id_source((schluessel, "det", i)).show(ui, |ui| {
                    let mut gezeigt = 0;
                    for p in &g.paket {
                        if gezeigt == DETAILS_MAX {
                            break;
                        }
                        ui.add(egui::Label::new(egui::RichText::new(paketzeile_text(p, &g.quelle)).monospace()).wrap());
                        gezeigt += 1;
                    }
                    for s in &g.sichtbar {
                        for z in &s.zeilen {
                            if gezeigt == DETAILS_MAX {
                                break;
                            }
                            ui.add(egui::Label::new(egui::RichText::new(sichtzeile_text(z, s.adresse)).monospace()).wrap());
                            gezeigt += 1;
                        }
                        if let Some((vo, na)) = &s.rohlabel {
                            ui.weak(rohlabel_text(vo.as_deref(), na.as_deref()));
                        }
                    }
                    if gezeigt < n {
                        ui.weak(tr!("… {a} weitere Zeilen (alle: ecu-werkbank db import --vorschau --datei …)", a = n - gezeigt));
                    }
                });
            });
        }
    });
}

/// Inhalt einer Quelle als Baum anzeigen (nur lesen) — für die Vorschau.
fn inhalt_baum(ui: &mut egui::Ui, i: &Inhalt, schluessel: &str) {
    let lokal = !i.quelle.ist_teilbar();
    ui.label(tr!(
        "Wird eingetragen als Quelle „{a}“ (Art {b}, Lizenz {c}){d}",
        a = i.quelle.name,
        b = i.quelle.art.text(),
        c = if i.quelle.lizenz.is_empty() { "–".to_string() } else { i.quelle.lizenz.clone() },
        d = if lokal { tr!(" — bleibt nur bei dir") } else { String::new() }
    ));
    for (id, h, s) in &i.steuergeraete {
        let a = s.adresse.map(|a| format!("{a:02X}")).unwrap_or_else(|| "—".into());
        // Teilenummer dazu: gleiche Namen (mehrere „Motor“) bleiben unterscheidbar
        let n = if s.teilenummer.trim().is_empty() { s.name.clone() } else { format!("{} · {}", s.name, s.teilenummer.trim()) };
        egui::CollapsingHeader::new(tr!("{h} › Adresse {a} › {n}  ({f} Fehler, {d} Kennungen, {c} Codier-Bits, {p} Anpassungen)", h = h, a = a, n = n, f = s.fehler.len(), d = s.dids.len(), c = s.codierung.len(), p = s.anpassung.len()))
            .id_source((schluessel, "sg", id))
            .show(ui, |ui| {
                if !s.protokoll.is_empty() || s.tx.is_some() {
                    ui.weak(tr!("Protokoll {p}, Anfrage {t}, Antwort {r}, Gruppe {g}", p = s.protokoll, t = s.tx.map(|x| format!("{x:#05x}")).unwrap_or_else(|| "–".into()), r = s.rx.map(|x| format!("{x:#05x}")).unwrap_or_else(|| "–".into()), g = s.gruppe));
                }
                for f in &s.fehler {
                    ui.monospace(tr!("Fehler  {c}  {t}", c = f.code, t = f.text));
                }
                for d in &s.dids {
                    ui.monospace(tr!("Kennung {a}  {n} [{e}] ×{f} +{o}", a = format!("{:#06X}", d.did), n = d.name, e = d.einheit, f = d.faktor, o = d.offset));
                }
                ui_diagnosereferenz(ui, s);
                for c in &s.codierung {
                    let bit = c.bit.map(|b| format!(" Bit {b}")).unwrap_or_default();
                    ui.monospace(tr!("Codierung Byte {b}{bit}  {n}", b = c.byte, bit = bit, n = c.name));
                }
                for a in &s.anpassung {
                    ui.monospace(tr!("Anpassung Kanal {k}  {n}", k = a.kanal, n = a.name));
                }
            });
    }
    if !i.fehler.is_empty() {
        egui::CollapsingHeader::new(tr!("Allgemeine Fehlertexte ({a})", a = i.fehler.len())).id_source((schluessel, "fehler")).show(ui, |ui| {
            for f in i.fehler.iter().take(500) {
                ui.monospace(format!("{}  {}", f.code, f.text));
            }
        });
    }
    if !i.fehlerarten.is_empty() {
        egui::CollapsingHeader::new(tr!("Fehlerarten ({a})", a = i.fehlerarten.len())).id_source((schluessel, "fehlerart")).show(ui, |ui| {
            for f in &i.fehlerarten {
                ui.monospace(format!("{:<6} {:>3}  {}", f.protokoll, f.nr, f.text));
            }
        });
    }
    if !i.can.is_empty() {
        egui::CollapsingHeader::new(tr!("CAN-Botschaften ({a})", a = i.can.len())).id_source((schluessel, "can")).show(ui, |ui| {
            for b in i.can.iter().take(300) {
                ui.collapsing(format!("{:03X}  {}  ({} Signale)", b.can_id, b.name, b.signale.len()), |ui| {
                    for g in &b.signale {
                        ui.monospace(tr!("{n}: Bit {s}, Länge {l}, ×{f} +{o} {e}", n = g.name, s = g.start, l = g.laenge, f = g.faktor, o = g.offset, e = g.einheit));
                    }
                });
            }
        });
    }
    let (c, t, e, l) = i.katalog;
    if c + t + e + l > 0 {
        egui::CollapsingHeader::new(tr!("Textkatalog ({a} Einträge, nur Referenz)", a = c + t + e + l)).id_source((schluessel, "katalog")).default_open(true).show(ui, |ui| {
            ui.monospace(tr!("{c} Code-Katalogeinträge · {t} Katalogtexte · {e} Einheiten · {l} Labelzeilen", c = c, t = t, e = e, l = l));
            for (k, v) in &i.katalog_info {
                ui.monospace(format!("{k}: {v}"));
            }
            ui.weak(tr!("Die Texte werden mit Originalkennung und Quelldatei gespeichert und sind über „Textkatalog durchsuchen“ zu finden. Sie werden keinem Steuergerät zugeordnet; aus den Kennungen werden keine Messwerte, Kanäle oder Rückstellwerte abgeleitet. Bleibt immer nur bei dir."));
        });
    }
}

fn katalog_feld_text(f: Suchfeld) -> String {
    match f {
        Suchfeld::Alles => tr!("überall"),
        Suchfeld::Kennung => tr!("Kennung"),
        Suchfeld::Datei => tr!("Dateiname"),
        Suchfeld::Text => tr!("Text"),
    }
}

/// Die vier Filterfelder plus Freitext aus den `katalog_ext_*`-Feldern der
/// Seite als `KatalogFilter`. Eigene Funktion statt einer Closure in
/// `ui_db_katalog_extern`, damit die Suche `self.dbs` nicht über mehrere
/// Anweisungen hinweg geliehen hält (sonst Konflikt mit dem anschließenden
/// Schreiben von `katalog_ext_ergebnis`).
fn katalog_ext_filter(d: &DatenbankSeite) -> db::katalog_extern::KatalogFilter {
    db::katalog_extern::KatalogFilter {
        freitext: d.katalog_ext_freitext.clone(),
        datei: d.katalog_ext_datei.clone(),
        kennung: d.katalog_ext_kennung.clone(),
        abschnitt: d.katalog_ext_abschnitt.clone(),
        status: d.katalog_ext_status.clone(),
    }
}

/// Katalogzeile in einer Zeile: Abschnitt, Nummer, Kennung, Rohtext.
fn zeilentext(z: &db::katalog_extern::KatalogZeile) -> String {
    format!("{}  {}  {}  {}", z.abschnitt, z.nummer, z.kennung, z.rohtext)
}

/// Eine Seite Suchtreffer holen (im Hintergrund, siehe `katalog_ext_suchen`).
fn katalog_ext_treffer(pfad: &std::path::Path, filter: db::katalog_extern::KatalogFilter, nach_id: i64) -> anyhow::Result<KatalogSuchergebnis> {
    use db::katalog_extern as kx;
    let treffer = if filter.status == kx::STATUS_OFFEN {
        KatalogTreffer::Offen(kx::offene_abschnitte(pfad, &filter, nach_id, KATALOG_TREFFER)?)
    } else {
        KatalogTreffer::Zeilen(kx::suche(pfad, &filter, nach_id, KATALOG_TREFFER)?)
    };
    Ok(KatalogSuchergebnis { filter, treffer, folgeseite: nach_id > 0 })
}

/// Kopfdaten und eine Seite eines Exports holen (im Hintergrund, siehe `katalog_ext_oeffnen`).
fn katalog_ext_ansicht(pfad: &std::path::Path, export_id: i64, einstieg: KatalogEinstieg) -> anyhow::Result<KatalogAnsicht> {
    use db::katalog_extern as kx;
    let (seite, zeile) = match einstieg {
        KatalogEinstieg::Seite(n) => (n, None),
        KatalogEinstieg::Zeile(id) => (kx::seite_der_zeile(pfad, export_id, id, KATALOG_SEITE)?, Some(id)),
    };
    let details = kx::export_details(pfad, export_id)?;
    Ok(KatalogAnsicht { export_id, zeile, hinrollen: zeile.is_some(), details, seite, zeilen: kx::export_seite(pfad, export_id, seite, KATALOG_SEITE)? })
}

/// Arbeit mit einem Ergebnis in einem eigenen Thread; ein neuer Auftrag ersetzt
/// den alten Empfänger, dessen Ergebnis verfällt damit.
fn katalog_ext_faden<T: Send + 'static>(arbeit: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> mpsc::Receiver<Result<T, String>> {
    let (tx, rx) = mpsc::channel();
    crate::hintergrund::faden(move || {
        let _ = tx.send(arbeit().map_err(|e| format!("{e:#}")));
    });
    rx
}

/// Ergebnis eines Katalog-Auftrags abholen, falls fertig.
fn katalog_ext_abholen<T>(job: &mut Option<mpsc::Receiver<Result<T, String>>>, ctx: &egui::Context) -> Option<Result<T, String>> {
    let r = match job.as_ref()?.try_recv() {
        Ok(r) => r,
        Err(mpsc::TryRecvError::Empty) => {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return None;
        }
        Err(mpsc::TryRecvError::Disconnected) => Err(tr!("Katalog-Auftrag ohne Ergebnis beendet.")),
    };
    *job = None;
    Some(r)
}

/// Überschrift und Hinweis zu einem Bereich der eigenen Texte.
fn eigene_bereich_text(bereich: &str) -> (String, String) {
    match bereich {
        "fehler" => (tr!("Eigene Fehlertexte"), tr!("Code, z. B. 01627 oder P0420 — gilt vor allen anderen Texten, auch im PDF.")),
        "messwert" => (tr!("Eigene Messwert-Namen (TP 2.0)"), tr!("Schlüssel Adresse-Block oder Adresse-Block-Feld, z. B. 01-002 oder 01-002-3. Am schnellsten mit ✏ am Messwertblock im TP-2.0-Reiter.")),
        "codier" => (tr!("Eigene Codier-Texte"), tr!("Schlüssel CAN-ID-Byte.Bit, z. B. 220-04.3 (TP 2.0: 200 + Adresse). Am schnellsten auf der Seite Codierung.")),
        "kennung" => (tr!("Eigene Kennungs-Namen (UDS)"), tr!("Schlüssel Gerät-Kennung, z. B. 714-2203.")),
        _ => (tr!("Eigene Wert-Texte"), tr!("Texte zu Textnummern bei Messwerten (Formel F25), meist gelernt.")),
    }
}

/// Bearbeitung eines Steuergeräts vorbereiten (Hex-Felder als Text).
fn sg_bearbeitung(id: i64, s: PaketSteuergeraet) -> Bearbeitung {
    let h = |v: Option<u16>| v.map(|x| format!("{x:#04x}")).unwrap_or_default();
    Bearbeitung::Sg { id, adresse: h(s.adresse), tx: h(s.tx), rx: h(s.rx), kennung: s.codier_kennung.map(|x| format!("{x:#06x}")).unwrap_or_default(), s, loeschen: false }
}

fn hex_opt(s: &str) -> Result<Option<u16>, ()> {
    if s.trim().is_empty() {
        Ok(None)
    } else {
        parse_hex(s).map(Some).ok_or(())
    }
}

/// Textkatalog-Zuordnung (ASAM) je `AsamZuordnung` der Diagnosereferenzen
/// dieser Teilenummer/Adresse — für die Kandidatenliste in der Oberfläche
/// (Bestätigen-Knopf). Leer, wenn keine ASAM-Referenz bekannt ist.
fn asam_katalog_liste(d: &db::Db, teil: &str, adresse: u16) -> anyhow::Result<Vec<(db::diagnosedaten::AsamZuordnung, db::asam_katalog::AsamZuordnungsErgebnis)>> {
    let mut v = Vec::new();
    if let Some(w) = d.wissen_zur_teilenummer_an(teil, Some(adresse))? {
        for r in &w.diagnose {
            for z in &r.asam {
                v.push((z.clone(), d.asam_katalog_zuordnung(teil, adresse, z)?));
            }
        }
    }
    Ok(v)
}

impl App {
    /// Abschnitt „Eigene Texte“: alles, was du selbst benannt hast, an einer Stelle.
    /// Teileansicht und (mit Adresse) die Labelzuordnung neu bestimmen.
    pub(super) fn teil_nachschlagen(&mut self) {
        let t = self.dbs.teil_suche.clone();
        let a = self.dbs.teil_adresse.trim().trim_start_matches("0x").to_string();
        let motor = Some(self.dbs.teil_motor.trim().to_ascii_uppercase()).filter(|m| !m.is_empty());
        self.dbs.teil_zuordnung = None;
        self.dbs.teil_asam = None;
        self.dbs.teil_ergebnis = match (a.is_empty(), u16::from_str_radix(&a, 16)) {
            (true, _) => {
                let mut z = mit_db(|d| d.teileansicht(&t, None)).unwrap_or_else(|e| vec![format!("{e:#}")]);
                z.push(tr!("Labelzuordnung: dazu eine Diagnoseadresse angeben."));
                z
            }
            (false, Ok(a)) => {
                self.dbs.teil_zuordnung = mit_db(|d| d.rohlabel_zuordnung(&t, &[a], motor.as_deref())).ok();
                // Teilenummer und Adresse zusammen mit dem Nachschlage-Ergebnis
                // gespeichert (Review-Fund, siehe Doc-Kommentar am Feld) — erst ein
                // erneutes Nachschlagen darf diesen Stand wieder ändern.
                self.dbs.teil_asam = Some((t.clone(), a, mit_db(|d| asam_katalog_liste(d, &t, a)).unwrap_or_default()));
                mit_db(|d| d.teileansicht(&t, Some(a))).unwrap_or_else(|e| vec![format!("{e:#}")])
            }
            (false, Err(_)) => vec![tr!("Adresse hexadezimal angeben, z. B. 17.")],
        };
    }

    /// Labelzuordnung: verwendete Datei, Quelle, Grund, Kandidaten zum Bestätigen.
    fn ui_labelzuordnung(&mut self, ui: &mut egui::Ui) {
        let Some(z) = self.dbs.teil_zuordnung.clone() else { return };
        let Some(&adresse) = z.adressen.first() else { return };
        let variante = z.motor.clone().unwrap_or_default();
        let mut neu = false;
        egui::CollapsingHeader::new(tr!("Labelzuordnung ({a} an Adresse {b})", a = &z.teil, b = format!("{adresse:02X}"))).id_source("labelzuordnung").default_open(true).show(ui, |ui| {
            for zeile in z.zeilen() {
                ui.add(egui::Label::new(egui::RichText::new(zeile).monospace()).wrap());
            }
            for b in z.bestaetigungen.iter().filter(|b| b.adresse == adresse) {
                if ui.small_button(tr!("Bestätigung aufheben ({a})", a = if b.variante.is_empty() { tr!("jede Motorkennung") } else { b.variante.clone() })).clicked() {
                    self.status = match mit_db(|d| d.rohlabel_bestaetigung_aufheben(&z.teil, adresse, &b.variante)) {
                        Ok(_) => tr!("Bestätigung aufgehoben."),
                        Err(e) => format!("{e:#}"),
                    };
                    neu = true;
                }
            }
            if z.kandidaten.is_empty() {
                return;
            }
            ui.weak(tr!("Kandidaten im Katalog — eine Bestätigung gilt nur für diese Teilenummer (mit Index), diese Adresse und {a}. Eigene Labels und Datenpakete gehen weiter vor.", a = if variante.is_empty() { tr!("jede Motorkennung") } else { tr!("Motorkennung {a}", a = &variante) }));
            egui::Grid::new("label_kandidaten").striped(true).show(ui, |ui| {
                for k in &z.kandidaten {
                    ui.label(if k.gewaehlt { "✔" } else { "" });
                    ui.monospace(&k.pfad);
                    ui.label(&k.quelle);
                    ui.label(&k.merkmale);
                    if ui.small_button(tr!("Bestätigen")).on_hover_text(tr!("Diese Datei ausdrücklich für Teilenummer, Adresse und Motorkennung verwenden. Wird die Datei ersetzt oder entfernt, wird die Wahl erneut geprüft.")).clicked() {
                        self.status = match mit_db(|d| d.rohlabel_bestaetigen(&z.teil, adresse, &variante, k.quelle_id, &k.pfad)) {
                            Ok(()) => tr!("Labeldatei {a} bestätigt.", a = &k.pfad),
                            Err(e) => format!("{e:#}"),
                        };
                        neu = true;
                    }
                    ui.end_row();
                }
            });
        });
        if neu {
            self.teil_nachschlagen();
            self.reload_labels();
        }
    }

    /// Von den ASAM-Knöpfen „Bestätigen“ aufgerufen (Mehrdeutigkeit) — NIE mit
    /// den Live-Eingabefeldern, sondern mit der beim letzten Nachschlagen
    /// gespeicherten Teilenummer/Adresse (`self.dbs.teil_asam`, siehe deren
    /// Doc-Kommentar). Review-Fund: ändert der Nutzer die Felder zwischen
    /// Nachschlagen und Klick, muss die Bestätigung trotzdem für das
    /// nachgeschlagene Gerät gelten, nicht für die neuen (ungesehenen) Werte.
    /// `true`, wenn ausgeführt (dann ist ein erneutes Nachschlagen nötig).
    fn asam_knopf_bestaetigen(&mut self, dateiname: &str, kandidat: &db::asam_katalog::AsamKandidat) -> bool {
        let Some((teil, adresse, _)) = self.dbs.teil_asam.clone() else { return false };
        self.status = match mit_db(|d| d.asam_katalog_bestaetigen(&teil, adresse, dateiname, kandidat)) {
            Ok(()) => tr!("Datensatz {a} bestätigt.", a = &kandidat.datensatz_id),
            Err(e) => format!("{e:#}"),
        };
        true
    }

    /// Wie [`Self::asam_knopf_bestaetigen`], für den Knopf „Bestätigung aufheben“.
    fn asam_knopf_aufheben(&mut self, dateiname: &str) -> bool {
        let Some((teil, adresse, _)) = self.dbs.teil_asam.clone() else { return false };
        self.status = match mit_db(|d| d.asam_katalog_bestaetigung_aufheben(&teil, adresse, dateiname)) {
            Ok(_) => tr!("Bestätigung aufgehoben."),
            Err(e) => format!("{e:#}"),
        };
        true
    }

    /// Textkatalog-Zuordnung (ASAM) je Diagnosereferenz: eindeutigen Treffer
    /// anzeigen (mit Hinweis bei geänderter/entfernter Quelle und Knopf zum
    /// Aufheben einer Bestätigung), bei Mehrdeutigkeit die Kandidaten mit
    /// Bestätigen-Knopf — wie die Labelzuordnung oben, nur für den Textkatalog.
    fn ui_asam_katalog(&mut self, ui: &mut egui::Ui) {
        // Teilenummer und Adresse kommen aus dem gespeicherten Nachschlage-Ergebnis,
        // NICHT aus den Live-Eingabefeldern (`teil_suche`/`teil_adresse`) — Review-Fund,
        // siehe Doc-Kommentar am Feld `teil_asam`: ändert der Nutzer die Felder nach
        // dem Nachschlagen, aber vor „Bestätigen“, darf das nicht die Bestätigung für
        // die neuen (ungesehenen) Feldwerte speichern.
        let Some((teil, adresse, liste)) = self.dbs.teil_asam.clone() else { return };
        if liste.is_empty() {
            return;
        }
        let mut neu = false;
        egui::CollapsingHeader::new(tr!("Textkatalog-Zuordnung (ASAM, {t} an Adresse {a})", t = &teil, a = format!("{adresse:02X}"))).id_source("asam_katalog").default_open(true).show(ui, |ui| {
            for (z, erg) in liste {
                let dateiname = db::asam_katalog::dateiname(&z).to_string();
                ui.label(format!("{} {} · {}", z.name, z.version, z.rod));
                match &erg.ergebnis {
                    // Review Focus: `AsamPruefstand::Fehlt` kann nur hier auftreten, nie bei
                    // `Eindeutig` (der Resolver liefert `Fehlt` ausschließlich, wenn die
                    // aktuelle Kandidatenliste leer ist — das ist nur bei `Keine` der Fall).
                    // Ohne diesen Zweig sähe der Nutzer nach einer entfernten Katalogquelle
                    // weder einen Hinweis noch eine Möglichkeit, die veraltete Bestätigung
                    // aufzuheben.
                    db::asam_katalog::AsamErgebnis::Keine => {
                        if erg.bestaetigung == Some(db::asam_katalog::AsamPruefstand::Fehlt) {
                            ui.colored_label(stufe_color(Stufe::Hinweis), format!("⚠ {}", tr!("Katalogeintrag seit Bestätigung entfernt")));
                            if ui.small_button(tr!("Bestätigung aufheben")).clicked() {
                                neu |= self.asam_knopf_aufheben(&dateiname);
                            }
                        } else {
                            ui.weak(tr!("Kein passender Eintrag im Textkatalog."));
                        }
                    }
                    db::asam_katalog::AsamErgebnis::Eindeutig(_) => {
                        // Zentrale Textfunktion (statt eigener Formatierung hier) — zeigt
                        // neben Quelle/Sammlung/Datensatz-ID auch die lesbaren/offenen
                        // Abschnitte (Review-Fund) und bleibt so mit Teileansicht/
                        // Software-Info in Sync.
                        let text = db::asam_katalog::zusatztext(&erg).unwrap_or_default();
                        let mut r = egui::RichText::new(text).monospace();
                        if erg.bestaetigung == Some(db::asam_katalog::AsamPruefstand::Geaendert) {
                            r = r.color(stufe_color(Stufe::Hinweis));
                        }
                        ui.add(egui::Label::new(r).wrap());
                        if erg.bestaetigung.is_some() && ui.small_button(tr!("Bestätigung aufheben")).clicked() {
                            neu |= self.asam_knopf_aufheben(&dateiname);
                        }
                    }
                    db::asam_katalog::AsamErgebnis::Mehrdeutig(liste) => {
                        ui.weak(tr!("{a} Kandidaten im Textkatalog — bitte bestätigen:", a = liste.len()));
                        egui::Grid::new(("asam_kandidaten", dateiname.clone())).striped(true).show(ui, |ui| {
                            for k in liste {
                                ui.label(&k.quelle);
                                ui.label(&k.quelle_version);
                                ui.label(&k.sammlung);
                                // ASAM-Kennung mit anzeigen (Review-Fund): bei leerem `name` am
                                // Gerät ist sie oft das einzige Unterscheidungsmerkmal.
                                ui.label(&k.asam_kennung);
                                ui.label(format!("{}{}", k.datensatz_id, db::asam_katalog::abschnitte_text(k)));
                                if ui.small_button(tr!("Bestätigen")).on_hover_text(tr!("Diesen Datensatz ausdrücklich für Teilenummer, Adresse und Datei verwenden. Wird der Katalog geändert oder entfernt, wird die Wahl erneut geprüft.")).clicked() {
                                    neu |= self.asam_knopf_bestaetigen(&dateiname, k);
                                }
                                ui.end_row();
                            }
                        });
                    }
                }
            }
        });
        if neu {
            self.teil_nachschlagen();
        }
    }

    fn ui_db_eigene_texte(&mut self, ui: &mut egui::Ui) {
        ui.strong(tr!("Eigene Texte"));
        ui.weak(tr!("Was du selbst benannt hast: Fehlertexte, Namen von Messwertblöcken, Codier-Bits und Kennungen. Gilt vor allen anderen Quellen."));
        const BEREICHE: [&str; 5] = ["fehler", "messwert", "codier", "kennung", "wert"];
        let anzahl = self.dbs.eigene_anzahl.get_or_insert_with(|| BEREICHE.iter().map(|b| ecu_werkbank::db::eigen::alle(b).len()).collect()).clone();
        ui.horizontal_wrapped(|ui| {
            for (b, n) in BEREICHE.into_iter().zip(anzahl) {
                let aktiv = matches!(&self.dbs.bearbeitung, Some(Bearbeitung::Eigene { bereich, .. }) if *bereich == b);
                if ui.selectable_label(aktiv, format!("{} ({n})", eigene_bereich_text(b).0)).clicked() {
                    self.dbs_eigene_texte_oeffnen(b);
                }
            }
        });
        if matches!(self.dbs.bearbeitung, Some(Bearbeitung::Eigene { .. })) {
            ui.add_space(4.0);
            self.ui_db_bearbeiten(ui);
        }
    }

    /// Eigene Texte eines Bereichs zum Bearbeiten öffnen.
    pub(super) fn dbs_eigene_texte_oeffnen(&mut self, bereich: &'static str) {
        let liste: Vec<(String, String)> = ecu_werkbank::db::eigen::alle(bereich).into_iter().collect();
        let vorher = liste.iter().map(|(k, _)| k.clone()).collect();
        self.dbs.bearbeitung = Some(Bearbeitung::Eigene { bereich, liste, vorher });
    }

    /// Zähler der eigenen Texte neu bestimmen lassen (nach Änderungen anderswo).
    pub(super) fn dbs_zaehler_neu(&mut self) {
        self.dbs.eigene_anzahl = None;
        self.dbs.uebersicht = None;
    }

    /// Quelle für „Inhalt ansehen und bearbeiten“ wählen.
    pub(super) fn dbs_quelle_waehlen(&mut self, id: Option<i64>) {
        self.dbs.quelle = id;
        self.dbs.inhalt = None;
        self.dbs.bearbeitung = None;
    }

    /// Bildschirmfoto: erste Quelle außer den eigenen Labels öffnen, erstes Steuergerät bearbeiten.
    pub(super) fn db_demo_inhalt(&mut self) {
        let q = mit_db(|d| d.quellen()).unwrap_or_default().into_iter().find(|q| q.name != db::labels::QUELLE);
        if let Some(q) = q {
            self.dbs.quelle = Some(q.id);
            if let Ok(i) = mit_db(|d| d.inhalt(q.id)) {
                if let Some((id, _, s)) = i.steuergeraete.first().cloned() {
                    self.dbs.bearbeitung = Some(sg_bearbeitung(id, s));
                }
                self.dbs.inhalt = Some(i);
            }
        }
    }

    /// Vorschau vor dem Übernehmen.
    fn ui_db_vorschau(&mut self, ui: &mut egui::Ui) {
        let Some(v) = &self.dbs.vorschau else { return };
        ui.strong(tr!("Vorschau — so würden die Daten eingetragen. Noch ist nichts übernommen."));
        ui.weak(tr!("Bitte prüfen: Hersteller, Adresse und Name der Steuergeräte, Zuordnung der Fehler und Kennungen."));
        let gut = v.gut();
        if v.dateien.len() > 1 {
            ui.weak(tr!("Mehrere Dateien: Übernommen wird in dieser Reihenfolge; jede Datei ist mit dem Stand nach den Dateien davor verglichen."));
        }
        egui::ScrollArea::vertical().id_source("db_vorschau").max_height(520.0).show(ui, |ui| {
            for (n, (p, r)) in v.dateien.iter().enumerate() {
                ui.add_space(4.0);
                let name = p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
                match r {
                    Ok(v) => {
                        let nr = if gut.len() > 1 { format!("{}. ", n + 1) } else { String::new() };
                        ui.strong(format!("📄 {nr}{name} — {}: {}", v.art.text(), v.text));
                        if let Some(t) = v.ersetzt_text() {
                            ui.colored_label(stufe_color(Stufe::Hinweis), format!("⚠ {t}"));
                        }
                        for h in &v.hinweise {
                            ui.colored_label(stufe_color(Stufe::Hinweis), format!("⚠ {h}"));
                        }
                        match &v.vergleich {
                            Some(Ok(vg)) => vergleich_baum(ui, vg, &format!("vg{n}")),
                            Some(Err(e)) => {
                                ui.colored_label(stufe_color(Stufe::Warnung), tr!("Vergleich je Steuergerät nicht möglich: {e}", e = e));
                            }
                            None => {}
                        }
                        egui::CollapsingHeader::new(tr!("Inhalt der Datei (Katalogvorschau, Zählungen)")).id_source(("inhalt", n)).default_open(v.vergleich.is_none()).show(ui, |ui| {
                            inhalt_baum(ui, &v.inhalt, &format!("v{n}"));
                        });
                    }
                    Err(e) => {
                        ui.colored_label(stufe_color(Stufe::Warnung), format!("✗ {name}: {e}"));
                    }
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(!gut.is_empty(), egui::Button::new(tr!("✅ Übernehmen ({a} Datei(en))", a = gut.len()))).clicked() {
                if let Some(v) = self.dbs.vorschau.take() {
                    self.db_dateien_uebernehmen(v);
                }
            }
            if ui.button(tr!("✖ Verwerfen")).clicked() {
                self.dbs.vorschau = None;
                self.status = tr!("Nichts übernommen.");
            }
        });
    }

    /// Je Bild: Ergebnisse der Katalog-Aufträge (Suche, Detailansicht) abholen.
    fn katalog_ext_tick(&mut self, ctx: &egui::Context) {
        if let Some(r) = katalog_ext_abholen(&mut self.dbs.katalog_such_job, ctx) {
            self.dbs.katalog_ext_ergebnis = Some(r);
        }
        if let Some(r) = katalog_ext_abholen(&mut self.dbs.katalog_ansicht_job, ctx) {
            self.dbs.katalog_ext_details = Some(r);
        }
        if let Some(r) = katalog_ext_abholen(&mut self.dbs.katalog_original_txt_job, ctx) {
            self.dbs.katalog_original_txt = Some(r);
        }
        if let Some(r) = katalog_ext_abholen(&mut self.dbs.katalog_doc_job, ctx) {
            self.dbs.katalog_doc_text = Some(r);
        }
    }

    /// Originaltext eines Exports im Hintergrund laden (kann mehrere MB groß
    /// sein) — siehe „Quelltext anzeigen" in [`Self::ui_db_katalog_ansicht`].
    fn katalog_original_txt_anzeigen(&mut self, pfad: PathBuf, datei: String) {
        self.dbs.katalog_original_txt = None;
        let fuer_ergebnis = datei.clone();
        self.dbs.katalog_original_txt_job = Some(katalog_ext_faden(move || {
            let text = db::katalog_extern::original_txt_lesen(&pfad, &datei)?;
            // Zeilen-Grenzen gleich hier im Hintergrund-Faden berechnen (Review-Fund
            // N1), nicht erst beim Zeichnen — siehe `KatalogGrosstext`.
            Ok(KatalogGrosstext::neu(fuer_ergebnis, text))
        }));
    }

    /// Inhalt eines Referenzdokuments (`quellendokument`) im Hintergrund laden
    /// (bis zu mehreren MB groß) — siehe „📄 Referenzdokumente" in
    /// [`Self::ui_db_katalog_extern`].
    fn katalog_doc_anzeigen(&mut self, pfad: PathBuf, name: String) {
        self.dbs.katalog_doc_text = None;
        let fuer_ergebnis = name.clone();
        self.dbs.katalog_doc_job = Some(katalog_ext_faden(move || {
            let text = db::katalog_extern::quellendokument_lesen(&pfad, &name)?;
            Ok(KatalogGrosstext::neu(fuer_ergebnis, text))
        }));
    }

    /// `uds_beleg` nach der aktuell eingegebenen DID durchsuchen, nach `kontext`
    /// gruppiert — `uds_beleg` ist eine kleine Tabelle, daher synchron, siehe
    /// [`Self::ui_db_katalog_uds_belege`]. Eigene Methode statt Inline-Code im
    /// Render-Pfad, damit ein Test sie ohne simulierten Klick aufrufen kann.
    fn katalog_uds_suchen(&mut self, pfad: &std::path::Path) {
        let r = db::katalog_extern::uds_belege_fuer_did(pfad, &self.dbs.katalog_uds_did).map(db::katalog_extern::gruppiert_nach_kontext).map_err(|e| format!("{e:#}"));
        self.dbs.katalog_uds_ergebnis = Some(r);
    }

    /// Suche im Hintergrund starten; die alte Trefferliste und Detailansicht verschwinden.
    fn katalog_ext_suchen(&mut self, pfad: PathBuf, filter: db::katalog_extern::KatalogFilter, nach_id: i64) {
        self.katalog_ext_leeren();
        self.dbs.katalog_such_job = Some(katalog_ext_faden(move || katalog_ext_treffer(&pfad, filter, nach_id)));
    }

    /// Detailansicht im Hintergrund laden. Beim Blättern im selben Export bleibt
    /// die bisherige Seite stehen, bis die neue da ist.
    fn katalog_ext_oeffnen(&mut self, pfad: PathBuf, export_id: i64, einstieg: KatalogEinstieg) {
        if !matches!(&self.dbs.katalog_ext_details, Some(Ok(a)) if a.export_id == export_id) {
            self.dbs.katalog_ext_details = None;
            // gehört zum vorherigen Export, nicht mehr gültig
            self.dbs.katalog_original_txt = None;
            self.dbs.katalog_original_txt_job = None;
        }
        self.dbs.katalog_ansicht_job = Some(katalog_ext_faden(move || katalog_ext_ansicht(&pfad, export_id, einstieg)));
    }

    /// Treffer, Detailansicht und laufende Aufträge verwerfen (neue Suche, anderer Katalog).
    /// Auch der Addendum-Stand (Review-Fund N2): ohne ihn zeigt die Oberfläche
    /// nach einem Katalogwechsel (gleichnamiges Dokument oder dieselbe
    /// DID-Eingabe) noch die Werte des vorherigen Katalogs, bis neu geklickt wird.
    fn katalog_ext_leeren(&mut self) {
        self.dbs.katalog_ext_ergebnis = None;
        self.dbs.katalog_such_job = None;
        self.dbs.katalog_ext_details = None;
        self.dbs.katalog_ansicht_job = None;
        self.dbs.katalog_original_txt = None;
        self.dbs.katalog_original_txt_job = None;
        self.dbs.katalog_doc_text = None;
        self.dbs.katalog_doc_job = None;
        self.dbs.katalog_uds_ergebnis = None;
    }

    /// Addendum: Referenzdokumente des Katalogs (`quellendokument`, 30 Zeilen
    /// real geprüft) — Name+Format synchron gelesen (kleine Tabelle, kein
    /// Hintergrundauftrag nötig), der eigentliche Inhalt (bis zu mehreren MB)
    /// erst nach Klick auf „Quelltext anzeigen", im Hintergrund.
    fn ui_db_katalog_referenzdokumente(&mut self, ui: &mut egui::Ui, pfad: &std::path::Path) {
        let dokumente = db::katalog_extern::quellendokumente(pfad).unwrap_or_default();
        if dokumente.is_empty() {
            return;
        }
        egui::CollapsingHeader::new(tr!("📄 Referenzdokumente")).id_source("katalog_doc_header").default_open(true).show(ui, |ui| {
            if self.dbs.katalog_doc_gewaehlt.is_empty() || !dokumente.iter().any(|(n, _)| *n == self.dbs.katalog_doc_gewaehlt) {
                self.dbs.katalog_doc_gewaehlt = dokumente[0].0.clone();
            }
            let mut anzeigen = false;
            ui.horizontal_wrapped(|ui| {
                let aktuell = self.dbs.katalog_doc_gewaehlt.clone();
                egui::ComboBox::from_id_source("katalog_doc_gewaehlt").selected_text(aktuell).width(320.0).show_ui(ui, |ui| {
                    for (name, format) in &dokumente {
                        ui.selectable_value(&mut self.dbs.katalog_doc_gewaehlt, name.clone(), format!("{name} ({format})"));
                    }
                });
                let laedt = self.dbs.katalog_doc_job.is_some();
                if ui.add_enabled(!laedt, egui::Button::new(tr!("Quelltext anzeigen"))).clicked() {
                    anzeigen = true;
                }
                if laedt {
                    ui.spinner();
                    ui.weak(tr!("wird geladen …"));
                }
            });
            if anzeigen {
                self.katalog_doc_anzeigen(pfad.to_path_buf(), self.dbs.katalog_doc_gewaehlt.clone());
            }
            match &self.dbs.katalog_doc_text {
                Some(Ok(text)) if text.name == self.dbs.katalog_doc_gewaehlt => {
                    katalog_text_zeilen(ui, "katalog_doc_text", text);
                }
                Some(Err(e)) => {
                    let e = e.clone();
                    ui.colored_label(stufe_color(Stufe::Warnung), e);
                }
                _ => {}
            }
        });
    }

    /// Addendum: `uds_beleg` — strukturierte Web-Diagnosenachweise, gruppiert
    /// nach `kontext` (nie zusammengefasst, siehe `web_beleg_eintrag`-Anzeige
    /// in `geraet.rs`). `uds_beleg` ist eine kleine Tabelle (9 Zeilen real
    /// geprüft), daher synchron statt im Hintergrund.
    fn ui_db_katalog_uds_belege(&mut self, ui: &mut egui::Ui, pfad: &std::path::Path) {
        egui::CollapsingHeader::new(tr!("🔩 UDS-Belege (DID) durchsuchen")).id_source("katalog_uds_header").default_open(true).show(ui, |ui| {
            let mut suchen = false;
            ui.horizontal(|ui| {
                ui.label(tr!("DID:"));
                ui.add(egui::TextEdit::singleline(&mut self.dbs.katalog_uds_did).desired_width(80.0).hint_text("0286"));
                if ui.button(tr!("Suchen")).clicked() {
                    suchen = true;
                }
            });
            if suchen {
                self.katalog_uds_suchen(pfad);
            }
            match &self.dbs.katalog_uds_ergebnis {
                None => {}
                Some(Err(e)) => {
                    ui.colored_label(stufe_color(Stufe::Warnung), e);
                }
                Some(Ok(gruppen)) if gruppen.is_empty() => {
                    ui.label(tr!("Keine Treffer."));
                }
                Some(Ok(gruppen)) => {
                    for (kontext, belege) in gruppen {
                        egui::CollapsingHeader::new(kontext).id_source(("uds_beleg_kontext", kontext.clone())).default_open(true).show(ui, |ui| {
                            for b in belege {
                                ui.label(tr!(
                                    "{a}: {b} {c} (Faktor {d}, Nutzdaten „{e}“) — {f}",
                                    a = b.signal,
                                    b = b.wert,
                                    c = b.einheit,
                                    d = b.faktor,
                                    e = b.nutzdaten,
                                    f = b.quelle
                                ));
                            }
                        });
                    }
                }
            }
        });
    }

    /// Den externen Diagnosekatalog durchsuchen (nur sichtbar, wenn
    /// mindestens eine `Importart::Katalog`-Quelle registriert ist). Layout
    /// nach Vorbild des Textkatalog-Blocks oben: Freitext + vier Filterfelder,
    /// „Suchen", Ergebnisliste (max. 300 Zeilen wie dort), „weiter" per
    /// Keyset (`nach_id` = letzte angezeigte `id`). Klick auf eine Zeile öffnet
    /// darunter ihren Export (siehe `ui_db_katalog_ansicht`). Alle Zugriffe auf
    /// die womöglich riesige Datei laufen im Hintergrund.
    fn ui_db_katalog_extern(&mut self, ui: &mut egui::Ui, quellen: &[db::Quelle]) {
        let kataloge: Vec<&db::Quelle> = quellen.iter().filter(|q| q.import == db::Importart::Katalog).collect();
        if kataloge.is_empty() {
            return;
        }
        ui.add_space(6.0);
        ui.strong(tr!("🗂 Externen Diagnosekatalog durchsuchen"));
        if !kataloge.iter().any(|q| Some(q.id) == self.dbs.katalog_ext_quelle) {
            self.dbs.katalog_ext_quelle = kataloge.first().map(|q| q.id);
            self.katalog_ext_leeren();
        }
        let Some(qid) = self.dbs.katalog_ext_quelle else { return };
        let Some(pfad) = kataloge.iter().find(|q| q.id == qid).map(|q| PathBuf::from(&q.herkunft)) else { return };
        self.ui_db_katalog_referenzdokumente(ui, &pfad);
        self.ui_db_katalog_uds_belege(ui, &pfad);
        let mut suchen = false;
        let mut anderer = None;
        ui.horizontal_wrapped(|ui| {
            if kataloge.len() > 1 {
                ui.label(tr!("Katalog:"));
                let aktuell = kataloge.iter().find(|q| q.id == qid).map(|q| q.name.clone()).unwrap_or_default();
                egui::ComboBox::from_id_source("katalog_ext_quelle").selected_text(aktuell).width(180.0).show_ui(ui, |ui| {
                    for q in &kataloge {
                        if ui.selectable_label(qid == q.id, &q.name).clicked() {
                            anderer = Some(q.id);
                        }
                    }
                });
            }
            ui.label(tr!("Freitext:"));
            ui.add(egui::TextEdit::singleline(&mut self.dbs.katalog_ext_freitext).desired_width(130.0));
            ui.label(tr!("Datei:"));
            ui.add(egui::TextEdit::singleline(&mut self.dbs.katalog_ext_datei).desired_width(90.0));
            ui.label(tr!("Kennung:"));
            ui.add(egui::TextEdit::singleline(&mut self.dbs.katalog_ext_kennung).desired_width(80.0));
            ui.label(tr!("Abschnitt:"));
            ui.add(egui::TextEdit::singleline(&mut self.dbs.katalog_ext_abschnitt).desired_width(80.0));
            ui.label(tr!("Status:"));
            let status_text = if self.dbs.katalog_ext_status.is_empty() { tr!("alle") } else { self.dbs.katalog_ext_status.clone() };
            egui::ComboBox::from_id_source("katalog_ext_status").width(170.0).selected_text(status_text).show_ui(ui, |ui| {
                for s in ["", "Klartext vorhanden", "Klartext im Export vorhanden", db::katalog_extern::STATUS_OFFEN] {
                    let text = if s.is_empty() { tr!("alle") } else { s.to_string() };
                    ui.selectable_value(&mut self.dbs.katalog_ext_status, s.to_string(), text);
                }
            });
            if ui.add_enabled(self.dbs.katalog_such_job.is_none(), egui::Button::new(tr!("Suchen"))).clicked() {
                suchen = true;
            }
        });
        if let Some(id) = anderer.filter(|id| *id != qid) {
            self.dbs.katalog_ext_quelle = Some(id);
            self.katalog_ext_leeren();
            return;
        }
        if suchen {
            let filter = katalog_ext_filter(&self.dbs);
            self.katalog_ext_suchen(pfad.clone(), filter, 0);
        }
        if self.dbs.katalog_such_job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(tr!("Katalog wird durchsucht …"));
            });
        }
        let gewaehlt = match &self.dbs.katalog_ext_details {
            Some(Ok(a)) => Some(a.export_id),
            _ => None,
        };
        let mut klick = None;
        let mut weiter = None;
        match &self.dbs.katalog_ext_ergebnis {
            None => return,
            Some(Err(e)) => {
                ui.colored_label(stufe_color(Stufe::Warnung), e);
                return;
            }
            Some(Ok(erg)) => {
                if matches!(erg.treffer, KatalogTreffer::Offen(_)) {
                    ui.weak(tr!("Abschnitte mit offenem Inhalt haben im Katalog noch keine Zeilen — gelistet sind die betroffenen Dateien. Freitext und Kennung wirken hier nicht."));
                }
                if erg.anzahl() == 0 {
                    ui.label(if erg.folgeseite { tr!("Keine weiteren Treffer.") } else { tr!("Keine Treffer.") });
                }
                egui::ScrollArea::vertical().id_source("katalog_ext_ergebnis").max_height(250.0).show(ui, |ui| match &erg.treffer {
                    KatalogTreffer::Zeilen(v) => {
                        for z in v {
                            if ui.selectable_label(gewaehlt == Some(z.export_id), zeilentext(z)).clicked() {
                                klick = Some((z.export_id, KatalogEinstieg::Zeile(z.id)));
                            }
                        }
                    }
                    KatalogTreffer::Offen(v) => {
                        for o in v {
                            let text = tr!("{a} ({b}) — Abschnitt {c}: Inhalt offen", a = o.name, b = o.datei, c = o.abschnitt);
                            if ui.selectable_label(gewaehlt == Some(o.export_id), text).clicked() {
                                klick = Some((o.export_id, KatalogEinstieg::Seite(0)));
                            }
                        }
                    }
                });
                if let Some(ab) = erg.weiter_ab() {
                    if ui.button(tr!("weiter")).clicked() {
                        weiter = Some((erg.filter.clone(), ab));
                    }
                }
            }
        }
        if let Some((filter, ab)) = weiter {
            self.katalog_ext_suchen(pfad, filter, ab);
            return;
        }
        if let Some((export_id, einstieg)) = klick {
            self.katalog_ext_oeffnen(pfad.clone(), export_id, einstieg);
        }
        self.ui_db_katalog_ansicht(ui, pfad);
    }

    /// Detailansicht eines Katalog-Exports: Status je Abschnitt, Aliase und eine
    /// Seite seiner Zeilen zum Blättern, mit den über `katalogregel` aufgelösten
    /// Klartexten — **immer nur als Hinweis mit Trefferquote, nie als sicherer Wert**.
    fn ui_db_katalog_ansicht(&mut self, ui: &mut egui::Ui, pfad: PathBuf) {
        let laedt = self.dbs.katalog_ansicht_job.is_some();
        if laedt {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(tr!("Ansicht wird geladen …"));
            });
        }
        let ansicht = match &self.dbs.katalog_ext_details {
            None => return,
            Some(Err(e)) => {
                ui.colored_label(stufe_color(Stufe::Warnung), e);
                return;
            }
            Some(Ok(a)) => a,
        };
        ui.add_space(4.0);
        let (_, datei, bereich, name, format, datensatz_id) = &ansicht.details.export;
        ui.strong(tr!("{a} ({b})", a = name, b = datei));
        ui.weak(tr!("Bereich {a} · Format {b} · Datensatz-ID {c}", a = bereich, b = format, c = datensatz_id));
        if !ansicht.details.status.is_empty() {
            ui.label(tr!("Status je Abschnitt: {a}", a = ansicht.details.status.iter().map(|(a, s)| format!("{a}: {s}")).collect::<Vec<_>>().join(" · ")));
        }
        if !ansicht.details.aliase.is_empty() {
            ui.weak(tr!("Aliase: {a}", a = ansicht.details.aliase.join(", ")));
        }
        // Originaltext (`original_txt`): nicht automatisch geladen (kann mehrere
        // MB groß sein, siehe `original_txt_lesen`), erst nach Klick, im Hintergrund.
        // Der Klick wird nur vorgemerkt (`quelltext_klick`) — `self.dbs` mutabel zu
        // leihen, während `ansicht` (aus `self.dbs.katalog_ext_details`) noch für
        // die Zeilenliste unten gebraucht wird, ginge sonst nicht.
        let mut quelltext_klick = false;
        let original_txt_datei = ansicht.details.original_txt_datei.clone();
        if let Some(datei_name) = &original_txt_datei {
            let laedt_text = self.dbs.katalog_original_txt_job.is_some();
            ui.horizontal(|ui| {
                if ui.add_enabled(!laedt_text, egui::Button::new(tr!("Quelltext anzeigen"))).clicked() {
                    quelltext_klick = true;
                }
                if laedt_text {
                    ui.spinner();
                    ui.weak(tr!("Quelltext wird geladen …"));
                }
            });
            match &self.dbs.katalog_original_txt {
                Some(Ok(text)) if text.name == *datei_name => {
                    katalog_text_zeilen(ui, ("katalog_original_txt", ansicht.export_id), text);
                }
                Some(Err(e)) => {
                    let e = e.clone();
                    ui.colored_label(stufe_color(Stufe::Warnung), e);
                }
                _ => {}
            }
        }
        let seiten = ansicht.details.zeilen.div_ceil(u64::from(KATALOG_SEITE)).max(1);
        let mut ziel = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("Seite {a} von {b} ({c} Zeilen)", a = ansicht.seite + 1, b = seiten, c = ansicht.details.zeilen));
            for (text, seite, geht) in [
                ("⏮", 0, ansicht.seite > 0),
                ("◀", ansicht.seite.saturating_sub(1), ansicht.seite > 0),
                ("▶", ansicht.seite + 1, ansicht.seite + 1 < seiten),
                ("⏭", seiten - 1, ansicht.seite + 1 < seiten),
            ] {
                if ui.add_enabled(geht && !laedt, egui::Button::new(text).small()).clicked() {
                    ziel = Some(seite);
                }
            }
        });
        // je Seite eigene Rollposition: eine neue Seite beginnt oben
        egui::ScrollArea::vertical().id_source(("katalog_ext_detail", ansicht.export_id, ansicht.seite)).max_height(250.0).show(ui, |ui| {
            for z in &ansicht.zeilen {
                let text = egui::RichText::new(zeilentext(&z.zeile)).monospace();
                let gewaehlt = ansicht.zeile == Some(z.zeile.id);
                let antwort = ui.label(if gewaehlt { text.strong() } else { text });
                if gewaehlt && ansicht.hinrollen {
                    antwort.scroll_to_me(Some(egui::Align::Center));
                }
                for t in &z.bezuege {
                    ui.weak(format!(
                        "    ↳ {}",
                        tr!("Feld {a}: „{b}“ ({z}) — nur Hinweis, {c} von {d} Treffern", a = t.feld, b = t.klartext, z = t.ziel, c = t.trefferquote.0, d = t.trefferquote.1)
                    ));
                }
            }
        });
        let export_id = ansicht.export_id;
        if let Some(Ok(a)) = &mut self.dbs.katalog_ext_details {
            a.hinrollen = false;
        }
        if quelltext_klick {
            if let Some(datei_name) = original_txt_datei {
                self.katalog_original_txt_anzeigen(pfad.clone(), datei_name);
            }
        }
        if let Some(n) = ziel {
            self.katalog_ext_oeffnen(pfad, export_id, KatalogEinstieg::Seite(n));
        }
    }

    /// Inhalt einer Quelle ansehen und bearbeiten.
    fn ui_db_inhalt(&mut self, ui: &mut egui::Ui, quellen: &[db::Quelle]) {
        ui.strong(tr!("Inhalt ansehen und bearbeiten"));
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("Quelle:"));
            let aktuell = self.dbs.quelle.and_then(|id| quellen.iter().find(|q| q.id == id)).map(|q| format!("{} ({})", q.name, q.art.text())).unwrap_or_else(|| tr!("— wählen —"));
            let mut wahl = None;
            egui::ComboBox::from_id_source("db_quelle").selected_text(aktuell).width(260.0).show_ui(ui, |ui| {
                for q in quellen {
                    if ui.selectable_label(self.dbs.quelle == Some(q.id), format!("{} ({})", q.name, q.art.text())).clicked() {
                        wahl = Some(q.id);
                    }
                }
            });
            if let Some(id) = wahl {
                self.dbs.quelle = Some(id);
                self.dbs.inhalt = None;
                self.dbs.bearbeitung = None;
            }
            ui.label(tr!("Suchen:"));
            ui.add(egui::TextEdit::singleline(&mut self.dbs.filter).desired_width(120.0).hint_text(tr!("Name, Code, ID")));
        });
        let Some(qid) = self.dbs.quelle else { return };
        if self.dbs.inhalt.as_ref().map(|i| i.quelle.id) != Some(qid) {
            match mit_db(|d| d.inhalt(qid)) {
                Ok(i) => self.dbs.inhalt = Some(i),
                Err(e) => {
                    self.status = format!("{e:#}");
                    self.dbs.quelle = None;
                    return;
                }
            }
        }
        let Some(inhalt) = self.dbs.inhalt.clone() else { return };
        let ist_labels = inhalt.quelle.name == db::labels::QUELLE && inhalt.quelle.art == db::QuellArt::User;
        ui.weak(inhalt.zusammenfassung());
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr!("+ Steuergerät")).on_hover_text(tr!("Neues, leeres Steuergerät in dieser Quelle anlegen")).clicked() {
                match mit_db(|d| d.sg_neu(qid)) {
                    Ok(id) => {
                        self.dbs.inhalt = None;
                        if let Ok((_, s)) = mit_db(|d| d.sg_laden(id)) {
                            self.dbs.bearbeitung = Some(sg_bearbeitung(id, s));
                        }
                        self.status = tr!("Neues Steuergerät angelegt — ausfüllen und speichern.");
                    }
                    Err(e) => self.status = format!("{e:#}"),
                }
            }
            if ist_labels
                && ui
                    .button(tr!("⬇ Aus letztem Scan anlegen"))
                    .on_hover_text(tr!("Legt für jedes Steuergerät aus dem letzten Scan des aktiven Fahrzeugs einen vorbefüllten Eintrag an (Adresse, Name, Teilenummer, CAN-IDs) — nur wo noch keiner existiert. Überschreibt nichts."))
                    .clicked()
            {
                self.labels_aus_scan();
                self.dbs.inhalt = None;
            }
        });
        let f = self.dbs.filter.to_lowercase();
        let passt = |t: &str| f.is_empty() || t.to_lowercase().contains(&f);
        ui.columns(2, |sp| {
            // links: Liste
            egui::ScrollArea::vertical().id_source("db_liste").max_height(380.0).show(&mut sp[0], |ui| {
                for (id, _, s) in &inhalt.steuergeraete {
                    let t = format!("{}  {}", s.adresse.map(|a| format!("{a:02X}")).unwrap_or_else(|| "—".into()), s.name);
                    if !passt(&t) && !s.fehler.iter().any(|x| passt(&x.code) || passt(&x.text)) {
                        continue;
                    }
                    let aktiv = matches!(&self.dbs.bearbeitung, Some(Bearbeitung::Sg { id: i, .. }) if i == id);
                    if ui.selectable_label(aktiv, format!("🔧 {t}")).clicked() {
                        self.dbs.bearbeitung = Some(sg_bearbeitung(*id, s.clone()));
                    }
                }
                if !inhalt.fehler.is_empty() || !ist_labels && inhalt.steuergeraete.is_empty() && inhalt.can.is_empty() {
                    let aktiv = matches!(&self.dbs.bearbeitung, Some(Bearbeitung::Fehler { .. }));
                    if ui.selectable_label(aktiv, tr!("⚠ Allgemeine Fehlertexte ({a})", a = inhalt.fehler.len())).clicked() {
                        self.dbs.bearbeitung = Some(Bearbeitung::Fehler { quelle: qid, liste: inhalt.fehler.clone() });
                    }
                }
                if !ist_labels && (!inhalt.fehlerarten.is_empty() || inhalt.steuergeraete.is_empty() && inhalt.can.is_empty()) {
                    let aktiv = matches!(&self.dbs.bearbeitung, Some(Bearbeitung::Fehlerarten { .. }));
                    if ui.selectable_label(aktiv, tr!("🔧 Fehlerarten ({a})", a = inhalt.fehlerarten.len())).clicked() {
                        self.dbs.bearbeitung = Some(Bearbeitung::Fehlerarten { quelle: qid, liste: inhalt.fehlerarten.clone() });
                    }
                }
                for b in &inhalt.can {
                    let t = format!("{:03X}  {}", b.can_id, b.name);
                    if !passt(&t) && !b.signale.iter().any(|g| passt(&g.name)) {
                        continue;
                    }
                    let aktiv = matches!(&self.dbs.bearbeitung, Some(Bearbeitung::Can(c)) if c.id == b.id);
                    if ui.selectable_label(aktiv, format!("📶 {t}")).clicked() {
                        self.dbs.bearbeitung = Some(Bearbeitung::Can(b.clone()));
                    }
                }
            });
            // rechts: Bearbeiten
            egui::ScrollArea::vertical().id_source("db_bearbeiten").max_height(380.0).show(&mut sp[1], |ui| {
                if matches!(self.dbs.bearbeitung, Some(Bearbeitung::Eigene { .. })) {
                    ui.weak(tr!("Links einen Eintrag wählen."));
                } else {
                    self.ui_db_bearbeiten(ui);
                }
            });
        });
    }

    fn ui_db_bearbeiten(&mut self, ui: &mut egui::Ui) {
        let mut speichern = false;
        let mut verwerfen = false;
        let mut loeschen = false;
        match &mut self.dbs.bearbeitung {
            None => {
                ui.weak(tr!("Links einen Eintrag wählen."));
            }
            Some(Bearbeitung::Sg { s, adresse, tx, rx, kennung, loeschen: frage, .. }) => {
                egui::Grid::new("db_sg_kopf").num_columns(2).show(ui, |ui| {
                    ui.label(tr!("Name"));
                    ui.text_edit_singleline(&mut s.name);
                    ui.end_row();
                    ui.label(tr!("Adresse"));
                    ui.add(egui::TextEdit::singleline(adresse).desired_width(60.0).hint_text("0x09"));
                    ui.end_row();
                    ui.label(tr!("Protokoll"));
                    ui.add(egui::TextEdit::singleline(&mut s.protokoll).desired_width(80.0).hint_text("UDS / TP20"));
                    ui.end_row();
                    ui.label(tr!("Anfrage / Antwort"));
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(tx).desired_width(60.0).hint_text("0x70E"));
                        ui.add(egui::TextEdit::singleline(rx).desired_width(60.0).hint_text("0x778"));
                    });
                    ui.end_row();
                    ui.label(tr!("Gruppe"));
                    ui.text_edit_singleline(&mut s.gruppe);
                    ui.end_row();
                    ui.label(tr!("Teilenummer"));
                    ui.text_edit_singleline(&mut s.teilenummer);
                    ui.end_row();
                    ui.label(tr!("Codier-Kennung"));
                    ui.add(egui::TextEdit::singleline(kennung).desired_width(60.0).hint_text("0x0600")).on_hover_text(tr!("Nur nötig, wenn die Codierung nicht unter 0x0600 steht"));
                    ui.end_row();
                });
                ui.add_space(4.0);
                ui_diagnosereferenz(ui, s);
                ui.strong(tr!("Fehler ({a})", a = s.fehler.len()));
                let mut weg = None;
                for (i, f) in s.fehler.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut f.code).desired_width(70.0));
                        ui.add(egui::TextEdit::singleline(&mut f.text).desired_width(220.0));
                        if ui.small_button("🗑").clicked() {
                            weg = Some(i);
                        }
                    });
                }
                if let Some(i) = weg {
                    s.fehler.remove(i);
                }
                if ui.small_button(tr!("+ Fehler")).clicked() {
                    s.fehler.push(PaketFehler::default());
                }
                ui.add_space(4.0);
                ui.strong(tr!("Kennungen / Messwerte ({a})", a = s.dids.len()));
                let mut weg = None;
                for (i, d) in s.dids.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut d.did).hexadecimal(4, false, true));
                        ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(140.0));
                        ui.add(egui::TextEdit::singleline(&mut d.einheit).desired_width(50.0));
                        ui.add(egui::DragValue::new(&mut d.faktor).speed(0.01).prefix("×"));
                        ui.add(egui::DragValue::new(&mut d.offset).speed(0.1).prefix("+"));
                        if !d.texte.is_empty() {
                            let liste = d.texte.iter().map(|w| format!("{} = {}", w.wert, w.text)).collect::<Vec<_>>().join("\n");
                            ui.weak(tr!("{n} Wertetexte", n = d.texte.len())).on_hover_text(liste);
                        }
                        if ui.small_button("🗑").clicked() {
                            weg = Some(i);
                        }
                    });
                }
                if let Some(i) = weg {
                    s.dids.remove(i);
                }
                if ui.small_button(tr!("+ Kennung")).clicked() {
                    s.dids.push(PaketDid { did: 0, name: String::new(), einheit: String::new(), faktor: 1.0, offset: 0.0, texte: Vec::new() });
                }
                ui.add_space(4.0);
                ui.strong(tr!("Codier-Bits ({a})", a = s.codierung.len()));
                let mut weg = None;
                for (i, c) in s.codierung.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut c.byte).prefix(tr!("Byte ")));
                        let mut b = c.bit.map(|x| x.to_string()).unwrap_or_default();
                        if ui.add(egui::TextEdit::singleline(&mut b).desired_width(24.0).hint_text("Bit")).changed() {
                            c.bit = b.trim().parse().ok().filter(|x: &u8| *x < 8);
                        }
                        ui.add(egui::TextEdit::singleline(&mut c.name).desired_width(150.0));
                        let mut ben = c.benoetigt.join(",");
                        if ui.add(egui::TextEdit::singleline(&mut ben).desired_width(60.0).hint_text(tr!("braucht"))).changed() {
                            c.benoetigt = ben.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).collect();
                        }
                        let mut aus = c.schliesst_aus.join(",");
                        if ui.add(egui::TextEdit::singleline(&mut aus).desired_width(60.0).hint_text(tr!("nicht mit"))).changed() {
                            c.schliesst_aus = aus.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).collect();
                        }
                        if ui.small_button("🗑").clicked() {
                            weg = Some(i);
                        }
                    });
                }
                if let Some(i) = weg {
                    s.codierung.remove(i);
                }
                if ui.small_button(tr!("+ Codier-Bit")).clicked() {
                    s.codierung.push(PaketCodierung { byte: 0, bit: Some(0), name: String::new(), benoetigt: Vec::new(), schliesst_aus: Vec::new() });
                }
                ui.add_space(4.0);
                ui.strong(tr!("Anpassungskanäle ({a})", a = s.anpassung.len()));
                let mut weg = None;
                for (i, a) in s.anpassung.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut a.kanal).prefix(tr!("Kanal ")));
                        ui.add(egui::TextEdit::singleline(&mut a.name).desired_width(200.0));
                        if ui.small_button("🗑").clicked() {
                            weg = Some(i);
                        }
                    });
                }
                if let Some(i) = weg {
                    s.anpassung.remove(i);
                }
                if ui.small_button(tr!("+ Anpassungskanal")).clicked() {
                    s.anpassung.push(PaketAnpassung { kanal: 1, name: String::new() });
                }
                ui.add_space(4.0);
                ui.strong(tr!("Sollwerte ({a})", a = s.sollwert.len())).on_hover_text(tr!("Grenzen für die Ampel bei Messwerten: Quelle kwp (Block), uds (Kennung) oder obd (PID); Feld nur bei kwp"));
                let mut weg = None;
                for (i, w) in s.sollwert.iter_mut().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        egui::ComboBox::from_id_source(("sw_quelle", i)).width(56.0).selected_text(w.quelle.clone()).show_ui(ui, |ui| {
                            for q in ["kwp", "uds", "obd"] {
                                ui.selectable_value(&mut w.quelle, q.to_string(), q);
                            }
                        });
                        ui.add(egui::DragValue::new(&mut w.id).prefix(tr!("Nr. ")));
                        let mut feld = w.feld.map(|f| f.to_string()).unwrap_or_default();
                        if ui.add(egui::TextEdit::singleline(&mut feld).desired_width(24.0).hint_text(tr!("Feld"))).changed() {
                            w.feld = feld.trim().parse().ok();
                        }
                        let mut min = w.min.map(|x| x.to_string()).unwrap_or_default();
                        if ui.add(egui::TextEdit::singleline(&mut min).desired_width(50.0).hint_text("min")).changed() {
                            w.min = min.trim().replace(',', ".").parse().ok();
                        }
                        let mut max = w.max.map(|x| x.to_string()).unwrap_or_default();
                        if ui.add(egui::TextEdit::singleline(&mut max).desired_width(50.0).hint_text("max")).changed() {
                            w.max = max.trim().replace(',', ".").parse().ok();
                        }
                        ui.add(egui::TextEdit::singleline(&mut w.name).desired_width(120.0).hint_text(tr!("Name")));
                        if ui.small_button("🗑").clicked() {
                            weg = Some(i);
                        }
                    });
                }
                if let Some(i) = weg {
                    s.sollwert.remove(i);
                }
                if ui.small_button(tr!("+ Sollwert")).clicked() {
                    s.sollwert.push(ecu_werkbank::labels::Sollwert { quelle: "kwp".into(), id: 1, feld: Some(1), min: None, max: None, name: String::new() });
                }
                if !s.stellfunktion.is_empty() {
                    ui.add_space(4.0);
                    ui.strong(tr!("Stellfunktionen ({a})", a = s.stellfunktion.len()));
                    for f in &s.stellfunktion {
                        ui.weak(tr!("{a} — {b}, Kennung {c}, {d}–{e} {f} (bleibt beim Speichern erhalten; ändern über ein Datenpaket)", a = f.name, b = f.art, c = format!("{:#06x}", f.id), d = f.min, e = f.max, f = f.einheit));
                    }
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    speichern = ui.button(tr!("💾 Speichern")).clicked();
                    verwerfen = ui.button(tr!("↺ Verwerfen")).clicked();
                    if !*frage {
                        if ui.button(tr!("🗑 Steuergerät löschen…")).clicked() {
                            *frage = true;
                        }
                    } else {
                        ui.colored_label(stufe_color(Stufe::Hinweis), tr!("Wirklich löschen?"));
                        loeschen = ui.button(tr!("Ja, löschen")).clicked();
                        if ui.button(tr!("Abbrechen")).clicked() {
                            *frage = false;
                        }
                    }
                });
            }
            Some(Bearbeitung::Eigene { bereich, liste, .. }) => {
                let (titel, hinweis) = eigene_bereich_text(bereich);
                ui.strong(tr!("{a} ({b})", a = titel, b = liste.len()));
                ui.weak(hinweis);
                let mut weg = None;
                egui::ScrollArea::vertical().id_source("eigene_texte").max_height(320.0).show(ui, |ui| {
                    for (i, (k, t)) in liste.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(k).desired_width(90.0).font(egui::TextStyle::Monospace));
                            ui.add(egui::TextEdit::singleline(t).desired_width(320.0));
                            if ui.small_button("🗑").clicked() {
                                weg = Some(i);
                            }
                        });
                    }
                });
                if let Some(i) = weg {
                    liste.remove(i);
                }
                if ui.small_button(tr!("+ Eintrag")).clicked() {
                    liste.push((String::new(), String::new()));
                }
                ui.horizontal(|ui| {
                    speichern = ui.button(tr!("💾 Speichern")).clicked();
                    verwerfen = ui.button(tr!("↺ Verwerfen")).clicked();
                });
            }
            Some(Bearbeitung::Fehler { liste, .. }) => {
                ui.strong(tr!("Allgemeine Fehlertexte ({a})", a = liste.len()));
                let mut weg = None;
                for (i, f) in liste.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut f.code).desired_width(70.0));
                        ui.add(egui::TextEdit::singleline(&mut f.text).desired_width(240.0));
                        if ui.small_button("🗑").clicked() {
                            weg = Some(i);
                        }
                    });
                }
                if let Some(i) = weg {
                    liste.remove(i);
                }
                if ui.small_button(tr!("+ Fehlertext")).clicked() {
                    liste.push(PaketFehler::default());
                }
                ui.horizontal(|ui| {
                    speichern = ui.button(tr!("💾 Speichern")).clicked();
                    verwerfen = ui.button(tr!("↺ Verwerfen")).clicked();
                });
            }
            Some(Bearbeitung::Fehlerarten { liste, .. }) => {
                ui.strong(tr!("Fehlerarten ({a})", a = liste.len()));
                ui.weak(tr!("TP20: Nummer 0–15 aus dem Statusbyte (ältere Steuergeräte); UDS: 3. Byte des Fehlers; KW1281: alte K-Line-Steuergeräte. Eigene Texte haben Vorrang vor den eingebauten."));
                let mut weg = None;
                for (i, f) in liste.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_source(("fa_prot", i)).width(70.0).selected_text(f.protokoll.clone()).show_ui(ui, |ui| {
                            for p in FEHLERART_PROTOKOLLE {
                                ui.selectable_value(&mut f.protokoll, p.to_string(), *p);
                            }
                        });
                        ui.add(egui::DragValue::new(&mut f.nr).range(0..=255).prefix(tr!("Nr. ")));
                        ui.add(egui::TextEdit::singleline(&mut f.text).desired_width(240.0));
                        if ui.small_button("🗑").clicked() {
                            weg = Some(i);
                        }
                    });
                }
                if let Some(i) = weg {
                    liste.remove(i);
                }
                if ui.small_button(tr!("+ Fehlerart")).clicked() {
                    liste.push(PaketFehlerart { protokoll: "TP20".into(), ..Default::default() });
                }
                ui.horizontal(|ui| {
                    speichern = ui.button(tr!("💾 Speichern")).clicked();
                    verwerfen = ui.button(tr!("↺ Verwerfen")).clicked();
                });
            }
            Some(Bearbeitung::Can(b)) => {
                ui.horizontal(|ui| {
                    ui.label(format!("{:03X}", b.can_id));
                    ui.text_edit_singleline(&mut b.name);
                    ui.add(egui::DragValue::new(&mut b.dlc).range(0..=64).prefix("DLC "));
                });
                ui.strong(tr!("Signale ({a})", a = b.signale.len()));
                let mut weg = None;
                for (i, g) in b.signale.iter_mut().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut g.name).desired_width(130.0));
                        ui.add(egui::DragValue::new(&mut g.start).prefix(tr!("Bit ")));
                        ui.add(egui::DragValue::new(&mut g.laenge).range(1..=64).prefix(tr!("Länge ")));
                        ui.checkbox(&mut g.intel, "Intel");
                        ui.checkbox(&mut g.vorzeichen, "±");
                        ui.add(egui::DragValue::new(&mut g.faktor).speed(0.001).prefix("×"));
                        ui.add(egui::DragValue::new(&mut g.offset).speed(0.1).prefix("+"));
                        ui.add(egui::TextEdit::singleline(&mut g.einheit).desired_width(50.0));
                        if ui.small_button("🗑").clicked() {
                            weg = Some(i);
                        }
                    });
                }
                if let Some(i) = weg {
                    b.signale.remove(i);
                }
                ui.horizontal(|ui| {
                    speichern = ui.button(tr!("💾 Speichern")).clicked();
                    verwerfen = ui.button(tr!("↺ Verwerfen")).clicked();
                });
            }
        }
        if verwerfen {
            self.dbs.bearbeitung = None;
        }
        if loeschen {
            if let Some(Bearbeitung::Sg { id, .. }) = &self.dbs.bearbeitung {
                let id = *id;
                self.status = match mit_db(|d| d.sg_entfernen(id)) {
                    Ok(_) => tr!("Steuergerät gelöscht."),
                    Err(e) => format!("{e:#}"),
                };
                self.dbs.bearbeitung = None;
                self.dbs.inhalt = None;
                self.reload_labels();
            }
        }
        if speichern {
            let r = match &mut self.dbs.bearbeitung {
                Some(Bearbeitung::Sg { id, s, adresse, tx, rx, kennung, .. }) => match (hex_opt(adresse), hex_opt(tx), hex_opt(rx), hex_opt(kennung)) {
                    (Ok(a), Ok(t), Ok(r), Ok(k)) => {
                        s.adresse = a;
                        s.tx = t;
                        s.rx = r;
                        s.codier_kennung = k;
                        let (id, s) = (*id, s.clone());
                        mit_db(|d| d.sg_speichern(id, &s))
                    }
                    _ => Err(anyhow::anyhow!(tr!("Adresse/Anfrage/Antwort/Codier-Kennung ungültig (hex, z. B. 0x09)."))),
                },
                Some(Bearbeitung::Eigene { bereich, liste, vorher }) => {
                    let bereich: &'static str = bereich;
                    let norm = |k: &str| if bereich == "fehler" { ecu_werkbank::fehlertexte::norm(k) } else { k.trim().to_string() };
                    let neu: Vec<(String, String)> = liste.iter().map(|(k, t)| (norm(k), t.trim().to_string())).filter(|(k, t)| !k.is_empty() && !t.is_empty()).collect();
                    // weggefallene Schlüssel löschen (leerer Text = löschen)
                    let mut aenderung: Vec<(String, String)> = vorher.iter().filter(|k| !neu.iter().any(|(n, _)| n == *k)).map(|k| (k.clone(), String::new())).collect();
                    aenderung.extend(neu);
                    let r = ecu_werkbank::db::eigen::setzen(bereich, &aenderung);
                    if r.is_ok() {
                        let l = ecu_werkbank::db::eigen::alle(bereich).into_iter().collect::<Vec<_>>();
                        *vorher = l.iter().map(|(k, _)| k.clone()).collect();
                        *liste = l;
                        self.dbs.eigene_anzahl = None;
                        self.mw_texte_neu_laden();
                        self.code_texte = ecu_werkbank::codiertexte::Texte::laden();
                    }
                    r
                }
                Some(Bearbeitung::Fehler { quelle, liste }) => {
                    let (q, l) = (*quelle, liste.clone());
                    mit_db(|d| d.fehler_allgemein_speichern(q, &l))
                }
                Some(Bearbeitung::Fehlerarten { quelle, liste }) => {
                    let (q, l) = (*quelle, liste.clone());
                    mit_db(|d| d.fehlerarten_speichern(q, &l))
                }
                Some(Bearbeitung::Can(b)) => {
                    let b = b.clone();
                    mit_db(|d| d.can_speichern(&b))
                }
                None => Ok(()),
            };
            self.status = match r {
                Ok(()) => tr!("Gespeichert (Fahrzeug-Datenbank)."),
                Err(e) => tr!("Speichern fehlgeschlagen: {e}", e = format!("{e:#}")),
            };
            self.dbs.inhalt = None;
            self.reload_labels();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hintergrund::tests::testumgebung;
    use std::time::{Duration, Instant};

    #[test]
    fn erkennt_reine_zip_gemischte_und_keine_zip_auswahl() {
        let zip = |n: &str| PathBuf::from(n).with_extension("zip");
        let other = |n: &str| PathBuf::from(n).with_extension("toml");
        assert_eq!(zip_auswahl_art(&[other("a")]), ZipAuswahl::KeineZip);
        assert!(matches!(zip_auswahl_art(&[zip("a"), zip("b")]), ZipAuswahl::NurZip(v) if v.len() == 2));
        assert_eq!(zip_auswahl_art(&[zip("a"), other("b")]), ZipAuswahl::Gemischt);
        assert!(matches!(zip_auswahl_art(&[PathBuf::from("X.ZIP")]), ZipAuswahl::NurZip(v) if v.len() == 1));
    }

    /// Scheitert die Prüfung selbst (z. B. Datenbank gesperrt), ist das ein Fehler —
    /// nicht „die Datenbank hat sich geändert“.
    #[test]
    fn standpruefung_fehler_wird_als_fehler_gemeldet() {
        assert_eq!(nach_standpruefung(Ok(true)), Standpruefung::Weiter);
        assert_eq!(nach_standpruefung(Ok(false)), Standpruefung::NeuVergleichen);
        match nach_standpruefung(Err(anyhow::anyhow!("database is locked"))) {
            Standpruefung::Fehler(t) => assert!(t.contains("database is locked") && !t.contains("geändert"), "{t}"),
            x => panic!("{x:?}"),
        }
    }

    /// Labelzuordnung in der Datenbank-Ansicht: Grund ohne Treffer, Kandidat
    /// bestätigen (wird verwendet, auch im Bild), aufheben.
    #[test]
    fn labelzuordnung_bestaetigen_in_der_oberflaeche() {
        use ecu_werkbank::db::rohlabels::{Rohtreffer, Weg};
        use ecu_werkbank::db::textkatalog::Textkatalog;
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-labelwahl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let k = Textkatalog::aus_text("[quelle]\nname = \"Syn-Katalog\"\n[[quelle_datei]]\ndatei = \"Labels/9Z9-937-081.clb\"\nzeilen = [\"001,1,Roh Feld\"]\n").unwrap();
        mit_db(|d| d.textkatalog_importieren(&k).map(|_| ())).unwrap();
        let mut app = App::new();
        app.dbs.teil_suche = "9Z9 937 081 AC".into();
        app.dbs.teil_adresse = "09".into();
        app.teil_nachschlagen();
        let z = app.dbs.teil_zuordnung.clone().expect("mit Adresse eine Zuordnung");
        assert_eq!(z.treffer, Rohtreffer::Keiner);
        assert!(z.zeilen()[0].contains("keine passt genau"), "{:?}", z.zeilen());
        assert_eq!(z.kandidaten.len(), 1);
        let ctx = egui::Context::default();
        bild(&mut app, &ctx);
        // Bestätigen (wie der Knopf)
        mit_db(|d| d.rohlabel_bestaetigen(&z.teil, 0x09, "", z.kandidaten[0].quelle_id, &z.kandidaten[0].pfad)).unwrap();
        app.teil_nachschlagen();
        let z = app.dbs.teil_zuordnung.clone().unwrap();
        assert!(matches!(z.treffer, Rohtreffer::Eindeutig { weg: Weg::Bestaetigt, .. }), "{z:?}");
        assert!(app.dbs.teil_ergebnis.iter().any(|l| l.contains("Roh Feld")), "Teileansicht nutzt die Bestätigung: {:?}", app.dbs.teil_ergebnis);
        bild(&mut app, &ctx);
        // ohne Adresse: nur der Hinweis
        app.dbs.teil_adresse.clear();
        app.teil_nachschlagen();
        assert!(app.dbs.teil_zuordnung.is_none() && app.dbs.teil_ergebnis.last().is_some_and(|l| l.contains("Diagnoseadresse angeben")));
        assert!(mit_db(|d| d.rohlabel_bestaetigung_aufheben("9Z9937081AC", 0x09, "")).unwrap());
        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// Textkatalog-Zuordnung (ASAM) in der Datenbank-Ansicht: Mehrdeutigkeit mit
    /// Kandidatenliste, Bestätigen (wird verwendet, auch im Bild), aufheben.
    #[test]
    fn asam_katalog_bestaetigen_in_der_oberflaeche() {
        use ecu_werkbank::db::asam_katalog::{AsamErgebnis, AsamPruefstand};
        use ecu_werkbank::db::paket::Datenpaket;
        use ecu_werkbank::db::textkatalog::Textkatalog;
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-asam-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let p = Datenpaket::aus_text(
            // Version passt zu keiner der beiden Sammlungen exakt — bleibt mehrdeutig
            // (wie `asam_katalog::tests::mehrdeutig_bei_gleichem_dateinamen_verschiedener_sammlung`)
            "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 1\nname = \"Motor\"\nteilenummer = \"1K0907530AA\"\n[hersteller.steuergeraet.diagnosereferenz]\nasam = [{ name = \"DEMO_Motor\", version = \"40.0.0\", rod = \"DEMO_Motor.rod\" }]\n",
            false,
        )
        .unwrap();
        mit_db(|d| d.paket_importieren(&p, ecu_werkbank::db::QuellArt::User).map(|_| ())).unwrap();
        // zwei erfundene Textkatalog-Quellen mit je einem ASAM-Eintrag zur selben
        // .rod-Datei — beide Kataloge bleiben über den Textkatalog-Import, wie
        // beim echten Import (keine rohe SQL-Manipulation nötig)
        let eintrag = |quelle: &str, sammlung: &str, id: &str| {
            let k = Textkatalog::aus_text(&format!(
                "[quelle]\nname = \"{quelle}\"\nversion = \"1\"\n\n[rod_textkatalog]\n\"ASAM/{sammlung}/DEMO_Motor.rod\" = \"DEMO_Motor.rod · {sammlung} · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID {id}\"\n"
            ))
            .unwrap();
            mit_db(|d| d.textkatalog_importieren(&k).map(|_| ())).unwrap();
        };
        eintrag("Installer-Stand", "30.0.0", "123456");
        eintrag("Lokale Prüfung", "Installation", "999999");

        let mut app = App::new();
        app.dbs.teil_suche = "1K0907530AA".into();
        app.dbs.teil_adresse = "01".into();
        app.teil_nachschlagen();
        assert_eq!(app.dbs.teil_asam.as_ref().unwrap().2.len(), 1);
        let kandidaten = match &app.dbs.teil_asam.as_ref().unwrap().2[0].1.ergebnis {
            AsamErgebnis::Mehrdeutig(k) => k.clone(),
            other => panic!("erwartet Mehrdeutig, war {other:?}"),
        };
        assert_eq!(kandidaten.len(), 2);
        // Review-Fund: jeder Kandidat trägt seine ASAM-Kennung — in der
        // Kandidatenliste angezeigt (wichtigstes Unterscheidungsmerkmal bei leerem
        // Gerätenamen).
        assert!(kandidaten.iter().all(|k| k.asam_kennung == "DEMO_Motor"), "{kandidaten:?}");
        let ctx = egui::Context::default();
        bild(&mut app, &ctx);

        // Bestätigen (wie der Knopf)
        mit_db(|d| d.asam_katalog_bestaetigen("1K0907530AA", 0x01, "DEMO_Motor.rod", &kandidaten[0])).unwrap();
        app.teil_nachschlagen();
        let (_, erg) = &app.dbs.teil_asam.as_ref().unwrap().2[0];
        assert!(matches!(erg.ergebnis, AsamErgebnis::Eindeutig(_)), "{erg:?}");
        assert_eq!(erg.bestaetigung, Some(AsamPruefstand::Gueltig));
        assert!(app.dbs.teil_ergebnis.iter().any(|l| l.contains(&kandidaten[0].quelle)), "Teileansicht nutzt die Bestätigung: {:?}", app.dbs.teil_ergebnis);
        bild(&mut app, &ctx);

        // Aufheben
        assert!(mit_db(|d| d.asam_katalog_bestaetigung_aufheben("1K0907530AA", 0x01, "DEMO_Motor.rod")).unwrap());
        app.teil_nachschlagen();
        assert!(matches!(app.dbs.teil_asam.as_ref().unwrap().2[0].1.ergebnis, AsamErgebnis::Mehrdeutig(_)));

        // Review-Fund: Bestätigung erneut setzen, dann die zugrunde liegende Quelle
        // komplett entfernen (-> ergebnis Keine) — der Fehlt-Hinweis muss trotzdem
        // erscheinen (nicht nur „Kein passender Eintrag“ ohne Kontext), das Bild darf
        // dabei nicht abstürzen, und Aufheben muss weiterhin möglich sein.
        mit_db(|d| d.asam_katalog_bestaetigen("1K0907530AA", 0x01, "DEMO_Motor.rod", &kandidaten[0])).unwrap();
        // beide Quellen dieser Datei entfernen — erst dann ist die Kandidatenliste
        // wirklich leer (ergebnis Keine); nur eine zu entfernen ließe die andere als
        // letzten, jetzt „geänderten“ Kandidaten übrig (Eindeutig + Geaendert)
        for k in &kandidaten {
            let quelle_id = mit_db(|d| Ok(d.quellen()?.into_iter().find(|q| q.name == k.quelle).unwrap().id)).unwrap();
            mit_db(|d| d.quelle_entfernen(quelle_id).map(|_| ())).unwrap();
        }
        app.teil_nachschlagen();
        let (_, erg) = &app.dbs.teil_asam.as_ref().unwrap().2[0];
        assert_eq!(erg.ergebnis, AsamErgebnis::Keine, "{erg:?}");
        assert_eq!(erg.bestaetigung, Some(AsamPruefstand::Fehlt));
        bild(&mut app, &ctx);
        assert!(mit_db(|d| d.asam_katalog_bestaetigung_aufheben("1K0907530AA", 0x01, "DEMO_Motor.rod")).unwrap());

        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// Review-Fund (Finding 1): Bestätigen muss die beim Nachschlagen gespeicherte
    /// Teilenummer/Adresse verwenden, NICHT die Live-Eingabefelder — ändert der
    /// Nutzer die Felder nach dem Nachschlagen, aber vor dem Klick auf
    /// „Bestätigen“, darf die Bestätigung nicht für die neuen (ungesehenen)
    /// Feldwerte landen. Anders als `asam_katalog_bestaetigen_in_der_oberflaeche`
    /// ruft dieser Test die Methode auf, die der Knopf tatsächlich aufruft
    /// (`asam_knopf_bestaetigen`), statt die Datenbank direkt anzusprechen.
    #[test]
    fn asam_katalog_bestaetigt_das_nachgeschlagene_geraet_nicht_die_geaenderten_live_felder() {
        use ecu_werkbank::db::asam_katalog::AsamErgebnis;
        use ecu_werkbank::db::paket::Datenpaket;
        use ecu_werkbank::db::textkatalog::Textkatalog;
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-asam-stale-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let p = Datenpaket::aus_text(
            "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 1\nname = \"Motor\"\nteilenummer = \"1K0907530AA\"\n[hersteller.steuergeraet.diagnosereferenz]\nasam = [{ name = \"DEMO_Motor\", version = \"40.0.0\", rod = \"DEMO_Motor.rod\" }]\n",
            false,
        )
        .unwrap();
        mit_db(|d| d.paket_importieren(&p, ecu_werkbank::db::QuellArt::User).map(|_| ())).unwrap();
        let eintrag = |quelle: &str, sammlung: &str, id: &str| {
            let k = Textkatalog::aus_text(&format!(
                "[quelle]\nname = \"{quelle}\"\nversion = \"1\"\n\n[rod_textkatalog]\n\"ASAM/{sammlung}/DEMO_Motor.rod\" = \"DEMO_Motor.rod · {sammlung} · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID {id}\"\n"
            ))
            .unwrap();
            mit_db(|d| d.textkatalog_importieren(&k).map(|_| ())).unwrap();
        };
        eintrag("Installer-Stand", "30.0.0", "123456");
        eintrag("Lokale Prüfung", "Installation", "999999");

        let mut app = App::new();
        app.dbs.teil_suche = "1K0907530AA".into();
        app.dbs.teil_adresse = "01".into();
        app.teil_nachschlagen();
        let kandidaten = match &app.dbs.teil_asam.as_ref().unwrap().2[0].1.ergebnis {
            AsamErgebnis::Mehrdeutig(k) => k.clone(),
            other => panic!("erwartet Mehrdeutig, war {other:?}"),
        };

        // Eingabefelder auf ein anderes (nie nachgeschlagenes) Gerät ändern, OHNE
        // erneut nachzuschlagen — wie wenn der Nutzer nach dem Nachschlagen
        // weitertippt, bevor er auf „Bestätigen“ klickt.
        app.dbs.teil_suche = "9Z9937081AC".into();
        app.dbs.teil_adresse = "09".into();

        // „Bestätigen“ — genau die Methode, die der Knopf aufruft.
        assert!(app.asam_knopf_bestaetigen("DEMO_Motor.rod", &kandidaten[0]));

        assert!(
            mit_db(|d| d.asam_katalog_bestaetigung_aufheben("1K0907530AA", 0x01, "DEMO_Motor.rod")).unwrap(),
            "Bestätigung muss für das nachgeschlagene Gerät (1K0907530AA/01) gespeichert sein"
        );
        assert!(
            !mit_db(|d| d.asam_katalog_bestaetigung_aufheben("9Z9937081AC", 0x09, "DEMO_Motor.rod")).unwrap(),
            "darf NICHT für die geänderten, nie nachgeschlagenen Live-Feldwerte gespeichert sein"
        );

        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// Ein Bild der Seite „Fahrzeug-Datenbank“ wie in `update`; gibt die Dauer zurück.
    fn bild(app: &mut App, ctx: &egui::Context) -> Duration {
        let t = Instant::now();
        let _ = ctx.run(Default::default(), |ctx| {
            app.hintergrund_tick(ctx);
            app.datenbank_tick(ctx);
            egui::CentralPanel::default().show(ctx, |ui| app.ui_datenbank(ui));
        });
        t.elapsed()
    }

    /// Alle Texte, die ein Bild der Seite „Fahrzeug-Datenbank“ wirklich zeichnet
    /// (ohne Abholen der Hintergrund-Aufträge), eine Zeile je Textstück.
    fn gezeichnet(app: &mut App, ctx: &egui::Context) -> String {
        fn sammeln(s: &egui::Shape, t: &mut String) {
            match s {
                egui::Shape::Text(x) => {
                    t.push_str(x.galley.text());
                    t.push('\n');
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| sammeln(s, t)),
                _ => {}
            }
        }
        let aus = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.ui_datenbank(ui));
        });
        let mut t = String::new();
        aus.shapes.iter().for_each(|s| sammeln(&s.shape, &mut t));
        t
    }

    /// Eigener Datenordner mit einer Datensicherung (ZIP), deren zwei Quellen es hier nicht mehr gibt.
    fn sicherung_mit_zwei_quellen(wurzel: &std::path::Path) -> PathBuf {
        use ecu_werkbank::db::paket::Datenpaket;
        let _ = std::fs::remove_dir_all(wurzel);
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        std::env::set_var("XDG_CONFIG_HOME", wurzel.join("config"));
        for (name, teil) in [("Syn-Paket A", "9Z9906021A"), ("Syn-Paket B", "9Z9906021B")] {
            let p = Datenpaket::aus_text(
                &format!("[quelle]\nname = \"{name}\"\nversion = \"1\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 1\nname = \"Motor\"\nteilenummer = \"{teil}\"\n"),
                false,
            )
            .unwrap();
            mit_db(|d| d.paket_importieren(&p, db::QuellArt::Community).map(|_| ())).unwrap();
        }
        std::fs::create_dir_all(wurzel.join("stick")).unwrap();
        let (zip, _) = ecu_werkbank::datensicherung::sichern(&wurzel.join("stick"), 3).unwrap();
        mit_db(|d| {
            for q in d.quellen()?.iter().filter(|q| q.name.starts_with("Syn-Paket")) {
                d.quelle_entfernen(q.id)?;
            }
            Ok(())
        })
        .unwrap();
        zip
    }

    /// Je Bild wie in `update`, bis keine Sicherung mehr gelesen und keine Quelle mehr übernommen wird.
    fn sicherung_abwarten(app: &mut App, ctx: &egui::Context) {
        let start = Instant::now();
        // ein Auftrag stößt im selben Tick den nächsten an — frei heißt also fertig
        while app.ds_inhalt_job.is_some() || app.ds_quelle_job.is_some() {
            assert!(start.elapsed() < Duration::from_secs(60), "nicht fertig: {}", app.status);
            app.datensicherung_tick(ctx);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// „Datei importieren…“ mit einer Sicherungs-ZIP: die Quellenliste samt
    /// Sammel-Übernahme erscheint im Datenbank-Reiter selbst, vorher der Lesestand.
    #[test]
    fn zip_import_zeigt_quellenliste_im_datenbank_reiter() {
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-zipliste-{}", std::process::id()));
        let zip = sicherung_mit_zwei_quellen(&wurzel);
        let ctx = egui::Context::default();
        let mut app = App::new();
        app.db_dateien_importieren(vec![zip]);
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("Sicherung wird gelesen"), "{t}");
        sicherung_abwarten(&mut app, &ctx);
        gezeichnet(&mut app, &ctx); // aufklappbare Bereiche messen sich im ersten Bild
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("Syn-Paket A") && t.contains("Syn-Paket B"), "{t}");
        assert!(t.contains("↩ übernehmen") && t.contains("⇓ Ausgewählte übernehmen (2)"), "{t}");
        assert!(t.contains("✖ schließen"), "{t}");
        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// Scheitert eine Quelle mitten in der Sammel-Übernahme, läuft der Rest
    /// weiter und der Fehler steht danach noch da — nicht nur kurz in der Statuszeile.
    #[test]
    fn fehler_in_der_sammel_uebernahme_bleibt_sichtbar() {
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-sammelfehler-{}", std::process::id()));
        let zip = sicherung_mit_zwei_quellen(&wurzel);
        let ctx = egui::Context::default();
        let mut app = App::new();
        app.db_dateien_importieren(vec![zip.clone()]);
        sicherung_abwarten(&mut app, &ctx);
        let id = |app: &App, n: &str| app.ds_inhalt.as_ref().unwrap().1.quellen.as_ref().unwrap().iter().find(|f| f.quelle.name == n).unwrap().quelle.id;
        // Stapel wie vom Knopf: erst eine Quelle, die es in der Sicherung nicht (mehr) gibt, dann B
        app.ds_auswahl_rest = vec![id(&app, "Syn-Paket B")];
        app.sicherung_quelle_uebernehmen(zip, 9999, false);
        sicherung_abwarten(&mut app, &ctx);
        assert!(mit_db(|d| d.quellen()).unwrap().iter().any(|q| q.name == "Syn-Paket B"), "Rest des Stapels läuft weiter: {}", app.status);
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("Quelle 9999 ist nicht in der Sicherung"), "{t}");
        assert!(t.contains("Quelle „Syn-Paket B“ übernommen"), "{t}");
        assert!(t.contains("1 erledigt, 1 fehlgeschlagen"), "{t}");
        // auch nach dem Schließen der Ansicht
        app.ds_inhalt = None;
        assert!(gezeichnet(&mut app, &ctx).contains("Quelle 9999 ist nicht in der Sicherung"));
        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// Eine unlesbare ZIP in der Mehrfachauswahl hält die übrigen nicht auf.
    #[test]
    fn unlesbare_zip_blockiert_die_warteschlange_nicht() {
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-zipkaputt-{}", std::process::id()));
        let zip = sicherung_mit_zwei_quellen(&wurzel);
        let kaputt: Vec<PathBuf> = ["kaputt1.zip", "kaputt2.zip", "kaputt3.zip"].iter().map(|n| wurzel.join(n)).collect();
        for k in &kaputt {
            std::fs::write(k, b"kein zip").unwrap();
        }
        let ctx = egui::Context::default();
        let mut app = App::new();
        app.db_dateien_importieren(vec![kaputt[0].clone(), kaputt[1].clone(), zip.clone(), kaputt[2].clone()]);
        sicherung_abwarten(&mut app, &ctx);
        assert_eq!(app.ds_inhalt.as_ref().map(|(z, _)| z), Some(&zip), "{}", app.status);
        assert_eq!(app.dbs.zip_warteschlange, [kaputt[2].clone()], "nach einer lesbaren wartet der Rest auf „schließen“");
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("kaputt1.zip") && t.contains("kaputt2.zip"), "{t}");
        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// Kleiner externer Katalog: Export 1 „GROSS“ mit `zeilen` Zeilen (jede mit
    /// einem Hinweis auf Export 2), dazu ein offener Abschnitt ohne Zeilen.
    fn katalog_datei(pfad: &std::path::Path, zeilen: u32) {
        let _ = std::fs::remove_file(pfad);
        let c = rusqlite::Connection::open(pfad).unwrap();
        c.execute_batch(
            r#"CREATE TABLE zeile (id INTEGER PRIMARY KEY, export_id INTEGER, abschnitt TEXT, nummer TEXT, kennung TEXT, rohtext TEXT, felder TEXT);
               CREATE INDEX zeile_export ON zeile(export_id, abschnitt, nummer);
               CREATE TABLE export (id INTEGER PRIMARY KEY, datei TEXT, bereich TEXT, name TEXT, format TEXT, datensatz_id TEXT, kopfzeile TEXT, rohspalte INTEGER);
               CREATE TABLE rod_status (export_id INTEGER, abschnitt TEXT, status TEXT, belege TEXT);
               CREATE TABLE rod_alias (alias TEXT, ziel_export_id INTEGER);
               CREATE TABLE katalogregel (id INTEGER PRIMARY KEY, export_id INTEGER, abschnitt TEXT, feld INTEGER, ziel_export_id INTEGER, ziel_abschnitt TEXT, werte INTEGER, treffer INTEGER);
               CREATE TABLE katalogtreffer (regel_id INTEGER, zeile_id INTEGER, ziel_zeile_id INTEGER, PRIMARY KEY (regel_id, zeile_id));
               CREATE INDEX katalogtreffer_quelle ON katalogtreffer(zeile_id);
               CREATE VIRTUAL TABLE suche USING fts5(rohtext, content='zeile', content_rowid='id');
               INSERT INTO export VALUES (1, 'GROSS.csv', '.', 'GROSS', 'ROD', '1', '["Abschnitt","Feld 2","Rohtext"]', 2), (2, 'TEXTE.csv', '.', 'TEXTE', 'ROD', '2', '["Abschnitt","Feld 2","Rohtext"]', 2);
               INSERT INTO rod_status VALUES (1, 'MWB', 'Klartext vorhanden', '{}'), (1, 'DTC', 'Inhalt offen', '{}');
               INSERT INTO katalogregel VALUES (1, 1, 'MWB', 12, 2, 'TXT', 10, 9);
               INSERT INTO zeile VALUES (1000000, 2, 'TXT', '1', '98291', '98291,Syn-Klartext', '["TXT","Syn-Klartext"]');"#,
        )
        .unwrap();
        c.execute("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1) INSERT INTO zeile SELECT i, 1, 'MWB', i, 'K' || i, 'Rohzeile ' || i || '.', '[]' FROM n", [zeilen]).unwrap();
        c.execute_batch("INSERT INTO katalogtreffer SELECT 1, id, 1000000 FROM zeile WHERE export_id = 1; INSERT INTO suche(suche) VALUES ('rebuild');").unwrap();
    }

    /// Zusätzliche Tabellen für das Addendum (2027-01-02) auf eine bestehende
    /// `katalog_datei()`-Fixture aufgesetzt: `original_txt` (ein gzip-Blob für
    /// Export 1 „GROSS"), `quellendokument` (ein Referenzdokument) und
    /// `uds_beleg` (zwei Zeilen zur DID 0286 mit unterschiedlichem Kontext —
    /// wie die beiden echten Zeilen „ODIS-Fehlerumgebungsdaten, 1 Byte").
    fn katalog_datei_addendum(pfad: &std::path::Path) {
        /// `gzip.compress(b"Zeile 1\nZeile 2\n", mtime=0)` (Python).
        const GZIP_BEISPIEL: &[u8] = &[31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 139, 74, 205, 204, 73, 85, 48, 228, 138, 2, 211, 70, 92, 0, 194, 146, 25, 100, 16, 0, 0, 0];
        let c = rusqlite::Connection::open(pfad).unwrap();
        c.execute_batch(
            "CREATE TABLE original_txt (datei TEXT PRIMARY KEY, export_id INTEGER, gzip_bytes BLOB NOT NULL);
             CREATE TABLE quellendokument (name TEXT PRIMARY KEY, format TEXT NOT NULL, inhalt BLOB NOT NULL);
             CREATE TABLE uds_beleg (signal TEXT NOT NULL, vcds_kennung TEXT NOT NULL, did TEXT NOT NULL, kontext TEXT NOT NULL, nutzdaten TEXT NOT NULL, wert TEXT NOT NULL, einheit TEXT NOT NULL, faktor TEXT NOT NULL, quelle TEXT NOT NULL);
             INSERT INTO uds_beleg VALUES
                ('Spannung Klemme 30', '', '0286', 'ODIS-Fehlerumgebungsdaten, 1 Byte', '8E', '14.2', 'V', '0.1', 'q1'),
                ('Spannung Klemme 30', '', '0286', 'ODIS-Fehlerumgebungsdaten, 1 Byte', '91', '14.5', 'V', '0.1', 'q2'),
                ('Spannung Klemme 30', '', '0286', 'Lesebefehl für VW e-up', '', '', '', '', 'q3');",
        )
        .unwrap();
        c.execute("INSERT INTO original_txt (datei, export_id, gzip_bytes) VALUES ('GROSS.txt', 1, ?1)", [GZIP_BEISPIEL]).unwrap();
        c.execute("INSERT INTO quellendokument (name, format, inhalt) VALUES ('hinweise.md', 'MD', ?1)", [b"Testinhalt fuer das Referenzdokument".as_slice()]).unwrap();
    }

    /// Addendum (2027-01-02): „Quelltext anzeigen" für Originaltext und
    /// Referenzdokument (beide erst nach Klick, im Hintergrund geladen), sowie
    /// `uds_beleg` gruppiert nach Kontext — zwei Belege mit demselben Kontext
    /// dürfen nicht zu einem zusammengefasst werden.
    #[test]
    fn katalog_quelltext_referenzdokumente_und_uds_belege_in_der_oberflaeche() {
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-katalogaddendum-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::fs::create_dir_all(&wurzel).unwrap();
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let pfad = wurzel.join("katalog.sqlite3");
        katalog_datei(&pfad, 5);
        katalog_datei_addendum(&pfad);
        mit_db(|d| d.katalog_registrieren(&pfad, "Syn-Katalog")).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new();
        bild(&mut app, &ctx);

        // Referenzdokumente: Block sichtbar, Inhalt erst nach Klick (Hintergrund)
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("Referenzdokumente"), "{t}");
        assert!(!t.contains("Testinhalt"), "Inhalt darf nicht automatisch geladen sein: {t}");
        app.dbs.katalog_doc_gewaehlt = "hinweise.md".into();
        app.katalog_doc_anzeigen(pfad.clone(), "hinweise.md".into());
        bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_doc_job.is_none());
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("Testinhalt fuer das Referenzdokument"), "{t}");

        // Originaltext eines Exports: Knopf nur sichtbar/aktiv für den Export mit original_txt.
        // `ui_db_katalog_ansicht` wird nur nach einer Suche gezeichnet (siehe
        // `ui_db_katalog_extern`), daher erst wie im Vorbild-Test suchen.
        app.katalog_ext_suchen(pfad.clone(), db::katalog_extern::KatalogFilter { datei: "GROSS.csv".into(), ..Default::default() }, 0);
        bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_such_job.is_none());
        app.katalog_ext_oeffnen(pfad.clone(), 1, KatalogEinstieg::Seite(0));
        bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_ansicht_job.is_none());
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("Quelltext anzeigen"), "{t}");
        assert!(!t.contains("Zeile 1"), "Originaltext darf nicht automatisch geladen sein: {t}");
        app.katalog_original_txt_anzeigen(pfad.clone(), "GROSS.txt".into());
        bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_original_txt_job.is_none());
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("Zeile 1") && t.contains("Zeile 2"), "{t}");

        // UDS-Belege: DID 0286 liefert drei Zeilen, gruppiert in zwei Kontexte;
        // die beiden Zeilen mit gleichem Kontext bleiben beide sichtbar.
        app.dbs.katalog_uds_did = "0286".into();
        app.katalog_uds_suchen(&pfad);
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("ODIS-Fehlerumgebungsdaten, 1 Byte"), "{t}");
        assert!(t.contains("Lesebefehl für VW e-up"), "{t}");
        let Some(Ok(gruppen)) = &app.dbs.katalog_uds_ergebnis else { panic!("{}", app.status) };
        assert_eq!(gruppen.len(), 2, "{gruppen:?}");
        let odis = &gruppen.iter().find(|(k, _)| k == "ODIS-Fehlerumgebungsdaten, 1 Byte").unwrap().1;
        assert_eq!(odis.len(), 2, "beide Belege mit diesem Kontext müssen erhalten bleiben: {odis:?}");

        // numerischer DID-Abgleich: "286" ohne führende Null findet dieselben Zeilen
        app.dbs.katalog_uds_did = "286".into();
        app.katalog_uds_suchen(&pfad);
        let Some(Ok(gruppen2)) = &app.dbs.katalog_uds_ergebnis else { panic!("{}", app.status) };
        assert_eq!(gruppen2.len(), 2);

        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// N2 (Review): `katalog_ext_leeren` (neue Suche, Katalogwechsel) muss auch
    /// den Addendum-Stand zurücksetzen (Referenzdokument-Text/-Auftrag,
    /// UDS-Ergebnis) — sonst zeigt die Oberfläche nach einem Wechsel noch die
    /// Werte des vorherigen Katalogs, bis neu geklickt wird.
    #[test]
    fn katalog_ext_leeren_setzt_auch_doc_text_und_uds_ergebnis_zurueck() {
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-katalogleeren-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::fs::create_dir_all(&wurzel).unwrap();
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let pfad = wurzel.join("katalog.sqlite3");
        katalog_datei(&pfad, 5);
        katalog_datei_addendum(&pfad);
        mit_db(|d| d.katalog_registrieren(&pfad, "Syn-Katalog")).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new();
        bild(&mut app, &ctx);

        app.katalog_doc_anzeigen(pfad.clone(), "hinweise.md".into());
        bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_doc_job.is_none());
        assert!(app.dbs.katalog_doc_text.is_some(), "Vorbedingung: Dokument geladen");

        app.dbs.katalog_uds_did = "0286".into();
        app.katalog_uds_suchen(&pfad);
        assert!(app.dbs.katalog_uds_ergebnis.is_some(), "Vorbedingung: UDS-Ergebnis vorhanden");

        app.katalog_ext_leeren();
        assert!(app.dbs.katalog_doc_text.is_none(), "Referenzdokument-Text muss nach katalog_ext_leeren verschwinden");
        assert!(app.dbs.katalog_doc_job.is_none());
        assert!(app.dbs.katalog_uds_ergebnis.is_none(), "UDS-Ergebnis muss nach katalog_ext_leeren verschwinden");

        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// Detailansicht eines großen Exports: im Hintergrund geladen (das Bild nach
    /// dem Klick zeigt nur den Ladestand), und nur eine Seite mit ihren Hinweisen.
    #[test]
    fn katalogansicht_laedt_im_hintergrund_und_nur_eine_seite() {
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-katalogansicht-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::fs::create_dir_all(&wurzel).unwrap();
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let pfad = wurzel.join("katalog.sqlite3");
        katalog_datei(&pfad, 1050);
        mit_db(|d| d.katalog_registrieren(&pfad, "Syn-Katalog")).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new();
        bild(&mut app, &ctx);
        // Teilenummern-artige Eingabe: kein SQL-Fehler, sondern „Keine Treffer.“
        app.katalog_ext_suchen(pfad.clone(), db::katalog_extern::KatalogFilter { freitext: "04E-906".into(), ..Default::default() }, 0);
        assert!(app.dbs.katalog_ext_ergebnis.is_none());
        assert!(gezeichnet(&mut app, &ctx).contains("Katalog wird durchsucht"));
        bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_such_job.is_none());
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("Keine Treffer."), "{t}");
        app.katalog_ext_suchen(pfad.clone(), db::katalog_extern::KatalogFilter { datei: "GROSS.csv".into(), ..Default::default() }, 0);
        bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_such_job.is_none());

        // Klick auf Zeile 450: Seite 3 (401–600)
        app.katalog_ext_oeffnen(pfad.clone(), 1, KatalogEinstieg::Zeile(450));
        assert!(app.dbs.katalog_ext_details.is_none(), "nichts auf dem Oberflächen-Thread berechnet");
        assert!(gezeichnet(&mut app, &ctx).contains("Ansicht wird geladen"));
        bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_ansicht_job.is_none());
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("Seite 3 von 6 (1050 Zeilen)"), "{t}");
        let Some(Ok(a)) = &app.dbs.katalog_ext_details else { panic!("{}", app.status) };
        assert_eq!(a.zeilen.len(), KATALOG_SEITE as usize, "nur eine Seite geladen");
        assert!(a.zeilen.iter().any(|z| z.zeile.id == 450 && z.bezuege.len() == 1));
        // blättern: letzte Seite, mit Hinweis im Bild
        app.katalog_ext_oeffnen(pfad.clone(), 1, KatalogEinstieg::Seite(5));
        assert!(app.dbs.katalog_ext_details.is_some(), "beim Blättern bleibt die alte Seite stehen");
        bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_ansicht_job.is_none());
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("Seite 6 von 6") && t.contains("Rohzeile 1001."), "{t}");
        assert!(t.contains("Feld 12: „Syn-Klartext“ (TEXTE) — nur Hinweis, 9 von 10 Treffern"), "{t}");

        // Status „Inhalt offen“: die betroffene Datei statt einer leeren Liste
        app.katalog_ext_suchen(pfad.clone(), db::katalog_extern::KatalogFilter { status: "Inhalt offen".into(), ..Default::default() }, 0);
        bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_such_job.is_none());
        let t = gezeichnet(&mut app, &ctx);
        assert!(t.contains("GROSS (GROSS.csv) — Abschnitt DTC: Inhalt offen"), "{t}");
        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// Gegen die echte Katalogdatei (`VAG_WERKBANK_TESTDATEN`): der größte
    /// Export (RM, über 265 000 Zeilen) hält die Oberfläche nicht auf.
    #[test]
    fn echter_katalog_groesster_export_blockiert_nicht() {
        let Some(pfad) = std::env::var("VAG_WERKBANK_TESTDATEN").ok().map(|o| PathBuf::from(o).join("testdaten-diagnosekatalog.sqlite3")).filter(|p| p.exists()) else {
            eprintln!("VAG_WERKBANK_TESTDATEN nicht gesetzt oder Datei fehlt — Test übersprungen.");
            return;
        };
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-katalogecht-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        mit_db(|d| d.katalog_registrieren(&pfad, "Testdaten")).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new();
        bild(&mut app, &ctx);
        for (datei, status) in [("RM.csv", ""), ("", "Klartext im Export vorhanden"), ("", "Inhalt offen")] {
            app.katalog_ext_suchen(pfad.clone(), db::katalog_extern::KatalogFilter { datei: datei.into(), status: status.into(), ..Default::default() }, 0);
            let (n, max, ges) = bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_such_job.is_none());
            eprintln!("Suche „{datei}{status}“: {ges:?}, {n} Bilder, längstes {max:?}");
            assert!(max < Duration::from_secs(1), "{max:?}");
            let Some(Ok(e)) = &app.dbs.katalog_ext_ergebnis else { panic!("Suche gescheitert") };
            assert!(e.anzahl() > 0);
        }
        let erste = db::katalog_extern::suche(&pfad, &db::katalog_extern::KatalogFilter { datei: "RM.csv".into(), ..Default::default() }, 0, 1).unwrap().remove(0);
        for (einstieg, nr) in [(KatalogEinstieg::Zeile(erste.id + 150_000), 751), (KatalogEinstieg::Seite(1325), 1326)] {
            app.katalog_ext_oeffnen(pfad.clone(), erste.export_id, einstieg);
            let (n, max, ges) = bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_ansicht_job.is_none());
            eprintln!("RM, Seite {nr}: {ges:?}, {n} Bilder, längstes {max:?}");
            assert!(max < Duration::from_secs(1), "{max:?}");
            let t = gezeichnet(&mut app, &ctx);
            assert!(t.contains(&format!("Seite {nr} von 1326 (265193 Zeilen)")), "{t}");
        }
        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// N1 (Review): der entpackte Originaltext des größten Exports (RM, real
    /// gemessen ~12,9 MB entpackt) darf das erste Bild nicht mehr wie bisher
    /// (~1,9 s, ganzer Text in einem einzigen `TextEdit`) blockieren — Zeilen
    /// werden nur noch sichtbar gezeichnet (`ScrollArea::show_rows`).
    #[test]
    fn echter_originaltext_blockiert_nicht() {
        let Some(pfad) = std::env::var("VAG_WERKBANK_TESTDATEN").ok().map(|o| PathBuf::from(o).join("testdaten-diagnosekatalog.sqlite3")).filter(|p| p.exists()) else {
            eprintln!("VAG_WERKBANK_TESTDATEN nicht gesetzt oder Datei fehlt — Test übersprungen.");
            return;
        };
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-katalogoriginaltext-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        mit_db(|d| d.katalog_registrieren(&pfad, "Testdaten")).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new();
        bild(&mut app, &ctx);
        let erste = db::katalog_extern::suche(&pfad, &db::katalog_extern::KatalogFilter { datei: "RM.csv".into(), ..Default::default() }, 0, 1).unwrap().remove(0);
        let details = db::katalog_extern::export_details(&pfad, erste.export_id).unwrap();
        let original_txt_datei = details.original_txt_datei.clone().expect("RM hat einen Originaltext");
        // Erst suchen (sonst bleibt `katalog_ext_ergebnis` None und
        // `ui_db_katalog_extern` zeichnet `ui_db_katalog_ansicht` gar nicht erst,
        // siehe `katalogansicht_laedt_im_hintergrund_und_nur_eine_seite`), dann
        // die Detailansicht öffnen.
        app.katalog_ext_suchen(pfad.clone(), db::katalog_extern::KatalogFilter { datei: "RM.csv".into(), ..Default::default() }, 0);
        bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_such_job.is_none());
        app.katalog_ext_oeffnen(pfad.clone(), erste.export_id, KatalogEinstieg::Seite(0));
        bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_ansicht_job.is_none());
        app.katalog_original_txt_anzeigen(pfad.clone(), original_txt_datei);
        let (n, max, ges) = bilder_bis(&mut app, &ctx, |a| a.dbs.katalog_original_txt_job.is_none());
        eprintln!("RM-Originaltext: {ges:?}, {n} Bilder, längstes {max:?}");
        assert!(max < Duration::from_secs(1), "{max:?}");
        let Some(Ok(t)) = &app.dbs.katalog_original_txt else { panic!("{}", app.status) };
        assert!(t.text.len() > 1_000_000, "RM.txt sollte mehrere MB groß sein: {} Bytes", t.text.len());
        assert!(t.zeilen.len() > 100_000, "RM.txt sollte mehrere hunderttausend Zeilen haben: {}", t.zeilen.len());
        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// N1 (Review), synthetisch (ohne Echtdatei): von einem mehrere-MB-großen,
    /// bereits geladenen Text wird nur ein kleiner Ausschnitt der Zeilen
    /// tatsächlich gezeichnet — nicht der ganze Text in einem Stück.
    #[test]
    fn riesiger_quelltext_zeichnet_nur_sichtbare_zeilen() {
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-katalogriesentext-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::fs::create_dir_all(&wurzel).unwrap();
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let pfad = wurzel.join("katalog.sqlite3");
        katalog_datei(&pfad, 5);
        katalog_datei_addendum(&pfad);
        mit_db(|d| d.katalog_registrieren(&pfad, "Syn-Katalog")).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new();
        bild(&mut app, &ctx);
        assert_eq!(app.dbs.katalog_doc_gewaehlt, "hinweise.md", "einziges Referenzdokument der Fixture");

        // 200 000 kurze, eindeutig nummerierte Zeilen (~2 MB) — direkt als
        // „bereits geladen" eingesetzt, ohne den echten Hintergrund-Auftrag:
        // dieser Test prüft nur das Zeichnen, nicht das Laden (das prüft
        // `echter_originaltext_blockiert_nicht` gegen die echte Datei).
        let gesamt = 200_000usize;
        let riesig: String = (0..gesamt).map(|i| format!("ZEILE{i:06}\n")).collect();
        app.dbs.katalog_doc_text = Some(Ok(KatalogGrosstext::neu("hinweise.md".to_string(), riesig)));

        let d = bild(&mut app, &ctx);
        assert!(d < Duration::from_millis(500), "erstes Bild mit großem Text zu langsam: {d:?}");
        let t = gezeichnet(&mut app, &ctx);
        let gezeichnete = t.matches("ZEILE").count();
        assert!(gezeichnete > 0 && gezeichnete < gesamt / 10, "sollte nur einen Bruchteil der {gesamt} Zeilen zeichnen, waren es {gezeichnete}");
        assert!(!t.contains("ZEILE199999"), "letzte Zeile darf ohne Scrollen nicht gezeichnet sein: {t}");

        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// Bilder zeichnen, bis `fertig` gilt; (Anzahl Bilder, längstes Bild, Gesamtdauer).
    fn bilder_bis(app: &mut App, ctx: &egui::Context, fertig: impl Fn(&App) -> bool) -> (usize, Duration, Duration) {
        let start = Instant::now();
        let (mut n, mut max) = (0, Duration::ZERO);
        while !fertig(app) {
            assert!(start.elapsed() < Duration::from_secs(300), "nicht fertig: {}", app.status);
            max = max.max(bild(app, ctx));
            n += 1;
            std::thread::sleep(Duration::from_millis(16));
        }
        (n, max, start.elapsed())
    }

    /// Ergebnis des laufenden Datenbank-Auftrags abwarten, OHNE es anzuwenden.
    fn auftrag_abwarten(app: &mut App) -> Box<dyn FnOnce(&mut App) + Send> {
        let a = app.dbs.auftrag.take().expect("Auftrag läuft");
        a.rx.recv_timeout(Duration::from_secs(60)).expect("Auftrag fertig")
    }

    /// Priorität 0: Vorschau und Übernahme brauchen die gemeinsame Verbindung der
    /// Oberfläche nicht (der Test hält sie die ganze Zeit gesperrt), zeigen ihren
    /// Arbeitsstand, ersetzen beim zweiten Mal dieselben Quellen und übernehmen
    /// eine nach der Vorschau geänderte Datei nicht.
    #[test]
    fn import_ohne_gemeinsame_sperre() {
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-dbimp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::fs::create_dir_all(&wurzel).unwrap();
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let paket = wurzel.join("paket.toml");
        let katalog = wurzel.join("katalog.toml");
        std::fs::write(&paket, "[quelle]\nname = \"Syn Paket\"\nnur_lokal = true\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 0x09\nname = \"Bordnetz\"\nteilenummer = \"9Z0937000\"\nanpassung = [{ kanal = 23, name = \"Synthetischer Kanal\" }]\n").unwrap();
        std::fs::write(&katalog, "[quelle]\nname = \"Syn Katalog\"\n[code_drv]\n\"00000004\" = \"Synthetischer Code\"\n").unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new();
        // Oberfläche ist schon gestartet: gemeinsame Verbindung offen
        mit_db(|d| d.quellen()).unwrap();
        for runde in 0..2 {
            // Vorschau, während die gemeinsame Verbindung gesperrt ist
            let e = mit_db(|_| {
                app.db_dateien_importieren(vec![paket.clone(), katalog.clone()]);
                assert!(app.dbs.auftrag.is_some());
                // zweiter Aufruf während der Arbeit: nicht doppelt
                app.db_dateien_importieren(vec![paket.clone()]);
                assert!(app.status.contains("läuft noch"), "{}", app.status);
                Ok(auftrag_abwarten(&mut app))
            })
            .unwrap();
            e(&mut app);
            let v = app.dbs.vorschau.take().unwrap();
            assert_eq!(v.dateien.len(), 2);
            for (_, r) in &v.dateien {
                let r = r.as_ref().unwrap();
                assert_eq!(r.ersetzt.is_some(), runde == 1, "zweite Runde ersetzt die Quelle");
            }
            // Vergleich je Steuergerät: erste Runde neu, zweite unverändert
            let vg = v.dateien[0].1.as_ref().unwrap().vergleich.clone().unwrap().unwrap();
            assert_eq!((vg.geraete.len(), vg.unveraendert), if runde == 0 { (1, 0) } else { (0, 1) }, "{vg:#?}");
            // Übernahme, ebenfalls bei gesperrter gemeinsamer Verbindung
            let e = mit_db(|_| {
                app.db_dateien_uebernehmen(v.clone());
                Ok(auftrag_abwarten(&mut app))
            })
            .unwrap();
            e(&mut app);
            assert!(app.dbs.meldungen.iter().all(|m| m.starts_with('✓')), "{:?}", app.dbs.meldungen);
            let q = mit_db(|d| d.quellen()).unwrap();
            assert_eq!(q.len(), 2, "genau zwei Quellen nach Runde {runde}");
            assert!(q.iter().all(|q| !q.ist_teilbar()), "beide bleiben lokal");
        }
        // Arbeitsstand wird gezeigt, solange etwas läuft
        app.db_dateien_importieren(vec![katalog.clone()]);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.ui_datenbank(ui));
        });
        auftrag_abwarten(&mut app)(&mut app);
        let v = app.dbs.vorschau.take().unwrap();
        // nach der Vorschau geändert: nichts übernommen, alter Stand bleibt
        std::fs::write(&katalog, "[quelle]\nname = \"Syn Katalog\"\n[code_drv]\n\"00000004\" = \"geändert\"\n").unwrap();
        app.db_dateien_uebernehmen(v);
        auftrag_abwarten(&mut app)(&mut app);
        assert!(app.dbs.meldungen[0].starts_with('✗') && app.dbs.meldungen[0].contains("seit der Vorschau geändert"), "{:?}", app.dbs.meldungen);
        let (treffer, _) = mit_db(|d| d.katalog_suchen("4", db::textkatalog::Suchfeld::Kennung, 10)).unwrap();
        assert_eq!(treffer.len(), 1);
        assert_eq!(treffer[0].text, "Synthetischer Code");
        assert_eq!(treffer[0].kennung, "00000004", "führende Nullen bleiben");
        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// Zeitmessung im GUI-Ablauf (Werkzeuge → Fahrzeug-Datenbank → Datei importieren):
    /// `ECUWB_DATEIEN=a.toml:b.toml cargo test --release --bin ecu-werkbank-gui gui_zeitmessung -- --ignored --nocapture`
    #[test]
    #[ignore = "braucht lokale Dateien (ECUWB_DATEIEN)"]
    fn gui_zeitmessung_import() {
        let dateien: Vec<PathBuf> = std::env::var("ECUWB_DATEIEN").expect("ECUWB_DATEIEN setzen").split(':').map(PathBuf::from).collect();
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-dbzeit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let ctx = egui::Context::default();
        let mut app = App::new();
        for runde in 1..=2 {
            app.db_dateien_importieren(dateien.clone());
            let (n, max, ges) = bilder_bis(&mut app, &ctx, |a| a.dbs.vorschau.is_some());
            eprintln!("Runde {runde} Vorschau:   {n:>4} Bilder, längstes {:>6.0} ms, gesamt {:>6.0} ms", max.as_secs_f64() * 1e3, ges.as_secs_f64() * 1e3);
            let v = app.dbs.vorschau.take().unwrap();
            assert!(v.dateien.iter().all(|(_, r)| r.is_ok()), "Vorschau ok");
            app.dbs.meldungen.clear();
            app.db_dateien_uebernehmen(v);
            let (n, max, ges) = bilder_bis(&mut app, &ctx, |a| !a.dbs.meldungen.is_empty());
            eprintln!("Runde {runde} Übernahme:  {n:>4} Bilder, längstes {:>6.0} ms, gesamt {:>6.0} ms  {:?}", max.as_secs_f64() * 1e3, ges.as_secs_f64() * 1e3, app.dbs.meldungen);
        }
        let mut t = Duration::ZERO;
        for _ in 0..20 {
            t = t.max(bild(&mut app, &ctx));
        }
        eprintln!("Ruhe mit Daten: längstes Bild {:>6.0} ms", t.as_secs_f64() * 1e3);
        let _ = std::fs::remove_dir_all(&wurzel);
    }
}
