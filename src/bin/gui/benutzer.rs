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
    /// Kontendatei gerade nicht lesbar (z. B. gesperrt): nicht neu einrichten
    Unlesbar(String),
    /// Namen wählen
    Auswahl,
    /// Jemand ist angemeldet
    Angemeldet,
}

pub(super) fn anmeldung_zustand(geladen: &anyhow::Result<Option<Konten>>, angemeldet: bool) -> Anmeldung {
    match geladen {
        // Lesefehler (Rechte, Sperre …) heißt nicht „kaputt“: dann kein „Neu einrichten“
        Err(e) if e.chain().any(|u| u.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() != std::io::ErrorKind::InvalidData)) => Anmeldung::Unlesbar(format!("{e:#}")),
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

/// Leerlaufzeit bis jetzt; danach zählt eine neue Eingabe (`eingabe`) von vorn.
/// Erst messen, dann zurücksetzen: sonst löscht die erste Eingabe nach langem
/// Minimieren (kein Neuzeichnen) die ganze Leerlaufzeit.
pub(super) fn leerlauf_seit(letzte: &mut std::time::Instant, eingabe: bool) -> std::time::Duration {
    let seit = letzte.elapsed();
    if eingabe {
        *letzte = std::time::Instant::now();
    }
    seit
}

/// Warum „Benutzer wechseln“ gerade nicht geht (`None`: geht). Während eines
/// Eingriffs (Stellglied, Grundeinstellung, Schreiben) bleibt die Oberfläche mit
/// ihren Stopp-Knöpfen stehen.
pub(super) fn wechsel_gesperrt() -> Option<String> {
    rechte::freigabe::eine_aktiv().then(|| tr!("Nicht während ein Eingriff läuft — erst beenden oder stoppen."))
}

/// Warum ein Knopf für `aktion` gesperrt ist (`None`: erlaubt).
pub(super) fn sperrgrund(aktion: rechte::Aktion, sim: bool) -> Option<String> {
    if rechte::darf(aktion, sim) {
        return None;
    }
    Some(tr!("Braucht Stufe „{a}“ – 🔓 oben rechts", a = aktion.mindeststufe().name()))
}

/// Enter gilt als „Absenden“, wenn eines der übergebenen Felder gerade durch
/// Enter den Fokus verloren hat (Standard-egui-Idiom `lost_focus() && Enter`).
/// `Response::lost_focus()` fragt den Fokus live ab, statt ihn einzufrieren —
/// ein `request_focus()` auf dasselbe Feld VOR diesem Aufruf würde „gerade
/// verloren“ sofort wieder aufheben. Deshalb immer zuerst prüfen, danach erst
/// `request_focus()` aufrufen (siehe Anmeldefenster/PIN-Dialog).
fn enter_abgesendet(antworten: &[&egui::Response], ui: &egui::Ui) -> bool {
    antworten.iter().any(|r| r.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// Knopf, der nur mit ausreichender Stufe aktiv ist; sonst ausgegraut mit Hinweis.
pub(super) fn knopf(ui: &mut egui::Ui, aktion: rechte::Aktion, sim: bool, button: egui::Button) -> egui::Response {
    match sperrgrund(aktion, sim) {
        None => ui.add(button),
        Some(g) => ui.add_enabled(false, button).on_disabled_hover_text(g),
    }
}

impl App {
    /// [`knopf`] für die aktuelle Verbindung.
    pub(super) fn knopf_mit_stufe(&self, ui: &mut egui::Ui, aktion: rechte::Aktion, button: egui::Button) -> egui::Response {
        knopf(ui, aktion, self.backend().ist_simulation(), button)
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
    /// Namensfeld der Ersteinrichtung einmalig fokussiert (nicht jeden Rahmen,
    /// sonst könnte man nie ins PIN-Feld wechseln)
    ersteinrichtung_fokussiert: bool,
    /// PIN-Dialog zum Zurückholen der Stufe nach Leerlauf
    anheben: Option<String>,
    // Kontenverwaltung
    neu_name: String,
    neu_stufe: Stufe,
    neu_verwalten: bool,
    neu_pin: String,
    pin_neu: HashMap<String, String>,
    leerlauf_min: String,
    /// Breite des rechten Teils der oberen Leiste im letzten Bild (für den Umbruch)
    pub(super) rechts_breite: f32,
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
            ersteinrichtung_fokussiert: false,
            anheben: None,
            neu_name: String::new(),
            neu_stufe: Stufe::Lesen,
            neu_verwalten: false,
            neu_pin: String::new(),
            pin_neu: HashMap::new(),
            leerlauf_min,
            rechts_breite: 420.0,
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
                // eigene Stufe oder PIN evtl. geändert, Konto evtl. gelöscht
                rechte::konto_aktualisieren(&k);
                if !rechte::hat_konto() {
                    self.angemeldet = false;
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
        let eingabe = ctx.input(|i| !i.events.is_empty() || i.pointer.delta() != egui::Vec2::ZERO);
        let seit = leerlauf_seit(&mut self.benutzer.letzte_eingabe, eingabe);
        if let Some(k) = self.benutzer.konten() {
            rechte::leerlauf(seit, k.leerlauf());
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(30));
        self.pin_dialog(ctx);
        self.sprachvorlage_fenster(ctx);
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
                    let r_name = ui.add(egui::TextEdit::singleline(&mut b.name).hint_text(tr!("Name")).desired_width(220.0));
                    if !b.ersteinrichtung_fokussiert {
                        r_name.request_focus();
                        b.ersteinrichtung_fokussiert = true;
                    }
                    let r_pin = ui.add(egui::TextEdit::singleline(&mut b.pin).password(true).hint_text(tr!("PIN (mindestens 4 Zeichen)")).desired_width(220.0));
                    let r_pin2 = ui.add(egui::TextEdit::singleline(&mut b.pin2).password(true).hint_text(tr!("PIN wiederholen")).desired_width(220.0));
                    let enter = enter_abgesendet(&[&r_name, &r_pin, &r_pin2], ui);
                    if ui.button(tr!("Einrichten")).clicked() || enter {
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
                Anmeldung::Unlesbar(text) => {
                    ui.colored_label(egui::Color32::from_rgb(220, 80, 60), tr!("Die Kontendatei lässt sich gerade nicht lesen:"));
                    ui.label(&text);
                    ui.add_space(8.0);
                    ui.label(tr!("Die Datei ist nicht beschädigt, nur nicht lesbar (z. B. fehlende Rechte). Bitte die Ursache beheben."));
                    if ui.button(tr!("Erneut versuchen")).clicked() {
                        b.geladen = Konten::laden(&rechte::konten_pfad());
                        b.meldung.clear();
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
                        let enter = enter_abgesendet(&[&r], ui);
                        r.request_focus();
                        if ui.button(tr!("Anmelden")).clicked() || enter {
                            match b.konten().and_then(|k| k.finden(&n)).cloned().map(|k| rechte::pin_anmelden(&k, &b.pin)) {
                                Some(Ok(())) => {
                                    b.angemeldet = true;
                                    b.gewaehlt = None;
                                    b.meldung.clear();
                                }
                                Some(Err(e)) => b.meldung = format!("{e:#}"),
                                None => b.meldung = tr!("PIN falsch."),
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
        let gesperrt = wechsel_gesperrt();
        let knopf = ui.add_enabled(gesperrt.is_none(), egui::Button::new(tr!("Benutzer wechseln"))).on_disabled_hover_text(gesperrt.unwrap_or_default());
        if knopf.clicked() {
            rechte::abmelden();
            self.benutzer.angemeldet = false;
            self.benutzer.gewaehlt = None;
            self.benutzer.meldung.clear();
        }
        if wirksam < konto && ui.button(tr!("🔓 {a}", a = konto.name())).on_hover_text(tr!("Nach Leerlauf: Stufe mit der PIN zurückholen")).clicked() {
            self.benutzer.anheben = Some(String::new());
        }
        ui.label(format!("👤 {name} · {}", wirksam.name())).on_hover_text(tr!("Angemeldet; wirksame Stufe (nach Leerlauf „Lesen & Werkstatt“)"));
        // kurz sichtbar, Erklärung im Tooltip: die obere Leiste ist schmal
        if self.backend().ist_simulation() {
            ui.label(egui::RichText::new(tr!("Simulation")).color(egui::Color32::from_rgb(230, 160, 40)).strong())
                .on_hover_text(tr!("Simulation – alles bis Codieren erlaubt, nichts wird ins Eingriffsprotokoll geschrieben"));
        }
    }

    /// „Eigene Sprache“: Vorlage zum Übersetzen in den Datenordner schreiben.
    fn sprachvorlage_fenster(&mut self, ctx: &egui::Context) {
        let Some(mut code) = self.sprachvorlage.take() else { return };
        let mut offen = true;
        let mut fertig = false;
        egui::Window::new(tr!("🌐 Eigene Sprache")).collapsible(false).resizable(false).open(&mut offen).show(ctx, |ui| {
            ui.label(tr!("Schreibt eine Vorlage mit allen Texten. Rechts die Übersetzung eintragen; leere Zeilen bleiben deutsch. Die Sprache erscheint danach im Menü (nach Neustart vollständig)."));
            ui.horizontal(|ui| {
                ui.label(tr!("Sprachkürzel:"));
                ui.add(egui::TextEdit::singleline(&mut code).hint_text("fr").desired_width(50.0));
                if ui.button(tr!("Vorlage schreiben")).clicked() {
                    match ecu_werkbank::i18n::vorlage_schreiben(&code, None) {
                        Ok(p) => {
                            let (da, alle) = ecu_werkbank::i18n::abdeckung(&code.trim().to_lowercase());
                            self.status = tr!("Vorlage geschrieben: {a}  ({da} von {alle} Texten übersetzt)", a = p.display(), da = da, alle = alle);
                            fertig = true;
                        }
                        Err(e) => self.status = format!("{e:#}"),
                    }
                }
            });
        });
        if offen && !fertig {
            self.sprachvorlage = Some(code);
        }
    }

    fn pin_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut pin) = self.benutzer.anheben.take() else { return };
        let mut offen = true;
        let mut fertig = false;
        egui::Window::new(tr!("🔓 Stufe zurückholen")).collapsible(false).resizable(false).open(&mut offen).show(ctx, |ui| {
            ui.label(tr!("PIN:"));
            let r = ui.add(egui::TextEdit::singleline(&mut pin).password(true).desired_width(140.0));
            let enter = enter_abgesendet(&[&r], ui);
            r.request_focus();
            if ui.button(tr!("OK")).clicked() || enter {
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
        ui.label(tr!("Stufen: „Lesen & Werkstatt“ (Fehler lesen und löschen, Service, Stellglieder, Grundeinstellung), „Codieren“ (Codierung, Anpassungen, Login am Steuergerät, Speicher lesen), „Flashen“ (Software aufspielen). Ab „Codieren“ ist eine PIN nötig."));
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
                        ui.selectable_value(&mut stufe, s, s.name());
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
            ui.add(egui::TextEdit::singleline(&mut b.neu_pin).password(true).hint_text(tr!("PIN (Pflicht ab Codieren und zum Verwalten)")).desired_width(150.0));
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

/// Nur Tests: die Anmeldung ist prozessweit. Tests, die `rechte::anmelden` rufen, nehmen
/// diese Sperre, sonst meldet ein parallel laufender Test ein anderes Konto an.
#[cfg(test)]
pub(super) static ANMELDE_SPERRE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leerlauf_zaehlt_vor_der_neuen_eingabe() {
        // Fenster lange minimiert: die erste Eingabe darf die Leerlaufzeit nicht löschen
        let vor = std::time::Duration::from_secs(20 * 60);
        let mut letzte = std::time::Instant::now() - vor;
        assert!(leerlauf_seit(&mut letzte, true) >= vor);
        assert!(letzte.elapsed() < std::time::Duration::from_secs(1), "danach neu gezählt");
    }

    #[test]
    fn kein_wechsel_waehrend_einer_freigabe() {
        use ecu_werkbank::rechte::{mit_freigabe, Aktion, Ziel};
        mit_freigabe(Aktion::FehlerLoeschen, Ziel::uds(0x7E0), true, false, |_| {
            assert!(wechsel_gesperrt().is_some(), "läuft ein Eingriff, kein Benutzerwechsel");
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn sperrgrund_nach_stufe_und_simulation() {
        use ecu_werkbank::rechte::{Aktion, Konto};
        let _s = ANMELDE_SPERRE.lock().unwrap_or_else(|e| e.into_inner());
        let azubi: Konto = toml::from_str("name = \"Azubi\"\nstufe = \"Lesen\"\nverwalten = false\n").unwrap();
        ecu_werkbank::rechte::anmelden(&azubi);
        assert_eq!(sperrgrund(Aktion::FehlerLoeschen, false), None, "Lesen & Werkstatt darf löschen");
        assert_eq!(sperrgrund(Aktion::Codieren, true), None, "Simulation erlaubt Codieren");
        let g = sperrgrund(Aktion::Codieren, false).expect("Lese-Konto am echten Auto gesperrt");
        assert!(g.contains(&ecu_werkbank::rechte::Stufe::Codieren.name()) && g.contains('🔓'), "{g}");
        assert!(sperrgrund(Aktion::Experte, false).is_some(), "freier Experten-Bereich braucht Codieren");
        assert_eq!(sperrgrund(Aktion::Stellglied, false), None, "Katalog-Stellglied bleibt Stufe 1");
        assert_eq!(sperrgrund(Aktion::Flashen, true), None, "Simulation erlaubt Flashen");
        assert!(sperrgrund(Aktion::Flashen, false).is_some(), "Lese-Konto darf am echten Auto nicht flashen");
    }

    #[test]
    fn anmeldung_zustand_aus_kontendatei() {
        let k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        assert_eq!(anmeldung_zustand(&Ok(None), false), Anmeldung::Ersteinrichtung);
        assert!(matches!(anmeldung_zustand(&Err(anyhow::anyhow!("kaputt")), false), Anmeldung::Kaputt(t) if t.contains("kaputt")));
        assert_eq!(anmeldung_zustand(&Ok(Some(k.clone())), false), Anmeldung::Auswahl);
        assert_eq!(anmeldung_zustand(&Ok(Some(k)), true), Anmeldung::Angemeldet);
    }

    #[test]
    fn lesefehler_ist_nicht_kaputt() {
        // z. B. Datei gerade gesperrt: nicht „Neu einrichten“ anbieten
        let gesperrt = anyhow::Error::from(std::io::Error::from(std::io::ErrorKind::PermissionDenied)).context("benutzer.toml lesen");
        assert!(matches!(anmeldung_zustand(&Err(gesperrt), false), Anmeldung::Unlesbar(_)));
        let kein_text = anyhow::Error::from(std::io::Error::from(std::io::ErrorKind::InvalidData));
        assert!(matches!(anmeldung_zustand(&Err(kein_text), false), Anmeldung::Kaputt(_)), "kein UTF-8 = beschädigt");
    }

    #[test]
    fn fotomodus_meldet_vorfuehrung_an_ausser_anmeldung_gewuenscht() {
        let _s = ANMELDE_SPERRE.lock().unwrap_or_else(|e| e.into_inner());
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

    fn enter_taste() -> egui::RawInput {
        egui::RawInput {
            events: vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
            ..Default::default()
        }
    }

    #[test]
    fn enter_meldet_mit_pin_an_trotz_request_focus_jeden_rahmens() {
        // Regressionstest für einen echten Bug: `Response::lost_focus()` fragt den
        // Fokus-Zustand live ab (nicht eingefroren) — ein `request_focus()` auf
        // dasselbe Feld VOR der Prüfung hebt „gerade verloren“ sofort wieder auf.
        // Das PIN-Feld rief `request_focus()` bisher vor der Enter-Prüfung auf und
        // konnte Enter dadurch nie erkennen.
        let _s = ANMELDE_SPERRE.lock().unwrap_or_else(|e| e.into_inner());
        let k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        let mut app = App::new();
        app.benutzer.geladen = Ok(Some(k));
        app.benutzer.angemeldet = false;
        app.benutzer.gewaehlt = Some("Meister".into());
        app.benutzer.pin = "4711".into();
        let ctx = egui::Context::default();
        // Bild 1: Feld erscheint und bekommt den Fokus (wie nach einem Klick hinein).
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.anmeldefenster(ui, Anmeldung::Auswahl));
        });
        // Bild 2: Enter drücken, während das PIN-Feld aus Bild 1 fokussiert ist.
        let _ = ctx.run(enter_taste(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.anmeldefenster(ui, Anmeldung::Auswahl));
        });
        assert!(app.benutzer.angemeldet, "Enter im PIN-Feld muss anmelden, auch wenn request_focus() bei jedem Bild erneut aufgerufen wird");
    }

    #[test]
    fn enter_richtet_erstes_konto_ein() {
        // Bisher fehlte im Ersteinrichtungs-Formular jede Enter-Behandlung —
        // nur der Knopf „Einrichten“ konnte absenden.
        let _s = ANMELDE_SPERRE.lock().unwrap_or_else(|e| e.into_inner());
        let mut app = App::new();
        app.benutzer.geladen = Ok(None);
        app.benutzer.angemeldet = false;
        app.benutzer.name = "Meister".into();
        app.benutzer.pin = "4711".into();
        app.benutzer.pin2 = "4711".into();
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.anmeldefenster(ui, Anmeldung::Ersteinrichtung));
        });
        let _ = ctx.run(enter_taste(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.anmeldefenster(ui, Anmeldung::Ersteinrichtung));
        });
        assert!(app.benutzer.angemeldet, "Enter im Ersteinrichtungs-Formular muss das Konto anlegen und anmelden");
    }

    #[test]
    fn enter_holt_stufe_im_pin_dialog_zurueck() {
        let _s = ANMELDE_SPERRE.lock().unwrap_or_else(|e| e.into_inner());
        let k = Konten::erstes_anlegen("Meister", "4711").unwrap();
        rechte::anmelden(k.liste().first().unwrap());
        rechte::leerlauf(std::time::Duration::from_secs(99_999), std::time::Duration::from_secs(60));
        assert!(rechte::angemeldet().2 < rechte::angemeldet().1, "nach Leerlauf abgesunken");
        let mut app = App::new();
        app.benutzer.anheben = Some("4711".into());
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| app.pin_dialog(ctx));
        let _ = ctx.run(enter_taste(), |ctx| app.pin_dialog(ctx));
        assert_eq!(rechte::angemeldet().2, rechte::angemeldet().1, "Enter im PIN-Dialog muss die Stufe zurückholen");
    }
}
