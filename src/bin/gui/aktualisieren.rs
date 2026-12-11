//! GUI: Programm-Update von GitHub — beim Start nachsehen (höchstens einmal am Tag,
//! abschaltbar), Hinweisleiste oben, Einspielen nur auf Klick.

use super::*;
use ecu_werkbank::update;

pub(super) enum UpdMsg {
    Geprueft(Result<Option<update::Release>, String>),
    Fortschritt(String),
    Fertig(Result<update::Ergebnis, String>),
}

#[derive(Default)]
pub(super) struct UpdZustand {
    einst: Option<update::Einstellung>,
    beim_start_geprueft: bool,
    /// von Hand angestoßen: auch „ist aktuell“ und Fehler melden
    von_hand: bool,
    job: Option<mpsc::Receiver<UpdMsg>>,
    fortschritt: String,
    neu: Option<update::Release>,
    notizen_offen: bool,
    fertig: Option<update::Ergebnis>,
    fehler: Option<String>,
    ausgeblendet: bool,
}

impl App {
    fn upd_einst(&mut self) -> &mut update::Einstellung {
        self.upd.einst.get_or_insert_with(update::laden)
    }

    /// Beim Start: alte Reste wegräumen und, wenn dran, still nachsehen.
    pub(super) fn update_tick(&mut self, ctx: &egui::Context) {
        if !self.upd.beim_start_geprueft {
            self.upd.beim_start_geprueft = true;
            if let update::Aufgeraeumt::Wiederhergestellt(v) = update::aufraeumen() {
                self.status = tr!("Das Update auf {a} wurde unterbrochen — die vorige Version ist wiederhergestellt. Bitte das Programm neu starten.", a = v);
            }
            // nicht im Demo-/Foto-Betrieb mit fremdem Datenordner
            if self.foto.is_none() && self.upd_einst().faellig(ecu_werkbank::report::unix_now()) {
                self.update_suchen(false);
            }
        }
        let Some(rx) = &self.upd.job else { return };
        let mut nachrichten = Vec::new();
        while let Ok(m) = rx.try_recv() {
            nachrichten.push(m);
        }
        let mut ende = false;
        for m in nachrichten {
            match m {
                UpdMsg::Fortschritt(t) => {
                    self.status = tr!("Update: {a}", a = t);
                    self.upd.fortschritt = t;
                }
                UpdMsg::Geprueft(r) => {
                    ende = true;
                    let von_hand = self.upd.von_hand;
                    match r {
                        Ok(neu) => {
                            let e = self.upd_einst();
                            e.zuletzt = ecu_werkbank::report::unix_now();
                            let ausgelassen = e.ausgelassen.clone();
                            let _ = update::speichern(&self.upd_einst().clone());
                            match neu {
                                Some(r) if von_hand || r.version != ausgelassen => {
                                    self.status = tr!("Neue Version {a} ist da.", a = r.version);
                                    self.upd.ausgeblendet = false;
                                    self.upd.neu = Some(r);
                                }
                                Some(_) => {}
                                None if von_hand => self.status = tr!("ECUWerkbank {a} ist die neueste Version.", a = update::installiert()),
                                None => {}
                            }
                        }
                        // ohne Internet (am Auto) beim Start still bleiben
                        Err(e) if von_hand => self.status = tr!("Update-Suche: {e}", e = e),
                        Err(_) => {}
                    }
                }
                UpdMsg::Fertig(r) => {
                    ende = true;
                    match r {
                        Ok(e) => {
                            self.status = tr!("Aktualisiert auf {a} — bitte neu starten.", a = e.version);
                            self.upd.neu = None;
                            self.upd.fertig = Some(e);
                        }
                        Err(e) => {
                            self.status = tr!("Update fehlgeschlagen: {e}", e = e);
                            self.upd.fehler = Some(e);
                        }
                    }
                }
            }
        }
        if ende {
            self.upd.job = None;
            self.upd.fortschritt.clear();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn update_suchen(&mut self, von_hand: bool) {
        if self.upd.job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.upd.von_hand = von_hand;
        self.upd.job = Some(rx);
        if von_hand {
            self.status = tr!("Suche nach Updates …");
        }
        crate::hintergrund::faden(move || {
            let _ = tx.send(UpdMsg::Geprueft(update::pruefen().map_err(|e| format!("{e:#}"))));
        });
    }

    fn update_installieren(&mut self) {
        let Some(r) = self.upd.neu.clone() else { return };
        if self.upd.job.is_some() {
            return;
        }
        self.upd.fehler = None;
        let (tx, rx) = mpsc::channel();
        self.upd.job = Some(rx);
        crate::hintergrund::faden(move || {
            let t2 = tx.clone();
            let r = update::installieren(&r, move |m| {
                let _ = t2.send(UpdMsg::Fortschritt(m));
            });
            let _ = tx.send(UpdMsg::Fertig(r.map_err(|e| format!("{e:#}"))));
        });
    }

    /// Hinweisleiste oben: neue Version / läuft / fertig.
    pub(super) fn ui_update_leiste(&mut self, ctx: &egui::Context) {
        let zeigen = !self.upd.ausgeblendet && (self.upd.neu.is_some() || self.upd.fertig.is_some());
        if !zeigen {
            return;
        }
        egui::TopBottomPanel::top("update-leiste").show(ctx, |ui| {
            ui.add_space(2.0);
            if let Some(e) = self.upd.fertig.clone() {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(egui::Color32::from_rgb(40, 150, 70), tr!("✅ Aktualisiert auf {a}.", a = e.version));
                    if e.neustart.is_some() {
                        if ui.button(tr!("🔄 Jetzt neu starten")).on_hover_text(tr!("Laufende Arbeiten vorher beenden — die neue Version startet, diese schließt sich.")).clicked() {
                            match update::neu_starten(&e) {
                                Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                                Err(err) => self.status = format!("{err:#}"),
                            }
                        }
                        ui.weak(tr!("oder beim nächsten Start"));
                    } else {
                        ui.label(tr!("Bitte das Programm neu starten."));
                    }
                    if ui.small_button("✕").clicked() {
                        self.upd.ausgeblendet = true;
                    }
                });
                ui.add_space(2.0);
                return;
            }
            let Some(r) = self.upd.neu.clone() else { return };
            let art = update::art();
            ui.horizontal_wrapped(|ui| {
                ui.strong(tr!("⬆ ECUWerkbank {a} ist da (installiert: {b}).", a = r.version, b = update::installiert()));
                if self.upd.job.is_some() {
                    ui.spinner();
                    ui.label(&self.upd.fortschritt);
                } else {
                    if art.automatisch_moeglich() {
                        if ui.button(tr!("⬇ Jetzt aktualisieren")).on_hover_text(art.beschreibung()).clicked() {
                            self.update_installieren();
                        }
                    } else {
                        ui.weak(art.beschreibung());
                    }
                    if !r.notizen.trim().is_empty() && ui.selectable_label(self.upd.notizen_offen, tr!("Was ist neu?")).clicked() {
                        self.upd.notizen_offen = !self.upd.notizen_offen;
                    }
                    if !r.seite.is_empty() && ui.button(tr!("🌐 Release-Seite")).clicked() {
                        open_path(std::path::Path::new(&r.seite), &mut self.status);
                    }
                    if ui.button(tr!("Diese Version auslassen")).clicked() {
                        self.upd_einst().ausgelassen = r.version.clone();
                        let _ = update::speichern(&self.upd_einst().clone());
                        self.upd.neu = None;
                    }
                    if ui.small_button("✕").on_hover_text(tr!("Bis zum nächsten Start ausblenden")).clicked() {
                        self.upd.ausgeblendet = true;
                    }
                }
            });
            if let Some(f) = &self.upd.fehler {
                ui.colored_label(egui::Color32::from_rgb(200, 60, 40), tr!("Update fehlgeschlagen: {e}", e = f));
            }
            if self.upd.notizen_offen {
                egui::ScrollArea::vertical().max_height(180.0).id_source("update-notizen").show(ui, |ui| {
                    ui.label(r.notizen.trim());
                });
            }
            ui.add_space(2.0);
        });
    }

