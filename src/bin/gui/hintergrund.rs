//! GUI: Bus-Arbeit im Hintergrund.
//!
//! Alles, was mit dem Auto spricht, läuft über **einen** Arbeiter-Thread.
//! Die Aufträge werden der Reihe nach erledigt — nie zwei gleichzeitig auf
//! dem Bus. Eigene Diagnose-Threads (Suchlauf, Messwertblöcke, Notfall …)
//! belegen den Adapter mit `bus_belegen`; der Arbeiter belegt ihn je Auftrag
//! ebenso ([`ecu_werkbank::bussperre`]). Der Zeichen-Thread bleibt frei: das
//! Fenster friert nicht ein, wenn ein Steuergerät langsam oder gar nicht antwortet.
//!
//! Wechsel von Fahrzeug oder Verbindung (`verbindung_nr`, je Bild geprüft):
//! - wartende Aufträge prüfen den Stand **unmittelbar vor** dem ersten
//!   Buszugriff (auch nach dem Warten auf die Adapter-Sperre) und starten
//!   dann gar nicht — es wird nichts gesendet ([`bewacht`]);
//! - schon laufende Leseaufträge: Ergebnis wird verworfen;
//! - schon begonnene Schreibvorgänge laufen zu Ende, ihr Ergebnis wird mit
//!   Hinweis gemeldet (nie still verschluckt);
//! - eigene Diagnose-Threads werden verworfen, offene Live-Kanäle (TP 2.0)
//!   geschlossen und Live-Abfragen angehalten.
//!
//! Ein Auftrag besteht aus zwei Teilen:
//! 1. `arbeit` läuft im Hintergrund (Bus, kein Zugriff auf die App),
//! 2. ihr Ergebnis ist eine Funktion, die danach im Zeichen-Thread die App
//!    aktualisiert (Texte, Listen, Status).
//!
//! ```ignore
//! let be = self.backend();
//! self.im_hintergrund(tr!("Fehler lesen"), move || {
//!     let r = lese(&be);                 // Hintergrund
//!     Box::new(move |app: &mut App| {    // danach im Zeichen-Thread
//!         app.zeilen = r;
//!     })
//! });
//! ```

use super::*;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

/// Was nach der Bus-Arbeit im Zeichen-Thread an der App geändert wird.
pub(super) type Ergebnis<T = App> = Box<dyn FnOnce(&mut T) + Send>;

type Arbeit<T> = Box<dyn FnOnce() -> Ergebnis<T> + Send>;

/// Der Arbeiter-Thread und die Liste der wartenden Aufträge (Texte für die Anzeige).
pub(super) struct BusArbeiter<T: 'static = App> {
    auftraege: Option<mpsc::Sender<Arbeit<T>>>,
    ergebnisse: Option<mpsc::Receiver<Ergebnis<T>>>,
    /// Wartende/laufende Aufträge in Reihenfolge; der erste läuft gerade.
    pub(super) wartend: Vec<String>,
}

impl<T: 'static> Default for BusArbeiter<T> {
    fn default() -> Self {
        Self { auftraege: None, ergebnisse: None, wartend: Vec::new() }
    }
}

/// Ergebnis eines Einreihen-Versuchs.
#[derive(Debug, PartialEq)]
pub(super) enum Eingereiht {
    Ja,
    LaeuftSchon,
    ArbeiterTot,
}

impl<T: 'static> BusArbeiter<T> {
    /// Thread beim ersten Auftrag starten.
    fn sender(&mut self, fehler: fn(String) -> Ergebnis<T>) -> &mpsc::Sender<Arbeit<T>> {
        if self.auftraege.is_none() {
            let (atx, arx) = mpsc::channel::<Arbeit<T>>();
            let (etx, erx) = mpsc::channel::<Ergebnis<T>>();
            std::thread::Builder::new()
                .name("bus-arbeiter".into())
                .stack_size(STAPEL)
                .spawn(move || {
                    for arbeit in arx {
                        // Ein Fehler (panic) in einem Auftrag darf den Arbeiter nicht beenden,
                        // sonst hinge jeder weitere Auftrag für immer.
                        let e = std::panic::catch_unwind(std::panic::AssertUnwindSafe(arbeit)).unwrap_or_else(|p| {
                            let grund = p
                                .downcast_ref::<&str>()
                                .map(|s| s.to_string())
                                .or_else(|| p.downcast_ref::<String>().cloned())
                                .unwrap_or_default();
                            fehler(grund)
                        });
                        if etx.send(e).is_err() {
                            break; // Fenster geschlossen
                        }
                    }
                })
                .expect("Thread starten");
            self.auftraege = Some(atx);
            self.ergebnisse = Some(erx);
        }
        self.auftraege.as_ref().expect("gerade gesetzt")
    }

    /// Auftrag anhängen. Gleicher Text, der schon wartet → nicht doppelt (Doppelklick).
    pub(super) fn einreihen(&mut self, text: String, arbeit: Arbeit<T>, fehler: fn(String) -> Ergebnis<T>) -> Eingereiht {
        if self.wartend.contains(&text) {
            return Eingereiht::LaeuftSchon;
        }
        if self.sender(fehler).send(arbeit).is_err() {
            return Eingereiht::ArbeiterTot;
        }
        self.wartend.push(text);
        Eingereiht::Ja
    }

    /// Fertige Ergebnisse abholen (in Reihenfolge) und aus der Warteliste nehmen.
    pub(super) fn abholen(&mut self) -> Vec<Ergebnis<T>> {
        let mut fertig = Vec::new();
        if let Some(rx) = &self.ergebnisse {
            while let Ok(e) = rx.try_recv() {
                fertig.push(e);
            }
        }
        let n = fertig.len().min(self.wartend.len());
        self.wartend.drain(..n);
        fertig
    }

    /// Text des gerade laufenden Auftrags.
    pub(super) fn aktuell(&self) -> Option<&str> {
        self.wartend.first().map(String::as_str)
    }
}

fn interner_fehler(grund: String) -> Ergebnis {
    Box::new(move |app: &mut App| app.status = tr!("Interner Fehler im Hintergrund: {a}", a = grund))
}

/// Welche Adapter ein Auftrag des Arbeiters belegt.
#[derive(Clone, Copy, PartialEq)]
enum Belegung {
    /// den eingestellten Adapter
    Adapter,
    /// alle (automatische Erkennung über alle Netzwerkkarten/CAN-Schnittstellen)
    Alle,
}

