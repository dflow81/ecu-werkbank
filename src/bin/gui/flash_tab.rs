//! GUI: Reiter Flashen — Datei wählen, Plan prüfen, Flashen (mit PIN), daneben „Software auslesen“.
//!
//! Die Entscheidungen (Sperre des Reiters, Sperre des Start-Knopfs, fehlende Angaben) stehen als
//! reine Funktionen oben und sind ohne Oberfläche getestet.

use super::*;
use ecu_werkbank::flash::{self, auslesen, vorpruefung, Abschluss, FlashPlan, Quelle, Schritt};
use ecu_werkbank::rechte::Aktion;
use vorpruefung::{Befund, Punkt};

/// Warum der Reiter Flashen gesperrt ist (`None`: frei) — wie [`benutzer::sperrgrund`].
pub(super) fn tab_sperrgrund(sim: bool) -> Option<String> {
    benutzer::sperrgrund(Aktion::Flashen, sim)
}

/// Ist der Start-Knopf gesperrt? Jeder nicht-grüne Befund sperrt, außer er ist übergehbar und
/// der Nutzer hat ihn bestätigt.
pub(super) fn start_gesperrt(befunde: &[Befund], bestaetigt: &[Punkt]) -> bool {
    befunde.iter().any(|b| !b.ok && !(b.uebergehbar && bestaetigt.contains(&b.punkt)))
}

/// Angaben, die eine freie Datei nicht deklariert (für die eine gemeinsame Bestätigung).
pub(super) fn fehlende_identitaet(plan: &FlashPlan) -> Vec<String> {
    if plan.herkunft.quelle != Quelle::Frei {
        return Vec::new();
    }
    let z = &plan.ziel;
    let leer = |o: &Option<String>| o.as_deref().is_none_or(|t| t.trim().is_empty());
    let mut v = Vec::new();
    if leer(&z.teilenummer) {
        v.push(tr!("Teilenummer"));
    }
    if leer(&z.hardware) {
        v.push(tr!("Hardware"));
    }
    if z.software_vorher.is_empty() {
        v.push(tr!("Software vorher"));
    }
    v
}

/// Wofür die Befunde gelten: Verbindung (Beschreibung) und aktives Fahrzeug.
pub(super) type Kontext = (String, Option<String>);

/// Befunde gelten nur für die Verbindung und das Fahrzeug, mit denen sie entstanden sind.
/// Wechselt eins davon, müssen sie neu erhoben werden (sonst gäbe die Vorprüfung in der
/// Simulation den Start am echten Auto frei).
pub(super) fn befunde_gueltig(entstanden: Option<&Kontext>, jetzt: &Kontext) -> bool {
    entstanden == Some(jetzt)
}

fn schritt_text(s: &Schritt, bloecke: usize) -> String {
    let von = |b: &usize| format!("{}/{}", b + 1, bloecke.max(1));
    match s {
        Schritt::Sitzung => tr!("Erweiterte Sitzung, Fehlerspeicher und Kommunikation aus"),
        Schritt::Wiederaufnahme => tr!("Wiederaufnahme: Steuergerät steckt im Bootloader"),
        Schritt::Freischalten => tr!("Freischalten"),
        Schritt::Fingerprint => tr!("Fingerprint schreiben"),
        Schritt::Loeschen { block } => tr!("Block {a}: löschen", a = von(block)),
        Schritt::Senden { block, .. } => tr!("Block {a}: senden", a = von(block)),
        Schritt::Pruefen { block } => tr!("Block {a}: prüfen", a = von(block)),
        Schritt::Abhaengigkeiten => tr!("Abhängigkeiten prüfen"),
        Schritt::Neustart => tr!("Neustart"),
        Schritt::Kontrolle => tr!("Kontrolle"),
        Schritt::Fertig => tr!("Fertig"),
    }
}

enum FlashMsg {
    Befunde(Vec<Befund>),
    Schritt(Schritt),
    Fertig(Result<Abschluss, String>),
    Auslesen(u32, u32),
    Ausgelesen(Result<PathBuf, String>),
    Gesichert(Result<PathBuf, String>),
}

/// Was der Hintergrund gerade tut.
#[derive(PartialEq, Clone, Copy)]
enum Arbeit {
    Pruefen,
    Flashen,
    Auslesen,
    Sichern,
}

