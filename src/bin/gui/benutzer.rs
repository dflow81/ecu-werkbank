//! GUI: Anmeldung, Benutzerleiste, Leerlauf und Kontenverwaltung.

use super::*;
use ecu_werkbank::rechte::{self, Konten, Stufe};

/// Was beim Start zu sehen ist.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Anmeldung {
    /// Noch keine Kontendatei: erstes Konto anlegen
    Ersteinrichtung,
    /// Kontendatei beschädigt oder unstimmig
    Kaputt(String),
    /// Namen wählen
    Auswahl,
    /// Jemand ist angemeldet
    Angemeldet,
}

pub(super) fn anmeldung_zustand(geladen: &anyhow::Result<Option<Konten>>, angemeldet: bool) -> Anmeldung {
    match geladen {
        Err(e) => Anmeldung::Kaputt(format!("{e:#}")),
        Ok(None) => Anmeldung::Ersteinrichtung,
        Ok(Some(_)) if angemeldet => Anmeldung::Angemeldet,
        Ok(Some(_)) => Anmeldung::Auswahl,
    }
}

/// Zustand beim Start. Im Fotomodus (Handbuch-Bilder, `foto`) wird ohne
/// Anmeldung ein Lese-Konto „Vorführung“ benutzt, außer das Bild soll das
/// Anmeldefenster zeigen (`anmeldung_zeigen`, Umgebungsvariable VAG_ANMELDUNG).
pub(super) fn startzustand(geladen: anyhow::Result<Option<Konten>>, foto: bool, anmeldung_zeigen: bool) -> (anyhow::Result<Option<Konten>>, bool) {
    if !foto || anmeldung_zeigen {
        return (geladen, false);
    }
    let mut k = Konten::default();
    match k.anlegen(&tr!("Vorführung"), Stufe::Lesen, false, None) {
        Ok(()) => {
            if let Some(konto) = k.liste().first() {
                rechte::anmelden(konto);
            }
            (Ok(Some(k)), true)
        }
        Err(_) => (geladen, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anmeldung_zustand_aus_kontendatei() {
        let k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        assert_eq!(anmeldung_zustand(&Ok(None), false), Anmeldung::Ersteinrichtung);
        assert!(matches!(anmeldung_zustand(&Err(anyhow::anyhow!("kaputt")), false), Anmeldung::Kaputt(t) if t.contains("kaputt")));
        assert_eq!(anmeldung_zustand(&Ok(Some(k.clone())), false), Anmeldung::Auswahl);
        assert_eq!(anmeldung_zustand(&Ok(Some(k)), true), Anmeldung::Angemeldet);
    }

    #[test]
    fn fotomodus_meldet_vorfuehrung_an_ausser_anmeldung_gewuenscht() {
        let (g, an) = startzustand(Ok(None), true, false);
        assert!(an);
        assert_eq!(anmeldung_zustand(&g, an), Anmeldung::Angemeldet);
        assert_eq!(rechte::angemeldet().2, Stufe::Lesen);
        // Bild vom Anmeldefenster: VAG_ANMELDUNG
        let (g, an) = startzustand(Ok(None), true, true);
        assert_eq!(anmeldung_zustand(&g, an), Anmeldung::Ersteinrichtung);
        // ohne Fotomodus: wie die Datei sagt
        let k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        let (g, an) = startzustand(Ok(Some(k)), false, false);
        assert_eq!(anmeldung_zustand(&g, an), Anmeldung::Auswahl);
    }
}

/// Zustand der Anmeldung und der Kontenverwaltung in der Oberfläche.
pub(super) struct BenutzerUi {
    geladen: anyhow::Result<Option<Konten>>,
    angemeldet: bool,
    gewaehlt: Option<String>,
    name: String,
    pin: String,
    pin2: String,
    meldung: String,
    letzte_eingabe: std::time::Instant,
    /// PIN-Dialog zum Zurückholen der Stufe nach Leerlauf
    anheben: Option<String>,
    // Kontenverwaltung
    neu_name: String,
    neu_stufe: Stufe,
    neu_verwalten: bool,
    neu_pin: String,
    pin_neu: HashMap<String, String>,
    leerlauf_min: String,
}

impl BenutzerUi {
    pub(super) fn laden() -> Self {
        let geladen = Konten::laden(&rechte::konten_pfad());
        let leerlauf_min = match &geladen {
            Ok(Some(k)) => (k.leerlauf().as_secs() / 60).to_string(),
            _ => ecu_werkbank::rechte::konten::LEERLAUF_STANDARD_MIN.to_string(),
        };
        let foto = std::env::var_os("VAG_FOTO").is_some() || std::env::var_os("VAG_FILM").is_some();
        let (geladen, angemeldet) = startzustand(geladen, foto, std::env::var_os("VAG_ANMELDUNG").is_some());
        BenutzerUi {
            geladen,
            angemeldet,
            gewaehlt: None,
            name: String::new(),
            pin: String::new(),
            pin2: String::new(),
            meldung: String::new(),
            letzte_eingabe: std::time::Instant::now(),
            anheben: None,
            neu_name: String::new(),
            neu_stufe: Stufe::Lesen,
            neu_verwalten: false,
            neu_pin: String::new(),
            pin_neu: HashMap::new(),
            leerlauf_min,
        }
    }

    fn konten(&self) -> Option<&Konten> {
        self.geladen.as_ref().ok().and_then(|k| k.as_ref())
    }

    /// Ist die angemeldete Person Verwalter?
    pub(super) fn ist_verwalter(&self) -> bool {
        let (name, _, _) = rechte::angemeldet();
        self.angemeldet && self.konten().and_then(|k| k.finden(&name)).is_some_and(|k| k.verwalten)
    }

    fn speichern(&mut self, k: Konten) {
        match k.speichern(&rechte::konten_pfad()) {
            Ok(()) => {
                // eigene Stufe evtl. geändert: Sitzung auffrischen
                let (name, _, _) = rechte::angemeldet();
                if let Some(konto) = k.finden(&name) {
                    rechte::anmelden(konto);
                }
                self.geladen = Ok(Some(k));
                self.meldung = tr!("Gespeichert.");
            }
            Err(e) => self.meldung = format!("{e:#}"),
        }
    }
}

impl App {
    /// Anmeldung, Leerlauf und aktuelles Fahrzeug. `true`: nur das Anmeldefenster zeigen.
    pub(super) fn benutzer_tick(&mut self, ctx: &egui::Context) -> bool {
        rechte::fahrzeug_setzen(self.active_vehicle.clone());
        let zustand = anmeldung_zustand(&self.benutzer.geladen, self.benutzer.angemeldet);
        if zustand != Anmeldung::Angemeldet {
            egui::CentralPanel::default().show(ctx, |ui| self.anmeldefenster(ui, zustand));
            return true;
        }
        // Leerlauf: jede Eingabe zählt
        if ctx.input(|i| !i.events.is_empty() || i.pointer.delta() != egui::Vec2::ZERO) {
            self.benutzer.letzte_eingabe = std::time::Instant::now();
        }
        if let Some(k) = self.benutzer.konten() {
            rechte::leerlauf(self.benutzer.letzte_eingabe.elapsed(), k.leerlauf());
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(30));
        self.pin_dialog(ctx);
        false
    }

    fn anmeldefenster(&mut self, ui: &mut egui::Ui, zustand: Anmeldung) {
        let b = &mut self.benutzer;
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.heading("ECUWerkbank");
            ui.add_space(12.0);
            match zustand {
                Anmeldung::Ersteinrichtung => {
                    ui.strong(tr!("Erstes Konto einrichten"));
                    ui.label(tr!("Das erste Konto verwaltet die Benutzer und hat die Stufe „Codieren“. Weitere Konten legst du danach im Reiter „Benutzer“ an."));
                    ui.add_space(8.0);
                    ui.add(egui::TextEdit::singleline(&mut b.name).hint_text(tr!("Name")).desired_width(220.0));
                    ui.add(egui::TextEdit::singleline(&mut b.pin).password(true).hint_text(tr!("PIN (mindestens 4 Zeichen)")).desired_width(220.0));
                    ui.add(egui::TextEdit::singleline(&mut b.pin2).password(true).hint_text(tr!("PIN wiederholen")).desired_width(220.0));
                    if ui.button(tr!("Einrichten")).clicked() {
                        if b.pin != b.pin2 {
                            b.meldung = tr!("Die beiden PINs sind verschieden.");
                        } else {
                            match Konten::erstes_anlegen(&b.name, &b.pin).and_then(|k| k.speichern(&rechte::konten_pfad()).map(|()| k)) {
                                Ok(k) => {
                                    if let Some(konto) = k.liste().first() {
                                        rechte::anmelden(konto);
                                    }
                                    b.geladen = Ok(Some(k));
                                    b.angemeldet = true;
                                    b.pin.clear();
                                    b.pin2.clear();
                                    b.meldung.clear();
                                }
                                Err(e) => b.meldung = format!("{e:#}"),
                            }
                        }
                    }
                }
                Anmeldung::Kaputt(text) => {
                    ui.colored_label(egui::Color32::from_rgb(220, 80, 60), tr!("Die Kontendatei lässt sich nicht verwenden:"));
                    ui.label(&text);
                    ui.add_space(8.0);
                    ui.label(tr!("„Neu einrichten“ legt die alte Datei beiseite (sie wird nicht gelöscht). Protokolle und Fahrzeugdaten bleiben erhalten."));
                    if ui.button(tr!("Neu einrichten")).clicked() {
                        let p = rechte::konten_pfad();
                        let ziel = p.with_extension(format!("toml.kaputt-{}", ecu_werkbank::report::unix_now()));
                        match std::fs::rename(&p, &ziel) {
                            Ok(()) => b.geladen = Ok(None),
                            Err(e) => b.meldung = format!("{e:#}"),
                        }
                    }
                }
                Anmeldung::Auswahl => {
                    ui.strong(tr!("Wer arbeitet?"));
                    ui.add_space(6.0);
                    let namen: Vec<(String, bool)> = b.konten().map(|k| k.liste().iter().map(|k| (k.name.clone(), k.hat_pin())).collect()).unwrap_or_default();
                    for (n, pin) in &namen {
                        if ui.add(egui::Button::new(n).min_size(egui::vec2(220.0, 28.0))).clicked() {
                            if *pin {
                                b.gewaehlt = Some(n.clone());
                                b.pin.clear();
                            } else if let Some(k) = b.konten().and_then(|k| k.finden(n)).cloned() {
                                rechte::anmelden(&k);
                                b.angemeldet = true;
                                b.meldung.clear();
                            }
                        }
                    }
                    if let Some(n) = b.gewaehlt.clone() {
                        ui.add_space(8.0);
                        ui.label(tr!("PIN für {a}:", a = n));
                        let r = ui.add(egui::TextEdit::singleline(&mut b.pin).password(true).desired_width(160.0));
                        r.request_focus();
                        if ui.button(tr!("Anmelden")).clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                            match b.konten().and_then(|k| k.finden(&n)).cloned() {
                                Some(k) if k.pin_pruefen(&b.pin) => {
                                    rechte::anmelden(&k);
                                    b.angemeldet = true;
                                    b.gewaehlt = None;
                                    b.meldung.clear();
                                }
                                _ => b.meldung = tr!("PIN falsch."),
                            }
                            b.pin.clear();
                        }
                    }
                }
                Anmeldung::Angemeldet => {}
            }
            if !b.meldung.is_empty() {
                ui.add_space(8.0);
                ui.colored_label(egui::Color32::from_rgb(220, 80, 60), &b.meldung);
            }
        });
        if self.benutzer.angemeldet {
            self.benutzer.letzte_eingabe = std::time::Instant::now();
        }
    }

    /// Rechts in der oberen Leiste: wer, welche Stufe, wechseln, 🔓.
    pub(super) fn benutzer_leiste(&mut self, ui: &mut egui::Ui) {
        let (name, konto, wirksam) = rechte::angemeldet();
        if ui.button(tr!("Benutzer wechseln")).clicked() {
            rechte::abmelden();
            self.benutzer.angemeldet = false;
            self.benutzer.gewaehlt = None;
            self.benutzer.meldung.clear();
        }
        if wirksam < konto && ui.button(tr!("🔓 {a}", a = konto.name())).on_hover_text(tr!("Nach Leerlauf: Stufe mit der PIN zurückholen")).clicked() {
            self.benutzer.anheben = Some(String::new());
        }
        ui.label(format!("👤 {name} · {}", wirksam.name())).on_hover_text(tr!("Angemeldet; wirksame Stufe (nach Leerlauf „Lesen & Werkstatt“)"));
        if self.backend().ist_simulation() {
            ui.weak(tr!("Simulation – alles bis Codieren erlaubt"));
        }
    }

    fn pin_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut pin) = self.benutzer.anheben.take() else { return };
        let mut offen = true;
        let mut fertig = false;
        egui::Window::new(tr!("🔓 Stufe zurückholen")).collapsible(false).resizable(false).open(&mut offen).show(ctx, |ui| {
            ui.label(tr!("PIN:"));
            let r = ui.add(egui::TextEdit::singleline(&mut pin).password(true).desired_width(140.0));
            r.request_focus();
            if ui.button(tr!("OK")).clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                match rechte::anheben(&pin) {
                    Ok(()) => fertig = true,
                    Err(e) => self.status = format!("{e:#}"),
                }
                pin.clear();
            }
        });
        if offen && !fertig {
            self.benutzer.anheben = Some(pin);
        }
    }

    /// Reiter „Benutzer“ (nur für Verwalter).
    pub(super) fn ui_benutzer(&mut self, ui: &mut egui::Ui) {
        ui.heading(tr!("👥 Benutzer"));
        if !self.benutzer.ist_verwalter() {
            ui.label(tr!("Nur für Verwalter."));
            return;
        }
        let (_, konto, wirksam) = rechte::angemeldet();
        if wirksam < konto {
            ui.label(tr!("Nach Leerlauf: erst oben mit 🔓 und PIN die Stufe zurückholen."));
            return;
        }
        ui.label(tr!("Stufen: „Lesen & Werkstatt“ (Fehler lesen und löschen, Service, Stellglieder, Grundeinstellung), „Codieren“ (Codierung, Anpassungen, Login am Steuergerät, Speicher lesen), „Flashen“ (noch ohne Funktion). Ab „Codieren“ ist eine PIN nötig."));
        ui.add_space(6.0);
        let Some(mut k) = self.benutzer.konten().cloned() else { return };
        let mut geaendert: Option<anyhow::Result<()>> = None;
        egui::Grid::new("konten").striped(true).num_columns(5).show(ui, |ui| {
            ui.strong(tr!("Name"));
            ui.strong(tr!("Stufe"));
            ui.strong(tr!("Verwalten"));
            ui.strong(tr!("PIN"));
            ui.strong("");
            ui.end_row();
            for konto in k.liste().to_vec() {
                ui.label(&konto.name);
                let mut stufe = konto.stufe;
                egui::ComboBox::from_id_source(("stufe", &konto.name)).selected_text(stufe.name()).show_ui(ui, |ui| {
                    for s in Stufe::ALLE {
                        let text = if s == Stufe::Flashen { tr!("{a} (noch ohne Funktion)", a = s.name()) } else { s.name() };
                        ui.selectable_value(&mut stufe, s, text);
                    }
                });
                if stufe != konto.stufe {
                    geaendert = Some(k.stufe_setzen(&konto.name, stufe));
                }
                let mut v = konto.verwalten;
                if ui.checkbox(&mut v, "").changed() {
                    geaendert = Some(k.verwalten_setzen(&konto.name, v));
                }
                ui.horizontal(|ui| {
                    let feld = self.benutzer.pin_neu.entry(konto.name.clone()).or_default();
                    ui.add(egui::TextEdit::singleline(feld).password(true).hint_text(tr!("neue PIN")).desired_width(90.0));
                    if ui.button(tr!("setzen")).clicked() {
                        let p = feld.clone();
                        feld.clear();
                        geaendert = Some(k.pin_setzen(&konto.name, if p.is_empty() { None } else { Some(p.as_str()) }));
                    }
                });
                if ui.button(tr!("🗑 Löschen")).clicked() {
                    geaendert = Some(k.loeschen(&konto.name));
                }
                ui.end_row();
            }
        });
        ui.add_space(8.0);
        ui.strong(tr!("Neues Konto"));
        ui.horizontal_wrapped(|ui| {
            let b = &mut self.benutzer;
            ui.add(egui::TextEdit::singleline(&mut b.neu_name).hint_text(tr!("Name")).desired_width(140.0));
            egui::ComboBox::from_id_source("neu_stufe").selected_text(b.neu_stufe.name()).show_ui(ui, |ui| {
                for s in Stufe::ALLE {
                    ui.selectable_value(&mut b.neu_stufe, s, s.name());
                }
            });
            ui.checkbox(&mut b.neu_verwalten, tr!("Verwalten"));
            ui.add(egui::TextEdit::singleline(&mut b.neu_pin).password(true).hint_text(tr!("PIN (ab Codieren Pflicht)")).desired_width(150.0));
            if ui.button(tr!("➕ Anlegen")).clicked() {
                let pin = (!b.neu_pin.is_empty()).then_some(b.neu_pin.as_str());
                let r = k.anlegen(&b.neu_name, b.neu_stufe, b.neu_verwalten, pin);
                if r.is_ok() {
                    b.neu_name.clear();
                    b.neu_pin.clear();
                }
                geaendert = Some(r);
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(tr!("Nach so vielen Minuten ohne Eingabe auf „Lesen & Werkstatt“ zurück:"));
            ui.add(egui::TextEdit::singleline(&mut self.benutzer.leerlauf_min).desired_width(40.0));
            if ui.button(tr!("übernehmen")).clicked() {
                geaendert = Some(match self.benutzer.leerlauf_min.trim().parse::<u32>() {
                    Ok(m) => k.leerlauf_setzen(m),
                    Err(_) => Err(anyhow::anyhow!(tr!("Bitte eine Zahl eingeben."))),
                });
            }
        });
        match geaendert {
            Some(Ok(())) => self.benutzer.speichern(k),
            Some(Err(e)) => self.benutzer.meldung = format!("{e:#}"),
            None => {}
        }
        if !self.benutzer.meldung.is_empty() {
            ui.add_space(6.0);
            ui.label(&self.benutzer.meldung);
        }
    }
}