/// Art eines Auftrags des Arbeiters.
#[derive(Clone, Copy, PartialEq)]
enum Art {
    /// liest; meldet in der Statuszeile
    Lesen,
    /// liest; Statuszeile bleibt (Live-Takte)
    Still,
    /// schreibt ins Steuergerät: ein begonnener Vorgang meldet sein Ergebnis immer
    Schreiben,
}

/// Wie ein Auftrag ausgegangen ist (siehe [`bewacht`]).
enum Ausgang<R> {
    /// Adapter belegt — nicht gestartet, nichts gesendet
    Belegt(anyhow::Error),
    /// Fahrzeug oder Verbindung inzwischen gewechselt — nicht gestartet, nichts gesendet
    Veraltet,
    /// gelaufen
    Gelaufen(R),
}

/// Adapter belegen und `arbeit` nur ausführen, wenn der Stand (`stand`) noch
/// derselbe ist wie beim Einreihen (`nr`) — geprüft vor dem Warten auf die
/// Sperre **und** danach, unmittelbar vor dem ersten Buszugriff.
fn bewacht<R>(be: &Backend, belegung: Belegung, name: &str, nr: u64, stand: &AtomicU64, arbeit: impl FnOnce() -> R) -> Ausgang<R> {
    use ecu_werkbank::bussperre as bs;
    if stand.load(AtomicOrdering::SeqCst) != nr {
        return Ausgang::Veraltet;
    }
    // kurz warten: eine laufende automatische Erkennung ist gleich fertig
    let sperre = match belegung {
        Belegung::Adapter => bs::belegen_warten(be, name, std::time::Duration::from_secs(3)),
        Belegung::Alle => bs::alle_belegen(name),
    };
    let sperre = match sperre {
        Ok(s) => s,
        Err(e) => return Ausgang::Belegt(e),
    };
    if stand.load(AtomicOrdering::SeqCst) != nr {
        return Ausgang::Veraltet; // während des Wartens gewechselt
    }
    let r = arbeit();
    drop(sperre);
    Ausgang::Gelaufen(r)
}

/// Name der regelmäßigen automatischen Fahrzeugerkennung (kurz; darauf wird gewartet).
pub(super) fn erkennung_name() -> String {
    tr!("automatische Fahrzeugerkennung")
}

impl App {
    /// Nummer des Stands „Verbindung + Fahrzeug“. Ändert sich einer davon, steigt
    /// sie — Aufträge mit einer älteren Nummer sind veraltet. Wird je Bild
    /// aufgerufen (`hintergrund_tick`) und nach dem oberen Bereich; bei einem
    /// Wechsel wird alles zum alten Stand verworfen ([`App::bei_wechsel`]).
    pub(super) fn verbindung_nr(&mut self) -> u64 {
        self.umbenennung_uebernehmen();
        let fp = format!("{}|{}", self.backend().describe(), self.active_vehicle.as_deref().unwrap_or(""));
        if fp != self.verbindung_fp {
            let wechsel = !self.verbindung_fp.is_empty(); // nicht beim Programmstart
            self.verbindung_fp = fp;
            self.verbindung_nr += 1;
            self.stand.store(self.verbindung_nr, AtomicOrdering::SeqCst);
            if wechsel {
                self.bei_wechsel();
            }
        }
        self.verbindung_nr
    }

    /// Wurde das aktive Fahrzeug umbenannt (z. B. Kennzeichen-Ordner → VIN-Ordner
    /// beim ersten Lesen der VIN), den neuen Namen übernehmen — still, ohne
    /// Fahrzeugwechsel: es ist dasselbe Auto, laufende Abläufe bleiben gültig.
    pub(super) fn umbenennung_uebernehmen(&mut self) {
        let Some(alt) = self.active_vehicle.clone() else { return };
        let Some(neu) = ecu_werkbank::vehicle::neuer_schluessel(&alt) else { return };
        let alt_fp = format!("{}|{}", self.backend().describe(), alt);
        self.active_vehicle = Some(neu.clone());
        if self.verbindung_fp == alt_fp {
            self.verbindung_fp = format!("{}|{}", self.backend().describe(), neu);
        }
        if self.hist_vehicle == alt {
            self.hist_vehicle = neu.clone();
        }
        if let Some(b) = self.rp_before.as_mut().filter(|b| b.vehicle == alt) {
            b.vehicle = neu.clone();
        }
        if self.rp_fall_fuer.as_deref() == Some(alt.as_str()) {
            self.rp_fall_fuer = Some(neu.clone());
        }
        if self.veh_sel.as_deref() == Some(alt.as_str()) {
            self.veh_sel = Some(neu);
        }
    }

    /// Adapter für einen eigenen Diagnose-Thread belegen. Belegt → Meldung in
    /// der Statuszeile und `None` (dann nichts starten). Läuft gerade nur die
    /// kurze automatische Fahrzeugerkennung, wird bis 3 s gewartet.
    pub(super) fn bus_belegen(&mut self, auftrag: impl Into<String>) -> Option<ecu_werkbank::bussperre::Sperre> {
        use ecu_werkbank::bussperre as bs;
        let auftrag = auftrag.into();
        let be = self.backend();
        let r = match bs::belegt_von(&be) {
            Some(w) if w == erkennung_name() => bs::belegen_warten(&be, &auftrag, std::time::Duration::from_secs(3)),
            _ => bs::belegen(&be, &auftrag),
        };
        match r {
            Ok(s) => Some(s),
            Err(e) => {
                self.status = format!("{e:#}");
                None
            }
        }
    }

