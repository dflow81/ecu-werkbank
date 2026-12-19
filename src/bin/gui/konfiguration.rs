//! GUI: Konfiguration — Verbindung, Darstellung, Speicher & Sicherungen, Benutzerrechte.

use super::*;

impl App {
    pub(super) fn ui_konfiguration(&mut self, ui: &mut egui::Ui) {
        ui.heading(tr!("Konfiguration"));
        ui.add_space(6.0);

        ui.strong(tr!("Verbindung"));
        ui.label(tr!("Welcher Adapter angesprochen wird — die Kopfzeile zeigt den Status, hier wird er eingestellt."));
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_source("transport")
                .selected_text(match self.transport.as_str() {
                    "elm327" => tr!("ELM327 (USB/BT)"),
                    "wifi" => tr!("ELM327 WiFi"),
                    "doip" => tr!("DoIP (Ethernet)"),
                    "j2534" => tr!("J2534-Adapter"),
                    "demo" => tr!("🚗 Demo-Fahrzeug"),
                    _ => ecu_werkbank::can::anzeigename(),
                })
                .show_ui(ui, |ui| {
                    if ecu_werkbank::can::VERFUEGBAR {
                        ui.selectable_value(&mut self.transport, "socketcan".into(), ecu_werkbank::can::anzeigename());
                    }
                    ui.selectable_value(&mut self.transport, "elm327".into(), tr!("ELM327 (USB/BT)"));
                    ui.selectable_value(&mut self.transport, "wifi".into(), tr!("ELM327 WiFi"));
                    ui.selectable_value(&mut self.transport, "doip".into(), tr!("DoIP (Ethernet)"));
                    if cfg!(windows) {
                        ui.selectable_value(&mut self.transport, "j2534".into(), tr!("J2534-Adapter"));
                    }
                    ui.selectable_value(&mut self.transport, "demo".into(), tr!("🚗 Demo-Fahrzeug"));
                });
            if ui
                .add_enabled(!self.bus_beschaeftigt(), egui::Button::new("🔎 Automatisch erkennen"))
                .on_hover_text(tr!("Automatisch erkennen: CAN-Adapter oder DoIP (Ethernet)? Fragt nur lesend."))
                .clicked()
            {
                self.zugang_erkennen();
            }
            if ui.button(tr!("🔌 Verbindungstest")).on_hover_text(tr!("Adapter, Interface, Bitrate und Steuergeräte prüfen")).clicked() {
                self.verbindung_pruefen();
            }
        });
        match self.transport.as_str() {
            "socketcan" => {
                ui.horizontal(|ui| {
                    ui.label("iface:");
                    ui.add(egui::TextEdit::singleline(&mut self.iface).desired_width(64.0));
                    let (st, kurz, lang) = self.adapter_state();
                    dot(ui, stufe_color(st));
                    ui.label(kurz).on_hover_text(lang);
                });
                self.erkennung_anzeige(ui);
            }
            "wifi" => {
                ui.horizontal(|ui| {
                    ui.label("host:port:");
                    ui.add(egui::TextEdit::singleline(&mut self.port).desired_width(130.0));
                });
            }
            "doip" => {
                ui.horizontal(|ui| {
                    ui.label(tr!("Gateway-IP:"));
                    ui.add(egui::TextEdit::singleline(&mut self.port).desired_width(130.0).hint_text("169.254.1.10"));
                });
                self.erkennung_anzeige(ui);
            }
            "j2534" => {
                ui.horizontal(|ui| {
                    ui.label(tr!("Adapter/DLL:"));
                    ui.add(egui::TextEdit::singleline(&mut self.port).desired_width(160.0).hint_text("openport"));
                });
            }
            "demo" => {
                let cur = ecu_werkbank::sim::modell();
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr!("Simuliertes Fahrzeug:"));
                    egui::ComboBox::from_id_source("sim_modell").selected_text(cur.name()).show_ui(ui, |ui| {
                        let geladen = ecu_werkbank::sim::aufnahme().is_some();
                        for m in ecu_werkbank::sim::Modell::ALL.into_iter().chain(geladen.then_some(ecu_werkbank::sim::Modell::Aufnahme)) {
                            if ui.selectable_label(cur == m, m.name()).clicked() && cur != m {
                                ecu_werkbank::sim::set_modell(m);
                                self.tp_found.clear();
                                self.status = tr!("Simulation: {a} — Fehlerspeicher und Werte zurückgesetzt.", a = m.name());
                            }
                        }
                        if ui.selectable_label(false, tr!("Aufnahme laden…")).on_hover_text(tr!("Ein echtes Auto aus einem Mitschnitt nachspielen: mitschnitt.log, Ordner oder ZIP eines Diagnose-Pakets, Aufnahme-Datei")).clicked() {
                            if let Some(p) = rfd::FileDialog::new().add_filter(tr!("Mitschnitt oder Diagnose-Paket"), &["log", "zip", "aufnahme", "txt"]).set_title(tr!("Aufnahme laden")).pick_file() {
                                match ecu_werkbank::aufnahme::Fahrzeug::laden(&p) {
                                    Ok(f) => {
                                        ecu_werkbank::sim::aufnahme_setzen(f);
                                        self.tp_found.clear();
                                        self.status = tr!("Simulation aus Aufnahme: {a}", a = p.display());
                                    }
                                    Err(e) => self.status = tr!("Aufnahme nicht lesbar: {e}", e = format!("{e:#}")),
                                }
                            }
                        }
                    })
                    .response
                    .on_hover_text(tr!("Welches Fahrzeug simuliert wird. „Golf 6“ ist nach dem echten Scan nachgebaut (Steuergeräte, Kennungen, Fehler), „Polo 6R“ antwortet wie der echte Polo bei der Aufnahme."));
                });
                self.erkennung_anzeige(ui);
            }
            _ => {
                ui.horizontal(|ui| {
                    ui.label(tr!("Port:"));
                    ui.add(egui::TextEdit::singleline(&mut self.port).desired_width(120.0));
                });
            }
        }

        ui.add_space(10.0);
        ui.separator();
        ui.strong(tr!("Darstellung"));
        ui.horizontal(|ui| {
            let icon = if self.dark { tr!("☀ Hell") } else { tr!("🌙 Dunkel") };
            if ui.button(icon).clicked() {
                self.dark = !self.dark;
            }
            // Sprache: Deutsch + eingebaute + eigene Dateien im Datenordner (sprachen/)
            let aktuell = ecu_werkbank::i18n::sprache();
            let liste = ecu_werkbank::i18n::verfuegbar();
            let name = liste.iter().find(|(c, _)| *c == aktuell).map(|(_, n)| n.clone()).unwrap_or_else(|| aktuell.clone());
            egui::ComboBox::from_id_source("sprache").selected_text(format!("🌐 {name}")).width(110.0).show_ui(ui, |ui| {
                for (c, n) in &liste {
                    if ui.selectable_label(*c == aktuell, n).clicked() && *c != aktuell {
                        ecu_werkbank::i18n::set_sprache(c, true);
                    }
                }
                ui.separator();
                if ui.selectable_label(false, tr!("➕ Eigene Sprache…")).clicked() {
                    self.sprachvorlage = Some(String::new());
                }
            });
        });

        ui.add_space(10.0);
        ui.separator();
        ui.strong(tr!("Speicher & Sicherungen"));
        ui.label(tr!("Allgemeine Datensicherungen (alle Fahrzeuge, Labels, Einstellungen) — nicht zu verwechseln mit der Codier-Sicherung eines einzelnen Steuergeräts."));
        self.ui_datensicherung(ui);
        if ui.button(tr!("🔧 Codier-Sicherung öffnen")).on_hover_text(tr!("Codierung einzelner Steuergeräte sichern und wiederherstellen — unter „Fahrzeug & Service“.")).clicked() {
            self.tab = Tab::Sicherung;
        }

        ui.add_space(10.0);
        ui.separator();
        ui.strong(tr!("Benutzerrechte"));
        if ui.button(tr!("👤 Benutzer öffnen")).on_hover_text(tr!("Konten, Rollen und PINs verwalten — unter „Werkzeuge“.")).clicked() {
            self.tab = Tab::Benutzer;
        }
    }
}