    /// Einstellungen: automatisch nachsehen, von Hand suchen.
    pub(super) fn ui_update_einstellungen(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(tr!("🔄 Programm-Updates")).id_source("programm-updates").show(ui, |ui| {
            ui.label(tr!("Installiert: ECUWerkbank {a}", a = update::installiert()));
            ui.weak(update::art().beschreibung());
            let mut auto = self.upd_einst().automatisch;
            if ui
                .checkbox(&mut auto, tr!("Beim Start nach neuen Versionen sehen (höchstens einmal am Tag)"))
                .on_hover_text(tr!("Fragt nur bei GitHub nach der neuesten Versionsnummer. Ohne Internet passiert nichts. Eingespielt wird nur auf Klick."))
                .changed()
            {
                self.upd_einst().automatisch = auto;
                let _ = update::speichern(&self.upd_einst().clone());
            }
            ui.horizontal_wrapped(|ui| {
                let laeuft = self.upd.job.is_some();
                if ui.add_enabled(!laeuft, egui::Button::new(tr!("🔎 Jetzt nach Updates suchen"))).clicked() {
                    self.upd.ausgeblendet = false;
                    self.update_suchen(true);
                }
                if laeuft {
                    ui.spinner();
                }
                let ausgelassen = self.upd_einst().ausgelassen.clone();
                if !ausgelassen.is_empty() && ui.small_button(tr!("Ausgelassene Version {a} wieder melden", a = ausgelassen)).clicked() {
                    self.upd_einst().ausgelassen.clear();
                    let _ = update::speichern(&self.upd_einst().clone());
                }
            });
        });
    }
}