    /// Fahrzeug oder Verbindung wurde gewechselt: Ergebnisse laufender eigener
    /// Diagnose-Threads verwerfen, Dauer-Abfragen anhalten und offene
    /// Live-Kanäle schließen. (Die Threads geben den Adapter frei, sobald sie
    /// fertig sind; wartende Aufträge des Arbeiters starten gar nicht mehr,
    /// siehe [`bewacht`].) Begonnene Schreibvorgänge melden sich weiter.
    fn bei_wechsel(&mut self) {
        use std::sync::atomic::Ordering;
        let mut n = 0;
        let mut weg = |b: bool| n += usize::from(b);
        weg(self.fm_job.take().is_some());
        weg(self.nf_job.take().is_some());
        weg(self.erk_job.take().is_some());
        weg(self.fg_job.take().is_some());
        weg(self.si_job.take().is_some());
        weg(self.gw_vb_job.take().is_some());
        weg(self.tl_job.take().is_some());
        weg(self.kc_job.take().is_some());
        weg(self.chk_job.take().is_some());
        weg(self.bat_job.take().is_some());
        weg(self.km_job.take().is_some());
        weg(self.bk_job.take().is_some());
        weg(self.bs_job.take().is_some());
        weg(self.tp_sweep.take().is_some());
        weg(self.nr_job.take().is_some());
        weg(self.svz_job.take().is_some());
        weg(self.rp_job.take().is_some());
        weg(self.pdf_job.take().is_some());
        weg(self.sg_job.take().is_some()); // Sender weg → Stellglieddiagnose endet
        if let Some((stop, _)) = self.ge_job.take() {
            stop.store(true, Ordering::Relaxed);
            weg(true);
        }
        n += self.motor.verwerfen() + self.sk.verwerfen();
        // eine offene Schreib-Bestätigung samt Ausnahme gehört zum alten Stand
        self.bk_abbrechen();
        self.code_confirm = false;
        // Reparatur-Modus gehört zum alten Auto: Vorher-Stand und Bestätigung verwerfen
        if self.rp_before.is_some() {
            n += 1;
        }
        self.rp_verwerfen();
        // Suchlauf-Ergebnis und daran gebundene Namen gehören zum alten Auto/Adapter
        // (sonst nähme tp_teilenummer die Teilenummer des vorigen Autos)
        self.tp_found.clear();
        self.an_wissen = None;
        self.code_wissen = None;
        // offene Live-Kanäle (TP 2.0) gehören zum alten Auto/Adapter: schließen
        let kanaele = self.scope_kwp_ch.len() + usize::from(self.tp_channel.is_some());
        self.scope_kwp_ch.clear();
        self.tp_channel = None;
        let mut live = usize::from(self.tp_live) + usize::from(self.obd_live) + usize::from(self.obd_ready_live);
        (self.tp_live, self.obd_live, self.obd_ready_live) = (false, false, false);
        if self.scope_running {
            self.scope_start_stop(); // stoppt und speichert die CSV
            live += 1;
        }
        if n + kanaele + live > 0 {
            self.status = tr!(
                "Fahrzeug bzw. Verbindung gewechselt — {n} laufende Abfrage(n) verworfen, {k} Live-Kanal/Kanäle geschlossen, {l} Live-Anzeige(n) angehalten (Nr. {a}).",
                n = n,
                k = kanaele,
                l = live,
                a = self.verbindung_nr
            );
        }
    }

    /// Auftrag für den Arbeiter verpacken: Stand prüfen, Adapter belegen, Stand
    /// noch einmal prüfen, arbeiten, freigeben (siehe [`bewacht`]); ein
    /// Leseergebnis nur übernehmen, wenn Verbindung und Fahrzeug noch dieselben sind.
    fn gesperrt(&mut self, text: &str, belegung: Belegung, art: Art, arbeit: impl FnOnce() -> Ergebnis + Send + 'static) -> Arbeit<App> {
        let be = self.backend();
        let nr = self.verbindung_nr();
        let stand = self.stand.clone();
        let name = text.to_string();
        Box::new(move || -> Ergebnis {
            let still = art == Art::Still;
            match bewacht(&be, belegung, &name, nr, &stand, arbeit) {
                Ausgang::Belegt(e) => Box::new(move |app: &mut App| {
                    if !still {
                        app.status = format!("{e:#}");
                    }
                }),
                Ausgang::Veraltet => Box::new(move |app: &mut App| {
                    if !still {
                        app.status = tr!("„{a}“ nicht gestartet: Fahrzeug oder Verbindung wurde inzwischen gewechselt — nichts gesendet.", a = name);
                    }
                }),
                Ausgang::Gelaufen(ergebnis) => Box::new(move |app: &mut App| {
                    if app.verbindung_nr() == nr {
                        ergebnis(app);
                    } else if art == Art::Schreiben {
                        // der Schreibvorgang hatte schon begonnen: Ergebnis nie verschlucken
                        ergebnis(app);
                        app.status = tr!("⚠ „{a}“ hatte schon begonnen, als Fahrzeug oder Verbindung gewechselt wurde — Ergebnis für den vorherigen Stand: {b}", a = name, b = app.status);
                    } else if !still {
                        app.status = tr!("„{a}“: Ergebnis verworfen — Fahrzeug oder Verbindung wurde inzwischen gewechselt.", a = name);
                    }
                }),
            }
        })
    }

    fn einreihen_meldung(&mut self, text: String, belegung: Belegung, art: Art, arbeit: impl FnOnce() -> Ergebnis + Send + 'static) {
        let a = self.gesperrt(&text, belegung, art, arbeit);
        self.status = match self.bus.einreihen(text.clone(), a, interner_fehler) {
            Eingereiht::Ja => tr!("{a} …", a = text),
            Eingereiht::LaeuftSchon => tr!("„{a}“ läuft schon — bitte warten.", a = text),
            Eingereiht::ArbeiterTot => tr!("Hintergrund-Arbeiter läuft nicht mehr — Programm neu starten."),
        };
    }

    /// Bus-Arbeit in die Warteschlange stellen (siehe Modul-Beschreibung).
    /// Belegt den eingestellten Adapter für die Dauer des Auftrags.
    pub(super) fn im_hintergrund(&mut self, text: impl Into<String>, arbeit: impl FnOnce() -> Ergebnis + Send + 'static) {
        self.einreihen_meldung(text.into(), Belegung::Adapter, Art::Lesen, arbeit);
    }

    /// Wie `im_hintergrund`, für Aufträge, die ins Steuergerät schreiben: nach
    /// einem Wechsel startet ein wartender gar nicht; ein begonnener meldet sein
    /// Ergebnis mit Hinweis statt es zu verwerfen.
    pub(super) fn im_hintergrund_schreiben(&mut self, text: impl Into<String>, arbeit: impl FnOnce() -> Ergebnis + Send + 'static) {
        self.einreihen_meldung(text.into(), Belegung::Adapter, Art::Schreiben, arbeit);
    }