/// Zustand des Reiters Flashen.
pub(super) struct FlashUi {
    pfad: String,
    plaene: Vec<(String, FlashPlan, Vec<String>)>,
    gewaehlt: usize,
    fehler: String,
    /// Meldung zur Sicherung vor dem Flashen
    sicherung_meldung: String,
    befunde: Vec<Befund>,
    /// Verbindung und Fahrzeug, für die `befunde` gelten
    befunde_kontext: Option<Kontext>,
    bestaetigt: Vec<Punkt>,
    pin: String,
    job: Option<(Arbeit, mpsc::Receiver<FlashMsg>)>,
    schritt: Option<Schritt>,
    ergebnis: Option<Result<Abschluss, String>>,
    /// Abbruchstand des Fahrzeugs (für das Steuergerät des Plans oder der Simulation)
    stand: Option<FlashPlan>,
    stand_geprueft: Option<std::time::Instant>,
    /// Ziel für Pläne ohne eigenes Steuergerät (ODX/PDX)
    ziel_tx: String,
    ziel_rx: String,
    // Software auslesen
    aus_tx: String,
    aus_rx: String,
    aus_von: String,
    aus_laenge: String,
    aus_anteil: Option<(u32, u32)>,
    aus_meldung: String,
}

impl FlashUi {
    pub(super) fn neu() -> Self {
        Self {
            pfad: String::new(),
            plaene: Vec::new(),
            gewaehlt: 0,
            fehler: String::new(),
            sicherung_meldung: String::new(),
            befunde: Vec::new(),
            befunde_kontext: None,
            bestaetigt: Vec::new(),
            pin: String::new(),
            job: None,
            schritt: None,
            ergebnis: None,
            stand: None,
            stand_geprueft: None,
            ziel_tx: String::new(),
            ziel_rx: String::new(),
            aus_tx: format!("{:#05X}", ecu_werkbank::sim_flash::TX),
            aus_rx: format!("{:#05X}", ecu_werkbank::sim_flash::RX),
            aus_von: "0x0".into(),
            aus_laenge: "0x1000".into(),
            aus_anteil: None,
            aus_meldung: String::new(),
        }
    }

    fn plan(&self) -> Option<&FlashPlan> {
        self.plaene.get(self.gewaehlt).map(|p| &p.1)
    }

    fn laden(&mut self) {
        self.befunde.clear();
        self.bestaetigt.clear();
        self.ergebnis = None;
        self.schritt = None;
        self.fehler.clear();
        self.plaene.clear();
        self.gewaehlt = 0;
        let datei = PathBuf::from(self.pfad.trim());
        let ext = datei.extension().and_then(|e| e.to_str()).map(str::to_lowercase).unwrap_or_default();
        let r = if matches!(ext.as_str(), "odx" | "pdx") {
            flash::sessions(&datei).map(|v| v.into_iter().map(|s| (s.name, s.plan, s.hinweise)).collect())
        } else {
            flash::laden(&datei).map(|p| vec![(String::new(), p, Vec::new())])
        };
        match r {
            Ok(v) => self.plaene = v,
            Err(e) => self.fehler = format!("{e:#}"),
        }
    }
}

