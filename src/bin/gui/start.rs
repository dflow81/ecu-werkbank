//! GUI: Startseite (Übersicht)

use super::*;

/// Einstieg, den ein Klick auf der Übersicht auslöst.
pub(super) enum Einstieg {
    /// Ein Steuergerät aus der Tabelle „Letzter Scan“ (Index im Scan).
    Modul(usize),
    Fehlerspeicher,
    Service,
    Bericht,
}

impl App {
    /// Kennzahlen-Karten „Letzter Scan“, „Steuergeräte“, „Fehlerspeicher“ +
    /// direkte Einstiege + Tabelle „Letzter Scan“ mit allen Modulen. Liefert
    /// den angeklickten Einstieg und den „Blick“ (für Kilometerstand,
    /// Wartung und Hinweiszeile darunter — hier nur einmal berechnet).
    pub(super) fn fahrzeug_blick(&self, ui: &mut egui::Ui, v: &ecu_werkbank::vehicle::Vehicle) -> (Option<Einstieg>, ecu_werkbank::blick::Blick) {
        use ecu_werkbank::blick::vor_text;
        let b = ecu_werkbank::blick::blick(v);
        ui.add_space(8.0);
        // ---- Kennzahlen ----
        let karte = |ui: &mut egui::Ui, st: Option<Stufe>, titel: &str, wert: String, unten: String| {
            platz(ui, 215.0);
            egui::Frame::group(ui.style()).inner_margin(egui::Margin::symmetric(12.0, 8.0)).show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(200.0);
                    ui.set_min_height(70.0);
                    ui.horizontal(|ui| {
                        if let Some(st) = st {
                            dot(ui, stufe_color(st));
                        }
                        ui.weak(ecu_werkbank::i18n::t(titel));
                    });
                    ui.add(egui::Label::new(egui::RichText::new(wert).size(19.0).strong()).truncate());
                    if !unten.is_empty() {
                        ui.add(egui::Label::new(egui::RichText::new(unten).small().weak()).wrap());
                    }
                });
            });
        };
        ui.horizontal_wrapped(|ui| {
            match &b.letzter_scan {
                Some((d, tage)) => karte(
                    ui,
                    Some(if *tage > 180 { Stufe::Hinweis } else { Stufe::Gut }),
                    trn!("Letzter Scan"),
                    vor_text(*tage),
                    d.clone(),
                ),
                None => karte(ui, Some(Stufe::Hinweis), trn!("Letzter Scan"), "—".into(), tr!("noch keiner")),
            }
            match b.steuergeraete {
                Some(n) => karte(ui, None, trn!("Steuergeräte"), n.to_string(), tr!("erkannt")),
                None => karte(ui, None, trn!("Steuergeräte"), "—".into(), String::new()),
            }
            match b.fehler {
                Some(n) => {
                    let st = if n == 0 { Stufe::Gut } else if b.module_liste.iter().any(|m| m.stufe == Some(Stufe::Warnung)) { Stufe::Warnung } else { Stufe::Hinweis };
                    let vergleich = match b.fehler_vorher {
                        Some(p) if p < n => tr!("{a} mehr als beim Scan davor", a = n - p),
                        Some(p) if p > n => tr!("{a} weniger als beim Scan davor", a = p - n),
                        Some(_) => tr!("wie beim Scan davor"),
                        None => tr!("erster Scan"),
                    };
                    karte(ui, Some(st), trn!("Fehlerspeicher"), tr!("{a} Eintrag(e)", a = n), vergleich);
                }
                None => karte(ui, Some(Stufe::Hinweis), trn!("Fehlerspeicher"), "—".into(), tr!("noch kein Scan")),
            }
        });

        // ---- Direkte Einstiege, sobald ein Scan vorliegt ----
        let mut ziel = None;
        if b.letzter_scan.is_some() {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr!("Fehlerspeicher öffnen")).clicked() {
                    ziel = Some(Einstieg::Fehlerspeicher);
                }
                if ui.button(tr!("Service-Anzeige")).clicked() {
                    ziel = Some(Einstieg::Service);
                }
                if ui.button(tr!("Bericht öffnen")).clicked() {
                    ziel = Some(Einstieg::Bericht);
                }
            });

            // ---- Tabelle „Letzter Scan“: alle Module, Klick öffnet die Diagnoseansicht ----
            ui.add_space(10.0);
            ui.strong(tr!("Letzter Scan"));
            egui::Grid::new("letzter_scan_tabelle").striped(true).num_columns(3).spacing([16.0, 4.0]).show(ui, |ui| {
                ui.strong(tr!("Adresse"));
                ui.strong(tr!("Steuergerät"));
                ui.strong(tr!("Status"));
                ui.end_row();
                for m in &b.module_liste {
                    let gewaehlt = |ui: &mut egui::Ui, text: String, farbe: Option<egui::Color32>| {
                        let r = ui.add(egui::Label::new(match farbe {
                            Some(c) => egui::RichText::new(text).color(c),
                            None => egui::RichText::new(text),
                        }).sense(egui::Sense::click()));
                        r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                    };
                    let mut klick = false;
                    klick |= gewaehlt(ui, m.adresse.clone(), None);
                    klick |= gewaehlt(ui, m.name.clone(), None);
                    klick |= gewaehlt(ui, m.status.clone(), m.stufe.map(stufe_color));
                    if klick {
                        ziel = Some(Einstieg::Modul(m.index));
                    }
                    ui.end_row();
                }
            });
        }
        (ziel, b)
    }

    pub(super) fn ui_start(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().id_source("startscroll").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(tr!("Übersicht")).size(24.0).strong());
                platz(ui, 160.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_enabled(self.chk_job.is_none(), egui::Button::new(tr!("✅ Schnell-Check"))).on_hover_text(tr!("Alle Fehlerspeicher, Readiness, Bordspannung, Vergleich und Wartung — mit Ampel und PDF")).clicked() {
                        self.start_check();
                    }
                });
            });
            ui.add_space(6.0);
            // ---- Fahrzeug ----
            let veh = self.active_vehicle.as_deref().and_then(ecu_werkbank::vehicle::load);
            match veh {
                Some(v) => {
                    if !v.vin.is_empty() && v.label() != v.vin {
                        ui.weak(format!("{}  ·  VIN {}", v.label(), v.vin));
                    } else {
                        ui.weak(v.label());
                    }
                    let (ziel, b) = self.fahrzeug_blick(ui, &v);
                    match ziel {
                        Some(start::Einstieg::Fehlerspeicher) => self.tab = Tab::Steuergeraete,
                        Some(start::Einstieg::Service) => self.tab = Tab::ServiceAnzeige,
                        Some(start::Einstieg::Bericht) => self.bericht_oeffnen(&v),
                        Some(start::Einstieg::Modul(i)) => {
                            self.tab = Tab::Steuergeraete;
                            self.modul_waehlen(i);
                        }
                        None => {}
                    }
                    // Kilometerstand / nächste Wartung: Text-Zeile mit Link zur Fahrzeugseite
                    let wartung_karte = b.wartung.as_ref().map(|w| w.1.clone());
                    use ecu_werkbank::report::group_thousands;
                    let km_text = b.km.as_ref().map(|(k, d)| if d.is_empty() { format!("{} km", group_thousands(*k)) } else { tr!("{a} km (Stand {d})", a = group_thousands(*k), d = d) });
                    let wartung_text = b.wartung.as_ref().map(|(_, name, text)| tr!("Nächste Wartung {a}: {b}", a = name, b = text));
                    if km_text.is_some() || wartung_text.is_some() {
                        ui.add_space(4.0);
                        let zeile = [km_text, wartung_text].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
                        if ui.add(egui::Label::new(egui::RichText::new(format!("🚘 {zeile}")).weak()).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Zur Fahrzeugseite (Kilometerstand, Wartung)")).clicked() {
                            self.tab = Tab::Fahrzeuge;
                        }
                    }
                    // der dringendste Posten steht schon in der Karte „Fehlerspeicher“/Tabelle
                    let mut hints: Vec<(Stufe, String)> = v
                        .wartung_offen()
                        .into_iter()
                        .filter(|(w, _)| wartung_karte.as_deref() != Some(w.name.as_str()))
                        .map(|(w, f)| (f.stufe, tr!("Wartung {a}: {b}", a = w.name, b = f.text)))
                        .collect();
                    hints.extend(ecu_werkbank::trend::analyze(&ecu_werkbank::trend::series(&v.key)));
                    hints.sort_by_key(|h| std::cmp::Reverse(h.0));
                    if !hints.is_empty() {
                        ui.add_space(6.0);
                    }
                    for (st, t) in hints.iter().take(5) {
                        ui.horizontal_wrapped(|ui| {
                            dot(ui, stufe_color(*st));
                            ui.label(t);
                        });
                    }
                    if let Some(u) = ecu_werkbank::history::uebersicht(&v.key) {
                        fehler_uebersicht(ui, &u);
                    }
                }
                None => {
                    ui.add_space(4.0);
                    ui.weak(tr!("Oben bei 🚘 ein Fahrzeug wählen oder anlegen — oder einfach scannen: mit lesbarer Fahrgestellnummer legt ECUWerkbank das Fahrzeug selbst an."));
                }
            }
            if let Backend::SocketCan { iface } = self.backend() {
                if !ecu_werkbank::connect::iface_vorhanden(&iface) {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        dot(ui, stufe_color(Stufe::Hinweis));
                        ui.label(tr!("Kein CAN-Adapter ('{iface}') gefunden. Adapter anstecken — oder unter „⚙ Konfiguration“ „🚗 Demo-Fahrzeug“ wählen, um alles auszuprobieren.", iface = iface));
                    });
                }
            }
            if self.chk_job.is_some() || self.pdf_job.is_some() || self.kc_job.is_some() {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr!("läuft … {a}{b}{c}", a = self.chk_progress, b = self.pdf_progress, c = self.kc_progress));
                });
            }
        });
    }

    /// „Bericht öffnen“: den zuletzt gespeicherten Bericht dieses Fahrzeugs
    /// öffnen (Fehlerspeicherbericht oder Fahrzeugakte) — erzeugt nichts neu.
    /// Ein neuer Bericht entsteht über „📄 Als PDF speichern“ (Diagnose →
    /// Steuergeräte) bzw. „📄 Fahrzeugakte (PDF)“ (Fahrzeuge & Wartung).
    fn bericht_oeffnen(&mut self, v: &ecu_werkbank::vehicle::Vehicle) {
        let dir = match v.sub("berichte") {
            Ok(d) => d,
            Err(e) => {
                self.status = format!("{e:#}");
                return;
            }
        };
        let neuester = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "pdf"))
            .filter_map(|e| e.metadata().ok().and_then(|m| m.modified().ok()).map(|t| (t, e.path())))
            .max_by_key(|(t, _)| *t)
            .map(|(_, p)| p);
        let Some(p) = neuester else {
            self.status = tr!("Kein Bericht vorhanden — „📄 Als PDF speichern“ (Diagnose → Steuergeräte) legt einen an.");
            return;
        };
        let art = if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("fahrzeugakte")) {
            tr!("Fahrzeugakte")
        } else {
            tr!("Fehlerspeicherbericht")
        };
        match std::process::Command::new(OEFFNER).arg(&p).spawn() {
            Ok(_) => {
                self.status = tr!("{a} geöffnet: {b}", a = art, b = p.display());
                self.pdf_last = Some(p);
            }
            Err(e) => self.status = tr!("Konnte {a} nicht öffnen: {e}", a = p.display(), e = e),
        }
    }
}