    /// Wie `im_hintergrund`, ändert aber die Statuszeile nicht (für Live-Takte).
    pub(super) fn im_hintergrund_still(&mut self, text: impl Into<String>, arbeit: impl FnOnce() -> Ergebnis + Send + 'static) {
        let text = text.into();
        let a = self.gesperrt(&text, Belegung::Adapter, Art::Still, arbeit);
        if self.bus.einreihen(text, a, interner_fehler) == Eingereiht::ArbeiterTot {
            self.status = tr!("Hintergrund-Arbeiter läuft nicht mehr — Programm neu starten.");
        }
    }

    /// Verbindungs-Prüfung (Adapter, Bitrate, Steuergeräte) im Hintergrund.
    pub(super) fn verbindung_pruefen(&mut self) {
        let be = self.backend();
        self.im_hintergrund(tr!("Verbindung prüfen"), move || {
            let r = ecu_werkbank::connect::check(&be);
            Box::new(move |app: &mut App| {
                app.con_result = Some(r);
                app.status = tr!("Verbindung geprüft.");
            })
        });
    }

    /// CAN oder DoIP automatisch erkennen und den Transport umstellen.
    pub(super) fn zugang_erkennen(&mut self) {
        // sucht auf allen Schnittstellen: belegt alle Adapter
        self.einreihen_meldung(tr!("Auto suchen (CAN und DoIP)"), Belegung::Alle, Art::Lesen, move || {
            let e = ecu_werkbank::autoerkennung::erkennen();
            Box::new(move |app: &mut App| {
                use ecu_werkbank::autoerkennung::Zugang;
                match e.vorschlag() {
                    Some(t) => {
                        match &t.zugang {
                            Zugang::Can { iface } => {
                                app.transport = "socketcan".into();
                                app.iface = iface.clone();
                            }
                            Zugang::Doip { adresse, .. } => {
                                app.transport = "doip".into();
                                app.port = adresse.clone();
                            }
                        }
                        let mehr = if e.treffer.len() > 1 { tr!(" (auch gefunden: {a})", a = e.treffer.iter().filter(|x| *x != t).map(|x| x.text()).collect::<Vec<_>>().join("; ")) } else { String::new() };
                        app.status = tr!("Erkannt: {a}{m}", a = t.text(), m = mehr);
                    }
                    None => app.status = e.hinweise.join(" "),
                }
            })
        });
    }

    /// OBD-Freeze-Frame (Umgebungsbedingungen) im Hintergrund lesen.
    pub(super) fn freeze_frame_lesen(&mut self) {
        let be = self.backend();
        self.im_hintergrund(tr!("Freeze-Frame lesen"), move || {
            let r = be.open(obd::DEFAULT_TX, obd::DEFAULT_RX).and_then(|tp| Obd::new(&*tp).freeze_frame());
            Box::new(move |app: &mut App| match r {
                Ok(f) => {
                    app.obd_freeze = Some(f);
                    app.status = tr!("Freeze-Frame gelesen.");
                }
                Err(e) => {
                    app.obd_freeze = Some(None);
                    app.status = tr!("Freeze-Frame: {e}", e = format!("{:#}", e));
                }
            })
        });
    }

    /// Läuft gerade Bus-Arbeit (oder wartet welche)?
    pub(super) fn bus_beschaeftigt(&self) -> bool {
        !self.bus.wartend.is_empty()
    }

    /// Fertige Aufträge übernehmen. Einmal je Bild aufrufen.
    pub(super) fn hintergrund_tick(&mut self, ctx: &egui::Context) {
        // Wechsel von Fahrzeug/Verbindung (auch durch Erkennung oder Ergebnisse) sofort bemerken
        self.verbindung_nr();
        let fertig = self.bus.abholen();
        // neue Ergebnisse auch zeigen, ohne dass erst die Maus bewegt wird
        if !fertig.is_empty() {
            ctx.request_repaint();
        }
        for e in fertig {
            e(self);
        }
        if self.bus_beschaeftigt() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// Anzeige in der Statuszeile, solange etwas läuft.
    pub(super) fn ui_hintergrund(&self, ui: &mut egui::Ui) {
        // Die Meldung selbst steht in `status`; hier nur Drehrad und Warteschlange.
        if let Some(t) = self.bus.aktuell() {
            ui.spinner().on_hover_text(tr!("Läuft: {a}", a = t));
            let mehr = self.bus.wartend.len() - 1;
            if mehr > 0 {
                ui.weak(tr!("(+{n} warten)", n = mehr));
            }
        }
    }
}

/// Stack der Arbeits-Threads: 8 MB wie der Hauptthread unter Linux (Rust-Standard
/// für eigene Threads sind 2 MB; Import mit Kopie und Vergleich braucht mehr).
pub(crate) const STAPEL: usize = 8 << 20;

/// Arbeits-Thread starten — für alle Threads der Oberfläche statt `std::thread::spawn`.
pub(crate) fn faden<F, T>(f: F) -> std::thread::JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    std::thread::Builder::new().stack_size(STAPEL).spawn(f).expect("Thread starten")
}