fn hex_u32(t: &str) -> Option<u32> {
    let t = t.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

impl App {
    pub(super) fn poll_flash(&mut self, ctx: &egui::Context) {
        let Some((art, rx)) = &self.flash.job else { return };
        let art = *art;
        let mut fertig = false;
        let msgs: Vec<FlashMsg> = rx.try_iter().collect();
        for m in msgs {
            match m {
                FlashMsg::Befunde(b) => {
                    self.flash.befunde = b;
                    fertig = true;
                }
                FlashMsg::Schritt(s) => self.flash.schritt = Some(s),
                FlashMsg::Fertig(r) => {
                    self.flash.ergebnis = Some(r);
                    fertig = true;
                }
                FlashMsg::Auslesen(n, g) => self.flash.aus_anteil = Some((n, g)),
                FlashMsg::Ausgelesen(r) => {
                    self.flash.aus_anteil = None;
                    // Eigene Datei; der geladene Plan bleibt, wie er ist
                    match r {
                        Ok(p) => self.flash.aus_meldung = tr!("Gespeichert: {a} (flashbar, mit Beschreibung daneben)", a = p.display()),
                        Err(e) => self.flash.aus_meldung = e,
                    }
                    fertig = true;
                }
                FlashMsg::Gesichert(r) => {
                    match r {
                        Ok(p) => self.flash.sicherung_meldung = tr!("Sicherung angelegt: {a}", a = p.display()),
                        Err(e) => self.flash.sicherung_meldung = e,
                    }
                    // Befunde neu erheben (die Sicherung liegt jetzt vor)
                    self.flash.befunde.clear();
                    self.flash.befunde_kontext = None;
                    fertig = true;
                }
            }
        }
        if fertig {
            self.flash.job = None;
            self.flash.pin.clear();
            self.flash.stand_geprueft = None;
            if art == Arbeit::Flashen {
                if let Some(Err(e)) = &self.flash.ergebnis {
                    self.status = tr!("Flashen fehlgeschlagen: {e}", e = e);
                }
            }
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn flash_kontext(&self) -> Kontext {
        (self.backend().describe(), self.active_vehicle.clone())
    }

    fn flash_pruefen(&mut self) {
        let Some(plan) = self.flash.plan().cloned() else { return };
        self.flash.befunde_kontext = Some(self.flash_kontext());
        let be = self.backend();
        let Some(sperre) = self.bus_belegen(tr!("Flashen: Vorprüfung")) else { return };
        let (tx, rx) = mpsc::channel();
        crate::hintergrund::faden(move || {
            let _sperre = sperre;
            let _ = tx.send(FlashMsg::Befunde(vorpruefung::pruefen(&be, &plan)));
        });
        self.flash.job = Some((Arbeit::Pruefen, rx));
    }

    /// Sicherung des Zielsteuergeräts anlegen (nur lesen), in den Ordner des aktiven Fahrzeugs.
    fn flash_sichern(&mut self) {
        let Some(plan) = self.flash.plan().cloned() else { return };
        let Some(fz) = self.active_vehicle.clone().filter(|k| !k.trim().is_empty()) else {
            self.flash.sicherung_meldung = tr!("Kein Fahrzeug gewählt — die Sicherung lässt sich keinem Fahrzeug zuordnen.");
            return;
        };
        let be = self.backend();
        let Some(sperre) = self.bus_belegen(tr!("Flashen: Sicherung")) else { return };
        let (tx, rx) = mpsc::channel();
        self.flash.sicherung_meldung = tr!("Sichere … (nur lesen, je Steuergerät etwa 30–60 s)");
        crate::hintergrund::faden(move || {
            let _sperre = sperre;
            let r = vorpruefung::sicherung_anlegen(&be, &fz, plan.ziel.tx, plan.ziel.rx).map_err(|e| format!("{e:#}"));
            let _ = tx.send(FlashMsg::Gesichert(r));
        });
        self.flash.job = Some((Arbeit::Sichern, rx));
    }

    fn flash_starten(&mut self) {
        let Some(plan) = self.flash.plan().cloned() else { return };
        let be = self.backend();
        let pin = (!be.ist_simulation() && !self.flash.pin.is_empty()).then(|| self.flash.pin.clone());
        let Some(sperre) = self.bus_belegen(tr!("Flashen")) else { return };
        let (tx, rx) = mpsc::channel();
        self.flash.ergebnis = None;
        self.flash.schritt = None;
        crate::hintergrund::faden(move || {
            let _sperre = sperre;
            let t2 = tx.clone();
            let r = flash::flashen(&be, &plan, pin.as_deref(), move |s| {
                let _ = t2.send(FlashMsg::Schritt(s));
            });
            let _ = tx.send(FlashMsg::Fertig(r.map_err(|e| format!("{e:#}"))));
        });
        self.flash.job = Some((Arbeit::Flashen, rx));
    }

    fn flash_auslesen(&mut self) {
        let (Some(tx_id), Some(rx_id), Some(von), Some(laenge)) = (
            hex_u32(&self.flash.aus_tx).and_then(|v| u16::try_from(v).ok()),
            hex_u32(&self.flash.aus_rx).and_then(|v| u16::try_from(v).ok()),
            hex_u32(&self.flash.aus_von),
            hex_u32(&self.flash.aus_laenge),
        ) else {
            self.flash.aus_meldung = tr!("Eingabe ungültig (Zahlen, hex mit 0x).");
            return;
        };
        let be = self.backend();
        let a = ecu_werkbank::speicher::Auftrag { tx: tx_id, rx: rx_id, von, laenge, block: 128, sitzung: None };
        let name = ecu_werkbank::vehicle::stamped(&format!("speicher-{tx_id:03x}-{von:08x}"), "bin");
        let bin = match self.active_vehicle.as_deref().and_then(ecu_werkbank::vehicle::load) {
            Some(v) => v.dir().join("speicher").join(name),
            None => PathBuf::from(name),
        };
        let Some(sperre) = self.bus_belegen(tr!("Software auslesen")) else { return };
        let (tx, rx) = mpsc::channel();
        self.flash.aus_meldung.clear();
        crate::hintergrund::faden(move || {
            let _sperre = sperre;
            let t2 = tx.clone();
            let r = auslesen::auslesen(&be, &a, &bin, move |n, g| {
                let _ = t2.send(FlashMsg::Auslesen(n, g));
            });
            let _ = tx.send(FlashMsg::Ausgelesen(r.map(|(b, _)| b).map_err(|e| format!("{e:#}"))));
        });
        self.flash.job = Some((Arbeit::Auslesen, rx));
    }

    fn flash_stand_suchen(&mut self) {
        if self.flash.stand_geprueft.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(2)) {
            return;
        }
        self.flash.stand_geprueft = Some(std::time::Instant::now());
        let key = self.active_vehicle.clone().unwrap_or_default();
        let tx = self.flash.plan().map_or(ecu_werkbank::sim_flash::TX, |p| p.ziel.tx);
        self.flash.stand = flash::wiederaufnahme_stand(&key, tx);
    }

    pub(super) fn ui_flash(&mut self, ui: &mut egui::Ui) {
        let sim = self.backend().ist_simulation();
        ui.heading(tr!("Flashen"));
        if let Some(g) = tab_sperrgrund(sim) {
            ui.colored_label(egui::Color32::LIGHT_RED, g);
            ui.weak(tr!("Der Reiter ist erst ab dieser Stufe nutzbar."));
            return;
        }
        let laeuft = self.flash.job.is_some();
        // Verbindung oder Fahrzeug gewechselt: alte Befunde gelten nicht mehr
        if !laeuft && !self.flash.befunde.is_empty() && !befunde_gueltig(self.flash.befunde_kontext.as_ref(), &self.flash_kontext()) {
            self.flash.befunde.clear();
            self.flash.bestaetigt.clear();
            self.flash.befunde_kontext = None;
        }
        self.flash_stand_suchen();
        if let Some(st) = self.flash.stand.clone() {
            ui.group(|ui| {
                ui.colored_label(egui::Color32::YELLOW, tr!("Ein früherer Ablauf wurde abgebrochen — das Steuergerät {a} steckt im Bootloader.", a = format!("{:#05X}", st.ziel.tx)));
                ui.label(tr!("Plan erneut laden und starten: der Ablauf wird ab der Freischaltung wiederaufgenommen."));
                if ui.add_enabled(!laeuft, egui::Button::new(tr!("Abbruchstand laden"))).clicked() {
                    self.flash.plaene = vec![(String::new(), st, Vec::new())];
                    self.flash.gewaehlt = 0;
                    self.flash.befunde.clear();
                    self.flash.bestaetigt.clear();
                    self.flash.fehler.clear();
                }
            });
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            self.flash_schritt_datei(ui, laeuft);
            self.flash_schritt_pruefen(ui, laeuft);
            self.flash_schritt_flashen(ui, laeuft, sim);
            ui.separator();
            self.flash_auslesen_ui(ui, laeuft);
        });
    }

    fn flash_schritt_datei(&mut self, ui: &mut egui::Ui, laeuft: bool) {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(tr!("1. Datei wählen")).strong());
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.flash.pfad).desired_width(380.0).hint_text(tr!("Datei (BIN, HEX, S19, ODX, PDX)")));
            if ui.add_enabled(!laeuft, egui::Button::new(tr!("📂 Wählen"))).clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter(tr!("Flash-Dateien"), &["bin", "hex", "ihx", "s19", "srec", "mot", "odx", "pdx"]).pick_file() {
                    self.flash.pfad = p.display().to_string();
                    self.flash.laden();
                }
            }
            if ui.add_enabled(!laeuft && !self.flash.pfad.trim().is_empty(), egui::Button::new(tr!("Laden"))).clicked() {
                self.flash.laden();
            }
        });
        if !self.flash.fehler.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, &self.flash.fehler);
        }
        if self.flash.plaene.len() > 1 {
            let namen: Vec<String> = self.flash.plaene.iter().map(|p| p.0.clone()).collect();
            egui::ComboBox::from_label(tr!("Sitzung")).selected_text(namen[self.flash.gewaehlt.min(namen.len() - 1)].clone()).show_ui(ui, |ui| {
                for (i, n) in namen.iter().enumerate() {
                    if ui.selectable_value(&mut self.flash.gewaehlt, i, n).changed() {
                        self.flash.befunde.clear();
                        self.flash.bestaetigt.clear();
                    }
                }
            });
        }
        let Some(plan) = self.flash.plan().cloned() else { return };
        if plan.ziel.tx == 0 || plan.ziel.rx == 0 {
            self.flash_ziel_eingeben(ui, laeuft);
            return;
        }
        ui.label(tr!("Ziel {a} → {b}, {n} Block/Blöcke, {g} Byte", a = format!("{:#05X}", plan.ziel.tx), b = format!("{:#05X}", plan.ziel.rx), n = plan.bloecke.len(), g = plan.gesamt_bytes()));
        for (i, b) in plan.bloecke.iter().enumerate() {
            ui.weak(tr!("  Block {i}: {a}–{b}", i = i + 1, a = format!("{:#010x}", b.adresse), b = format!("{:#010x}", b.ende().saturating_sub(1))));
        }
        for h in self.flash.plaene.get(self.flash.gewaehlt).map(|p| p.2.clone()).unwrap_or_default() {
            ui.weak(h);
        }
        // Eine gemeinsame Bestätigung für alle nicht deklarierten Angaben
        let fehlt = fehlende_identitaet(&plan);
        if !fehlt.is_empty() {
            ui.colored_label(egui::Color32::YELLOW, tr!("Nicht angegeben in der Beschreibung: {a}", a = fehlt.join(", ")));
            let mut ja = self.flash.bestaetigt.contains(&Punkt::Steuergeraet);
            if ui.checkbox(&mut ja, tr!("Identität nicht deklariert — bestätigen")).changed() {
                self.flash.bestaetigt.retain(|p| *p != Punkt::Steuergeraet);
                if ja {
                    self.flash.bestaetigt.push(Punkt::Steuergeraet);
                }
            }
        }
    }

    /// ODX/PDX nennt keine CAN-IDs: Steuergerät (Anfrage-/Antwort-ID) hier festlegen.
    fn flash_ziel_eingeben(&mut self, ui: &mut egui::Ui, laeuft: bool) {
        ui.colored_label(egui::Color32::YELLOW, tr!("Die Datei nennt kein Steuergerät — Anfrage- und Antwort-ID angeben."));
        ui.horizontal(|ui| {
            ui.label(tr!("Anfrage-ID"));
            ui.add(egui::TextEdit::singleline(&mut self.flash.ziel_tx).desired_width(60.0).hint_text("0x7E0"));
            ui.label(tr!("Antwort-ID"));
            ui.add(egui::TextEdit::singleline(&mut self.flash.ziel_rx).desired_width(60.0).hint_text("0x7E8"));
            if ui.add_enabled(!laeuft, egui::Button::new(tr!("Übernehmen"))).clicked() {
                let tx = hex_u32(&self.flash.ziel_tx).and_then(|v| u16::try_from(v).ok());
                let rx = hex_u32(&self.flash.ziel_rx).and_then(|v| u16::try_from(v).ok());
                let gewaehlt = self.flash.gewaehlt;
                let r = match (tx, self.flash.plaene.get_mut(gewaehlt)) {
                    (Some(tx), Some(p)) => p.1.ziel_festlegen(tx, rx).map_err(|e| format!("{e:#}")),
                    _ => Err(tr!("Eingabe ungültig (Zahlen, hex mit 0x).")),
                };
                self.flash.befunde.clear();
                self.flash.bestaetigt.clear();
                match r {
                    Ok(()) => self.flash.fehler.clear(),
                    Err(e) => self.flash.fehler = e,
                }
            }
        });
    }

    fn flash_schritt_pruefen(&mut self, ui: &mut egui::Ui, laeuft: bool) {
        if self.flash.plan().is_none() {
            return;
        }
        ui.add_space(6.0);
        ui.label(egui::RichText::new(tr!("2. Plan prüfen")).strong());
        if ui.add_enabled(!laeuft, egui::Button::new(tr!("Vorprüfung"))).clicked() {
            self.flash_pruefen();
        }
        let sicherung_fehlt = self.flash.befunde.iter().any(|b| b.punkt == Punkt::Sicherung && !b.ok);
        let identitaet_fehlt = self.flash.plan().is_some_and(|p| !fehlende_identitaet(p).is_empty());
        let mut umschalten = None;
        for b in &self.flash.befunde {
            ui.horizontal(|ui| {
                let bestaetigt = self.flash.bestaetigt.contains(&b.punkt);
                let gruen = b.ok || (b.uebergehbar && bestaetigt);
                if gruen {
                    ui.colored_label(egui::Color32::LIGHT_GREEN, "✔");
                } else {
                    ui.colored_label(egui::Color32::LIGHT_RED, "✘");
                }
                ui.label(&b.text);
                // Die Identität wird in Schritt 1 gemeinsam bestätigt, nicht je Angabe
                if !b.ok && b.uebergehbar && !(b.punkt == Punkt::Steuergeraet && identitaet_fehlt) {
                    let mut ja = bestaetigt;
                    if ui.checkbox(&mut ja, tr!("bestätigen")).changed() {
                        umschalten = Some((b.punkt, ja));
                    }
                }
            });
        }
        if let Some((p, ja)) = umschalten {
            self.flash.bestaetigt.retain(|x| *x != p);
            if ja {
                self.flash.bestaetigt.push(p);
            }
        }
        if sicherung_fehlt && ui.add_enabled(!laeuft, egui::Button::new(tr!("Sicherung anlegen"))).on_hover_text(tr!("Kennung, Codierung und Anpassungen des Steuergeräts lesen und im Fahrzeugordner ablegen (nur lesen)")).clicked() {
            self.flash_sichern();
        }
        if !self.flash.sicherung_meldung.is_empty() {
            ui.weak(&self.flash.sicherung_meldung);
        }
    }

    fn flash_schritt_flashen(&mut self, ui: &mut egui::Ui, laeuft: bool, sim: bool) {
        if self.flash.plan().is_none() {
            return;
        }
        ui.add_space(6.0);
        ui.label(egui::RichText::new(tr!("3. Flashen")).strong());
        let gesperrt = self.flash.befunde.is_empty() || start_gesperrt(&self.flash.befunde, &self.flash.bestaetigt);
        if !sim {
            ui.horizontal(|ui| {
                ui.label(tr!("PIN zur Bestätigung:"));
                ui.add(egui::TextEdit::singleline(&mut self.flash.pin).password(true).desired_width(120.0));
            });
        }
        ui.horizontal(|ui| {
            let pin_fehlt = !sim && self.flash.pin.is_empty();
            let aktiv = !laeuft && !gesperrt && !pin_fehlt;
            let knopf = egui::Button::new(tr!("⚡ Flashen starten"));
            let r = match benutzer::sperrgrund(Aktion::Flashen, sim) {
                Some(g) => ui.add_enabled(false, knopf).on_disabled_hover_text(g),
                None => ui.add_enabled(aktiv, knopf).on_disabled_hover_text(if gesperrt { tr!("Die Vorprüfung ist nicht bestanden.") } else { tr!("PIN eingeben.") }),
            };
            if r.clicked() {
                self.flash_starten();
            }
            if self.flash.job.as_ref().is_some_and(|j| j.0 == Arbeit::Flashen) && ui.button(tr!("Abbrechen nach diesem Block")).clicked() {
                flash::abbruch_anfordern();
            }
        });
        let bloecke = self.flash.plan().map_or(0, |p| p.bloecke.len());
        if let Some(s) = &self.flash.schritt {
            ui.label(schritt_text(s, bloecke));
            if let Schritt::Senden { block, anteil } = s {
                let gesamt = bloecke.max(1) as f32;
                ui.add(egui::ProgressBar::new((*block as f32 + *anteil as f32) / gesamt).show_percentage());
            }
        }
        match &self.flash.ergebnis {
            Some(Ok(a)) => {
                ui.colored_label(egui::Color32::LIGHT_GREEN, tr!("Fertig in {a} s", a = a.dauer_s));
                ui.label(tr!("Software vorher: {a}", a = a.software_vorher.join("/")));
                ui.label(tr!("Software nachher: {a}", a = a.software_nachher.join("/")));
                ui.label(tr!("Fehler im Fehlerspeicher danach: {a}", a = a.fehler_danach));
            }
            Some(Err(e)) => {
                ui.colored_label(egui::Color32::LIGHT_RED, e);
            }
            None => {}
        }
    }

    fn flash_auslesen_ui(&mut self, ui: &mut egui::Ui, laeuft: bool) {
        ui.label(egui::RichText::new(tr!("Software auslesen")).strong());
        ui.weak(tr!("Liest den Speicher (nur lesen) und legt ihn als flashbare Datei mit Beschreibung ab — eine Sicherung für später."));
        ui.horizontal(|ui| {
            ui.label(tr!("Anfrage-ID"));
            ui.add(egui::TextEdit::singleline(&mut self.flash.aus_tx).desired_width(60.0));
            ui.label(tr!("Antwort-ID"));
            ui.add(egui::TextEdit::singleline(&mut self.flash.aus_rx).desired_width(60.0));
            ui.label(tr!("ab Adresse"));
            ui.add(egui::TextEdit::singleline(&mut self.flash.aus_von).desired_width(90.0));
            ui.label(tr!("Länge"));
            ui.add(egui::TextEdit::singleline(&mut self.flash.aus_laenge).desired_width(90.0));
        });
        let sim = self.backend().ist_simulation();
        let knopf = egui::Button::new(tr!("Software auslesen"));
        let r = match benutzer::sperrgrund(Aktion::SpeicherLesen, sim) {
            Some(g) => ui.add_enabled(false, knopf).on_disabled_hover_text(g),
            None => ui.add_enabled(!laeuft, knopf),
        };
        if r.clicked() {
            self.flash_auslesen();
        }
        if let Some((n, g)) = self.flash.aus_anteil {
            ui.add(egui::ProgressBar::new(n as f32 / g.max(1) as f32).show_percentage());
        }
        if !self.flash.aus_meldung.is_empty() {
            ui.label(&self.flash.aus_meldung);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecu_werkbank::rechte::{Aktion, Konto};

    fn befund(punkt: Punkt, ok: bool, uebergehbar: bool) -> Befund {
        Befund { punkt, ok, text: String::new(), uebergehbar }
    }

    #[test]
    fn flash_tab_nur_ab_flashen() {
        let _s = benutzer::ANMELDE_SPERRE.lock().unwrap_or_else(|e| e.into_inner());
        let azubi: Konto = toml::from_str("name = \"Azubi\"\nstufe = \"Lesen\"\nverwalten = false\n").unwrap();
        ecu_werkbank::rechte::anmelden(&azubi);
        let g = tab_sperrgrund(false).expect("Lese-Konto am echten Auto: gesperrt");
        assert!(g.contains(&ecu_werkbank::rechte::Stufe::Flashen.name()), "{g}");
        assert_eq!(tab_sperrgrund(true), None, "Simulation erlaubt alles");
        let meister: Konto = toml::from_str("name = \"Meister\"\nstufe = \"Flashen\"\nverwalten = false\n").unwrap();
        ecu_werkbank::rechte::anmelden(&meister);
        assert_eq!(tab_sperrgrund(false), None, "ab Stufe Flashen frei");
        assert_eq!(Aktion::Flashen.mindeststufe(), ecu_werkbank::rechte::Stufe::Flashen);
    }

    #[test]
    fn befunde_nur_fuer_ihre_verbindung() {
        let demo: Kontext = ("Demo".into(), Some("B-XY-1".into()));
        assert!(befunde_gueltig(Some(&demo), &demo));
        assert!(!befunde_gueltig(None, &demo), "ohne Vorprüfung nichts gültig");
        assert!(!befunde_gueltig(Some(&demo), &("ELM327 seriell".into(), Some("B-XY-1".into()))), "andere Verbindung");
        assert!(!befunde_gueltig(Some(&demo), &("Demo".into(), Some("B-AB-2".into()))), "anderes Fahrzeug");
    }

    #[test]
    fn befunde_rot_sperren_start() {
        let alle_ok = [befund(Punkt::Rechte, true, false), befund(Punkt::Datei, true, false)];
        assert!(!start_gesperrt(&alle_ok, &[]));
        let rot = [befund(Punkt::Rechte, true, false), befund(Punkt::Spannung, false, false)];
        assert!(start_gesperrt(&rot, &[Punkt::Spannung]), "nicht übergehbar: auch bestätigt gesperrt");
        let gelb = [befund(Punkt::Steuergeraet, false, true)];
        assert!(start_gesperrt(&gelb, &[]), "übergehbar, aber nicht bestätigt");
        assert!(!start_gesperrt(&gelb, &[Punkt::Steuergeraet]), "bestätigt");
    }
}