#[cfg(test)]
pub(crate) mod tests {
    /// Kein Thread der Oberfläche startet mit dem Rust-Standard (2 MB): alle über [`super::faden`]
    /// oder einen Builder mit [`super::STAPEL`].
    #[test]
    fn kein_thread_ohne_grossen_stack() {
        let wurzel = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/bin");
        let mut dateien = vec![wurzel.join("gui.rs")];
        dateien.extend(std::fs::read_dir(wurzel.join("gui")).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "rs")));
        let muster = ["thread::", "spawn("].concat();
        let treffer: Vec<String> = dateien
            .iter()
            .flat_map(|d| std::fs::read_to_string(d).unwrap().lines().filter(|z| z.contains(&muster)).map(|z| format!("{}: {}", d.display(), z.trim())).collect::<Vec<_>>())
            .collect();
        assert!(treffer.is_empty(), "Threads ohne 8 MB Stack: {treffer:#?}");
    }

    /// Ein Thread der Oberfläche hat mehr als den Rust-Standard von 2 MB Stack.
    #[test]
    fn arbeits_thread_hat_grossen_stack() {
        fn tief(n: u32) -> u64 {
            let a = std::hint::black_box([n as u8; 64 * 1024]);
            if n == 0 {
                0
            } else {
                tief(n - 1) + u64::from(a[7])
            }
        }
        // 40 Stufen à 64–128 KB (Debug-Build): über 2 MB, unter 8 MB
        assert!(super::faden(|| tief(40)).join().unwrap() > 0);
        assert_eq!(super::STAPEL, 8 << 20);
    }

    use super::*;

    fn fehler(g: String) -> Ergebnis<String> {
        Box::new(move |s: &mut String| *s = format!("FEHLER {g}"))
    }

    fn warten(b: &mut BusArbeiter<String>, s: &mut String) {
        for _ in 0..300 {
            for e in b.abholen() {
                e(s);
            }
            if b.wartend.is_empty() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("Auftrag nicht fertig geworden");
    }

    /// Schreibt über den Simulator einen Wert (zählt als Schreibanfrage).
    fn sim_schreiben(be: &Backend) -> anyhow::Result<()> {
        use ecu_werkbank::rechte::{mit_freigabe, Aktion, Ziel};
        mit_freigabe(Aktion::ServiceReset, Ziel::uds(0x7E0), be.ist_simulation(), false, |_| {
            let tp = be.open(0x7E0, 0x7E8)?;
            let u = Uds::new(&*tp);
            let _ = u.diagnostic_session(0x03);
            u.write_data_by_id(ecu_werkbank::sim::DEMO_SERVICE_DID, &[0x12, 0x34])
        })
    }

    #[test]
    fn reparaturfall_nach_neustart_fortsetzen() {
        use ecu_werkbank::reparaturfall;
        let _g = testumgebung();
        ecu_werkbank::sim::reset();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-fall-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        std::env::set_var("XDG_CONFIG_HOME", wurzel.join("config"));
        let ctx = egui::Context::default();
        let mut app = App::new();
        app.transport = "demo".into();
        let v = ecu_werkbank::vehicle::create("T-FALL 1", "", "Demo").unwrap();
        app.set_active_vehicle(Some(v.key.clone()));
        app.verbindung_nr();
        app.rp_scan(1);
        rp_abwarten(&mut app, &ctx);
        let vin = ecu_werkbank::sim::vin().to_string();
        assert!(reparaturfall::laden(&vin).is_some(), "Fall gespeichert: {}", app.status);
        app.rp_arbeiten = "Zündspule".into();
        app.rp_arbeiten_speichern();
        app.rp_loeschen();
        bus_abwarten(&mut app, &ctx);
        app.rp_probefahrt = "20 km".into();
        app.rp_probefahrt_eintragen();
        let f = reparaturfall::laden(&vin).unwrap();
        assert_eq!(f.arbeiten, "Zündspule");
        assert!(f.geloescht.is_some(), "{}", app.status);
        assert_eq!(f.probefahrten.len(), 1);

        // „Neustart“: neue App, gleiches Fahrzeug → Fall wird fortgesetzt
        let mut neu = App::new();
        neu.transport = "demo".into();
        neu.set_active_vehicle(Some(vin.clone()));
        neu.poll_repair(&ctx);
        assert!(neu.rp_before.is_some(), "{}", neu.status);
        assert_eq!(neu.rp_arbeiten, "Zündspule");
        assert!(neu.status.contains("fortgesetzt") && neu.status.contains("nachher prüfen"), "{}", neu.status);
        // anderes Fahrzeug: aus dem Speicher weg, Datei bleibt; zurück: wieder da
        let anders = ecu_werkbank::vehicle::create("T-FALL 2", "", "Demo").unwrap();
        neu.set_active_vehicle(Some(anders.key.clone()));
        neu.verbindung_nr();
        neu.poll_repair(&ctx);
        assert!(neu.rp_before.is_none());
        assert!(reparaturfall::laden(&vin).is_some());
        neu.set_active_vehicle(Some(vin.clone()));
        neu.verbindung_nr();
        neu.poll_repair(&ctx);
        assert!(neu.rp_before.is_some(), "{}", neu.status);
        // fortgesetzter Fall gibt keine Freigabe: andere VIN im Vorher-Stand → Löschen gesperrt
        let n0 = ecu_werkbank::sim::loeschanfragen();
        let echt = neu.rp_before.as_ref().unwrap().vin.clone();
        neu.rp_before.as_mut().unwrap().vin = Some("WVWZZZ1KZAW000009".into());
        neu.rp_loeschen();
        bus_abwarten(&mut neu, &ctx);
        assert_eq!(ecu_werkbank::sim::loeschanfragen(), n0);
        neu.rp_before.as_mut().unwrap().vin = echt;
        // Nachprüfung beendet den Fall
        neu.rp_scan(2);
        rp_abwarten(&mut neu, &ctx);
        assert!(neu.status.contains("Reparaturbericht gespeichert"), "{}", neu.status);
        assert!(reparaturfall::laden(&vin).is_none());
        neu.poll_repair(&ctx);
        assert!(neu.rp_before.is_none());
        // abbrechen löscht nur den Fall
        neu.rp_scan(1);
        rp_abwarten(&mut neu, &ctx);
        assert!(reparaturfall::laden(&vin).is_some());
        neu.rp_fall_abbrechen();
        assert!(reparaturfall::laden(&vin).is_none() && neu.rp_before.is_none());
        neu.poll_repair(&ctx);
        assert!(neu.rp_before.is_none());

        grundordner_setzen();
        let _ = std::fs::remove_dir_all(&wurzel);
        ecu_werkbank::sim::reset();
    }

    /// Simulator, Adapter-Sperre und Umgebungsvariablen sind prozessweit.
    static SIM_SPERRE: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Datenordner und Konfiguration auf einen eigenen Testordner — nie die echten
    /// Ordner des Nutzers (dort liegt seine Fahrzeug-Datenbank).
    pub(crate) fn grundordner_setzen() {
        let w = std::env::temp_dir().join(format!("vag-gui-test-{}", std::process::id()));
        std::env::set_var("VAG_DATA_DIR", w.join("daten"));
        std::env::set_var("XDG_CONFIG_HOME", w.join("config"));
    }

    /// Jeder Test, der Daten, Simulator oder Adapter anfasst: Sperre nehmen und
    /// den Testordner setzen (der Test darf danach einen eigenen setzen).
    pub(crate) fn testumgebung() -> std::sync::MutexGuard<'static, ()> {
        let g = SIM_SPERRE.lock().unwrap_or_else(|e| e.into_inner());
        grundordner_setzen();
        g
    }

    /// Reparatur-Auftrag der GUI abwarten und auswerten (wie je Bild).
    fn rp_abwarten(app: &mut App, ctx: &egui::Context) {
        for _ in 0..3000 {
            app.poll_repair(ctx);
            if app.rp_job.is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("Reparatur-Scan nicht fertig geworden");
    }

    /// Aufträge des Bus-Arbeiters abwarten und anwenden (wie je Bild).
    pub(crate) fn bus_abwarten(app: &mut App, ctx: &egui::Context) {
        for _ in 0..3000 {
            app.hintergrund_tick(ctx);
            if !app.bus_beschaeftigt() {
                app.hintergrund_tick(ctx);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("Hintergrund-Auftrag nicht fertig geworden");
    }

    /// Reparatur-Ablauf der GUI mit dem Demo-Simulator, ohne Fenster:
    /// Vorher-Stand, Wechsel verwirft, Bericht, Speicherfehler, „ohne VIN“ einmalig.
    #[test]
    fn reparatur_ablauf_mit_simulator() {
        let _g = testumgebung();
        ecu_werkbank::sim::reset();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-rep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::fs::create_dir_all(&wurzel).unwrap();
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        std::env::set_var("XDG_CONFIG_HOME", wurzel.join("config"));
        let ctx = egui::Context::default();
        let mut app = App::new();
        app.transport = "demo".into();
        app.active_vehicle = None;
        app.verbindung_nr();

        // aktives Fahrzeug nur mit Kennzeichen: Schritt 1 liest die VIN, der Ordner
        // wird umbenannt — dasselbe Auto, also kein Wechsel, Vorher-Stand bleibt
        let p = ecu_werkbank::vehicle::create("T-GUI 1", "", "Demo").unwrap();
        app.set_active_vehicle(Some(p.key.clone()));
        let nr = app.verbindung_nr();
        app.rp_scan(1);
        rp_abwarten(&mut app, &ctx);
        assert!(app.rp_before.is_some(), "{}", app.status);
        let vin = ecu_werkbank::sim::vin().to_string();
        assert_eq!(app.rp_before.as_ref().unwrap().vehicle, vin);
        assert_eq!(app.verbindung_nr(), nr, "Umbenennung ist kein Wechsel");
        assert_eq!(app.active_vehicle.as_deref(), Some(vin.as_str()));
        assert!(app.rp_before.is_some(), "Vorher-Stand bleibt");
        app.set_active_vehicle(Some(vin.clone()));
        assert_eq!(app.verbindung_nr(), nr);
        assert!(app.rp_before.is_some());
        app.rp_verwerfen();
        app.active_vehicle = None;
        app.verbindung_nr();

        // 1. Vorher-Stand: erst nach dem Speichern gültig
        app.rp_scan(1);
        rp_abwarten(&mut app, &ctx);
        assert!(app.rp_before.is_some(), "{}", app.status);
        assert!(app.status.contains("Vorher-Stand gesichert"), "{}", app.status);

        // Fahrzeugwechsel: Vorher-Stand und Lösch-Bestätigung weg
        app.rp_confirm_clear = true;
        app.rp_ohne_vin = true;
        app.active_vehicle = Some("T-ANDERS".into());
        app.verbindung_nr();
        assert!(app.rp_before.is_none() && !app.rp_confirm_clear && !app.rp_ohne_vin);
        app.active_vehicle = None;
        app.verbindung_nr();

        // Nachher-Scan läuft, währenddessen Wechsel: Ergebnis verworfen, kein Bericht
        app.rp_scan(1);
        rp_abwarten(&mut app, &ctx);
        assert!(app.rp_before.is_some());
        app.rp_scan(2);
        app.active_vehicle = Some("T-ANDERS".into());
        app.verbindung_nr();
        rp_abwarten(&mut app, &ctx);
        assert!(app.rp_before.is_none());
        assert!(app.pdf_last.is_none(), "kein Bericht nach einem Wechsel");
        // der verworfene Scan hält den Adapter, bis er fertig ist (wie in echt)
        for _ in 0..3000 {
            if ecu_werkbank::bussperre::belegt_von(&Backend::Demo).is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(app.pdf_last.is_none() && app.rp_before.is_none());
        app.active_vehicle = None;
        app.verbindung_nr();

        // Lösch-Knopf, Stufe 1: anderes Auto über den Simulator (andere
        // Adapter-Beschreibung) → als Wechsel erkannt, Vorher-Stand weg, nichts gesendet
        use ecu_werkbank::sim;
        app.rp_scan(1);
        rp_abwarten(&mut app, &ctx);
        assert!(app.rp_before.is_some());
        let n0 = sim::loeschanfragen();
        sim::set_modell(sim::Modell::Golf6);
        app.rp_confirm_clear = true;
        app.rp_loeschen();
        bus_abwarten(&mut app, &ctx);
        sim::set_modell(sim::Modell::Demo);
        app.verbindung_nr();
        assert_eq!(sim::loeschanfragen(), n0, "nichts an das andere Auto gesendet");
        assert!(app.rp_before.is_none() && !app.rp_confirm_clear, "{}", app.status);
        // Stufe 2: gleicher Adapter, aber die VIN passt nicht zum Vorher-Stand →
        // die Prüfung im Auftrag sperrt, nichts gesendet
        app.rp_scan(1);
        rp_abwarten(&mut app, &ctx);
        let echt = app.rp_before.as_ref().unwrap().vin.clone();
        app.rp_before.as_mut().unwrap().vin = Some("WVWZZZ1KZAW000009".into());
        app.rp_loeschen();
        bus_abwarten(&mut app, &ctx);
        assert_eq!(sim::loeschanfragen(), n0, "andere VIN: nichts gesendet");
        assert!(app.status.contains("gesperrt"), "{}", app.status);
        assert!(app.rp_cleared.is_empty());
        // richtiges Auto: gelöscht
        app.rp_before.as_mut().unwrap().vin = echt;
        app.rp_loeschen();
        bus_abwarten(&mut app, &ctx);
        assert!(sim::loeschanfragen() > n0, "richtiges Auto: gelöscht");
        assert!(!app.rp_cleared.is_empty() && app.rp_cleared.iter().all(|(_, r)| r.is_ok()), "{:?}", app.rp_cleared);
        // ohne Vorher-Stand: nichts
        app.rp_verwerfen();
        let n1 = sim::loeschanfragen();
        app.rp_loeschen();
        bus_abwarten(&mut app, &ctx);
        assert_eq!(sim::loeschanfragen(), n1, "ohne Vorher-Stand nichts");
        sim::reset();

        // vollständiger Ablauf: Bericht wird gespeichert
        app.rp_scan(1);
        rp_abwarten(&mut app, &ctx);
        app.rp_arbeiten = "Test".into();
        app.rp_ohne_vin = true;
        app.rp_scan(2);
        rp_abwarten(&mut app, &ctx);
        assert!(app.status.contains("Reparaturbericht gespeichert"), "{}", app.status);
        let pdf = app.pdf_last.clone().expect("Bericht");
        assert!(ecu_werkbank::ablage::existiert(&pdf) || pdf.exists());
        assert!(app.rp_before.is_none() && !app.rp_ohne_vin, "Ablauf abgeschlossen, Haken nur einmal");

        // Speicherfehler beim Vorher-Stand: kein Reparaturmodus, Meldung mit Pfad
        let kaputt = wurzel.join("keinordner");
        std::fs::write(&kaputt, b"x").unwrap();
        std::env::set_var("VAG_DATA_DIR", &kaputt);
        app.rp_scan(1);
        rp_abwarten(&mut app, &ctx);
        assert!(app.rp_before.is_none(), "{}", app.status);
        assert!(app.status.contains("keinordner"), "{}", app.status);

        grundordner_setzen();
        let _ = std::fs::remove_dir_all(&wurzel);
        ecu_werkbank::sim::reset();
    }

    /// Historie: „Offene erneut prüfen“ ergänzt den gespeicherten Scan — nur am selben Auto.
    #[test]
    fn offene_steuergeraete_nachholen() {
        let _g = testumgebung();
        ecu_werkbank::sim::reset();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-nach-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        std::env::set_var("XDG_CONFIG_HOME", wurzel.join("config"));
        let ctx = egui::Context::default();
        let mut app = App::new();
        app.transport = "demo".into();
        let be = Backend::Demo;
        let db = LabelDb::default();
        // gespeicherter Scan, bei dem ein Fehlerspeicher nicht lesbar war
        let mut r = ecu_werkbank::report::scan_voll(&be, &db, true, |_| {}).unwrap();
        r.modules[0].dtcs = None;
        r.assign_vehicle(None).unwrap();
        let pfad = ecu_werkbank::history::save(&r).unwrap();
        assert_eq!(r.offen(), 1);
        // anderes Auto: nichts ändert sich
        let mut fremd = r.clone();
        fremd.vin = Some("WVWZZZ1KZAW999999".into());
        app.hist_nachholen(pfad.clone(), fremd);
        bus_abwarten(&mut app, &ctx);
        assert!(app.status.contains("Anderes Fahrzeug"), "{}", app.status);
        assert_eq!(ecu_werkbank::history::load(&pfad).unwrap().offen(), 1, "gespeicherter Scan unverändert");
        // dasselbe Auto: ergänzt, PDF geschrieben
        app.hist_nachholen(pfad.clone(), r);
        bus_abwarten(&mut app, &ctx);
        let neu = ecu_werkbank::history::load(&pfad).unwrap();
        assert_eq!(neu.offen(), 0, "{}", app.status);
        assert_eq!(neu.nachgeholt.len(), 1);
        assert!(app.pdf_last.as_ref().is_some_and(|p| p.exists()), "{}", app.status);
        grundordner_setzen();
        let _ = std::fs::remove_dir_all(&wurzel);
        ecu_werkbank::sim::reset();
    }

    /// Scope: Ereignis markieren, Aufzeichnung mit Markern laden, zwei Fahrten am Ereignis vergleichen.
    #[test]
    fn ereignisse_und_fahrtvergleich() {
        let _g = testumgebung();
        use ecu_werkbank::csvlog::{CsvLog, EREIGNIS};
        let wurzel = std::env::temp_dir().join(format!("vag-gui-ereignis-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::fs::create_dir_all(&wurzel).unwrap();
        let mut app = App::new();
        // live: Marker nur bei laufender Messung
        app.scope_ereignis("Ruckeln");
        assert!(app.scope_ereignisse.is_empty());
        app.scope_running = true;
        app.scope_ereignis("Ruckeln");
        assert_eq!(app.scope_ereignisse.len(), 1);
        assert_eq!(app.scope_ereignis_offen, ["Ruckeln"]);
        assert!(app.status.contains("CSV aufzeichnen"), "{}", app.status);
        app.scope_running = false;
        // zwei Fahrten: Ruckeln bei 10 s bzw. 25 s
        let fahrt = |name: &str, t_ev: f64, ev: &str| {
            let p = wurzel.join(name);
            let mut log = CsvLog::create(&p).unwrap();
            for i in 0..40 {
                let t = i as f64;
                let e = if (t - t_ev).abs() < 1e-9 { ev } else { "" };
                log.write_at(t, &[("Drehzahl [1/min]".into(), format!("{}", 800 + i * 10)), (EREIGNIS.into(), e.into())]).unwrap();
            }
            p
        };
        let a = fahrt("a.csv", 10.0, "Ruckeln");
        let b = fahrt("b.csv", 25.0, "Ruckeln");
        app.scope_csv_laden(&a);
        assert_eq!(app.scope_ereignisse.len(), 1, "{}", app.status);
        app.scope_vergleich_start(&b);
        let namen: Vec<&str> = app.scope_series.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(namen, ["Drehzahl (A)", "Drehzahl (B)"], "{}", app.status);
        assert!(app.scope_ereignisse.iter().all(|e| e.t.abs() < 1e-9), "beide Ereignisse bei t = 0");
        assert_eq!(app.scope_series[1].points.front().map(|p| p[0]), Some(-25.0));
        // B am Beginn statt am Ereignis
        app.scope_vergleich.as_mut().unwrap().b_wahl = None;
        app.scope_vergleich_anwenden();
        assert_eq!(app.scope_series[1].points.front().map(|p| p[0]), Some(0.0));
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    #[test]
    fn sicherung_ansehen_und_ein_fahrzeug_einspielen() {
        use ecu_werkbank::datensicherung as ds;
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-ds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        let daten = wurzel.join("daten");
        std::env::set_var("VAG_DATA_DIR", &daten);
        std::env::set_var("XDG_CONFIG_HOME", wurzel.join("config"));
        let fz = daten.join("fahrzeuge").join("T-X");
        ecu_werkbank::ablage::schreiben(fz.join("fahrzeug.toml"), "key = \"T-X\"\nkennzeichen = \"T X 9\"\n").unwrap();
        std::fs::create_dir_all(wurzel.join("stick")).unwrap();
        let (zip, _) = ds::sichern(&wurzel.join("stick"), 3).unwrap();
        ecu_werkbank::ablage::entfernen(fz.join("fahrzeug.toml")).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::new();
        app.sicherung_ansehen(zip.clone());
        for _ in 0..200 {
            app.datensicherung_tick(&ctx);
            if app.ds_inhalt_job.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let (z, inh) = app.ds_inhalt.clone().expect(&app.status);
        assert_eq!(z, zip);
        let f = inh.fahrzeuge.iter().find(|f| f.schluessel == "T-X").unwrap();
        assert_eq!(f.neu, f.dateien, "{f:?}");
        assert_eq!(ds::fahrzeug_zurueckspielen(&zip, "T-X", &ds::FahrzeugZiel::Hier { ueberschreiben: false }).unwrap().0, 1);
        assert!(ecu_werkbank::ablage::existiert(fz.join("fahrzeug.toml")));
        // kaputte Datei: Meldung statt Absturz
        std::fs::write(wurzel.join("kaputt.zip"), b"kein zip").unwrap();
        app.sicherung_ansehen(wurzel.join("kaputt.zip"));
        for _ in 0..200 {
            app.datensicherung_tick(&ctx);
            if app.ds_inhalt_job.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(app.ds_inhalt.is_none());
        assert!(app.status.contains("nicht gelesen"), "{}", app.status);
        grundordner_setzen();
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    #[test]
    fn anonym_fenster() {
        let _g = testumgebung();
        let ctx = egui::Context::default();
        let mut app = App::new();
        let b = ecu_werkbank::anonym::Bekannt { kennzeichen: vec!["M AB 123".into()], ..Default::default() };
        let e = ecu_werkbank::anonym::text("Kennzeichen M-AB-123\nVIN WVWZZZ1KZAM000999\n", &b);
        assert!(!e.text.contains("000999") && !e.text.contains("M-AB-123"), "{}", e.text);
        app.anonym = Some(("Test".into(), "t.txt".into(), e));
        let _ = ctx.run(Default::default(), |ctx| app.ui_anonym(ctx));
        assert!(app.anonym.is_some(), "Fenster bleibt offen");
    }

    #[test]
    fn wartender_schreibauftrag_sendet_nach_wechsel_nichts() {
        use ecu_werkbank::{bussperre as bs, sim};
        let _g = testumgebung();
        sim::reset();
        let be = Backend::Demo;
        let stand = std::sync::Arc::new(AtomicU64::new(1));
        // Gegenprobe: gleicher Stand → läuft und sendet
        let n0 = sim::schreibanfragen();
        assert!(matches!(bewacht(&be, Belegung::Adapter, "schreiben", 1, &stand, || sim_schreiben(&be)), Ausgang::Gelaufen(_)));
        assert_eq!(sim::schreibanfragen(), n0 + 1);

        // Auftrag wartet auf den belegten Adapter, währenddessen wird gewechselt
        let sperre = bs::belegen(&be, "Suchlauf").unwrap();
        let (be2, st2) = (be.clone(), stand.clone());
        let lief = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let l2 = lief.clone();
        let t = faden(move || {
            matches!(
                bewacht(&be2, Belegung::Adapter, "Codierung schreiben", 1, &st2, || {
                    l2.store(true, AtomicOrdering::SeqCst);
                    sim_schreiben(&be2)
                }),
                Ausgang::Veraltet
            )
        });
        std::thread::sleep(std::time::Duration::from_millis(200));
        stand.store(2, AtomicOrdering::SeqCst); // Fahrzeug/Verbindung gewechselt
        drop(sperre);
        assert!(t.join().unwrap(), "nach dem Warten als veraltet erkannt");
        assert!(!lief.load(AtomicOrdering::SeqCst), "Arbeit nicht gestartet");
        assert_eq!(sim::schreibanfragen(), n0 + 1, "keine Schreibanfrage gesendet");
        assert!(bs::belegt_von(&be).is_none(), "Adapter wieder frei");

        // schon beim Start veraltet: belegt nicht einmal den Adapter
        assert!(matches!(bewacht(&be, Belegung::Adapter, "schreiben", 1, &stand, || sim_schreiben(&be)), Ausgang::Veraltet));
        assert_eq!(sim::schreibanfragen(), n0 + 1);
    }

    #[test]
    fn reihenfolge_doppelte_und_panic() {
        let mut b = BusArbeiter::<String>::default();
        let mut s = String::new();
        let r = b.einreihen("eins".into(), Box::new(|| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            Box::new(|s: &mut String| s.push('1'))
        }), fehler);
        assert_eq!(r, Eingereiht::Ja);
        // gleicher Text wartet schon → abgelehnt
        let r = b.einreihen("eins".into(), Box::new(|| Box::new(|s: &mut String| s.push('X'))), fehler);
        assert_eq!(r, Eingereiht::LaeuftSchon);
        b.einreihen("zwei".into(), Box::new(|| Box::new(|s: &mut String| s.push('2'))), fehler);
        assert_eq!(b.aktuell(), Some("eins"));
        assert_eq!(b.wartend.len(), 2);
        warten(&mut b, &mut s);
        assert_eq!(s, "12");
        // panic im Auftrag: Arbeiter lebt weiter, Meldung kommt an
        b.einreihen("kaputt".into(), Box::new(|| panic!("absichtlich")), fehler);
        warten(&mut b, &mut s);
        assert_eq!(s, "FEHLER absichtlich");
        b.einreihen("danach".into(), Box::new(|| Box::new(|s: &mut String| *s = "ok".into())), fehler);
        warten(&mut b, &mut s);
        assert_eq!(s, "ok");
    }
}
