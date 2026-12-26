//! GUI: Gemeinsame Steuergeräteansicht — Liste links, Funktionen rechts
//! (Fehler, Messwerte, Anpassung, Codierung, Identifikation). Bündelt
//! bestehende Anzeigen/Diagnosefunktionen nur neu: keine neue Diagnoselogik.

use super::*;
use super::scope::did_auswahl;
use ecu_werkbank::db::diagnosedaten::AsamZuordnung;
use ecu_werkbank::db::eigen::mit_db;
use ecu_werkbank::db::web_beleg::{self, FehlerTreffer, WebErgebnis, WebVariante};

/// Belegarten aus dem Web-Textkatalog, die zur Anpassung/Codierung gehören
/// (VCDS-Kanalexporte, dokumentierte Anpassungsnamen, Vergleichsstände) —
/// siehe `ui_modul_anpassung`.
const WEB_BELEGARTEN_ANPASSUNG: &[&str] = &["VCDS ADPMAP", "VCDS ADPHEX", "Dokumentierter Anpassungsname", "Anpassungskarte Vergleichsstand"];

/// Belegarten aus dem Web-Textkatalog, die zu Messwerten gehören — siehe
/// `ui_modul_messwerte`.
const WEB_BELEGARTEN_MESSWERTE: &[&str] = &["Messwertanzeige", "Dokumentierter Messwertname", "Messwertkarte Vergleichsstand"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ModulReiter {
    Fehler,
    Messwerte,
    Anpassung,
    Codierung,
    Identifikation,
}

/// Rahmen eines Hintergrund-Lesevorgangs für ein Steuergerät: Fahrzeug,
/// Verbindung, Geräte-Identität (Protokoll/Adresse/CAN-IDs) und eine
/// Auftragsnummer. Gegen `geraet_kontext_aktuell` geprüft, bevor ein
/// Ergebnis übernommen wird — damit ein verspäteter, überholter Auftrag
/// keine neuere Anzeige überschreibt (Fahrzeug-, Verbindungs- oder
/// Gerätewechsel währenddessen).
#[derive(Clone, PartialEq)]
pub(super) struct GeraetKontext {
    job_id: u64,
    vehicle: Option<String>,
    verbindung: String,
    identitaet: (String, Option<u16>, String),
    /// Nur für TP-2.0-Messwertblock-Aufträge: der gelesene Block. Bei der
    /// listenbasierten Geräteauswahl (Fehler/Identifikation/Anpassung/UDS-
    /// Messwerte) ungenutzt (`None`).
    block: Option<u8>,
}

impl App {
    fn modul_identitaet_aktuell(&self) -> Option<(String, Option<u16>, String)> {
        let key = self.active_vehicle.as_deref()?;
        let (_, last) = ecu_werkbank::history::letzter(key)?;
        let m = last.modules.get(self.fz_sel?)?;
        Some((m.protocol.clone(), m.address, m.can.clone()))
    }

    pub(super) fn geraet_kontext(&mut self, m: &ecu_werkbank::report::ModuleReport) -> GeraetKontext {
        self.fz_job_id += 1;
        GeraetKontext {
            job_id: self.fz_job_id,
            vehicle: self.active_vehicle.clone(),
            verbindung: self.backend().describe(),
            identitaet: (m.protocol.clone(), m.address, m.can.clone()),
            block: None,
        }
    }

    pub(super) fn geraet_kontext_aktuell(&self, k: &GeraetKontext) -> bool {
        self.fz_job_id == k.job_id
            && self.active_vehicle == k.vehicle
            && self.backend().describe() == k.verbindung
            && self.modul_identitaet_aktuell().as_ref() == Some(&k.identitaet)
    }

    /// Wie `geraet_kontext`, aber für TP-2.0-Messwertblock-Aufträge (Einzel-
    /// und Livebetrieb): die Identität ist Adresse und Block, unabhängig
    /// davon, ob sie aus der Steuergeräteliste oder von Hand (TP-2.0-Seite,
    /// Live-Messung) stammen. Eigener Auftragszähler, damit ein fremder
    /// Lesevorgang anderswo (z. B. Fehler eines UDS-Geräts) diesen hier
    /// nicht veraltet.
    pub(super) fn tp_block_kontext(&mut self, addr: u8, block: u8) -> GeraetKontext {
        self.tp_block_job_id += 1;
        GeraetKontext {
            job_id: self.tp_block_job_id,
            vehicle: self.active_vehicle.clone(),
            verbindung: self.backend().describe(),
            identitaet: ("TP 2.0".to_string(), Some(u16::from(addr)), String::new()),
            block: Some(block),
        }
    }

    pub(super) fn tp_block_kontext_aktuell(&self, k: &GeraetKontext) -> bool {
        self.tp_block_job_id == k.job_id
            && self.active_vehicle == k.vehicle
            && self.backend().describe() == k.verbindung
            && self.tp_address().ok().map(u16::from) == k.identitaet.1
            && self.tp_block.trim().parse::<u8>().ok() == k.block
    }

    /// Einen laufenden TP-2.0-Messwertblock-Auftrag sofort ungültig machen
    /// (Gerät oder Block gewechselt): nur den Zähler bumpen — ein
    /// verspätetes Ergebnis wird dann über `tp_block_kontext_aktuell`
    /// verworfen, auch ohne dass inzwischen ein neuer Auftrag lief.
    pub(super) fn tp_block_invalidieren(&mut self) {
        self.tp_block_job_id += 1;
    }

    /// Live-Messung sofort stoppen: Takt anhalten, offenen Kanal schließen,
    /// laufenden Auftrag ungültig machen (siehe `tp_block_invalidieren`).
    pub(super) fn tp_live_stoppen(&mut self) {
        self.tp_live = false;
        self.tp_channel = None;
        self.tp_block_invalidieren();
    }

    /// Ein Steuergerät aus dem letzten Scan wählen: Auswahl setzen, alte
    /// Zwischenstände verwerfen (Fehler, Messwerte, Identifikation,
    /// Anpassung) und die Funktionsseiten (Codierung, TP 2.0, Erweiterte
    /// Identifikation, Service) auf dieses Gerät vorbelegen.
    pub(super) fn modul_waehlen(&mut self, i: usize) {
        self.fz_sel = Some(i);
        self.fz_job_id += 1;
        self.fz_lines.clear();
        self.fz_info.clear();
        self.fz_clear_confirm = false;
        self.fz_ident_lines.clear();
        self.fz_ident_info.clear();
        self.ident_result = None;
        self.tp_block_values.clear();
        self.tp_block_raw.clear();
        self.an_result.clear();
        self.mw_uds_werte.clear();
        // Jeder Gerätewechsel macht einen laufenden TP-2.0-Messwertblock-
        // Auftrag sofort ungültig — auch ohne dass inzwischen ein neuer
        // Auftrag lief (siehe tp_block_kontext_aktuell).
        self.tp_block_invalidieren();
        // Eine laufende CSV-Aufzeichnung gehört zum bisherigen Gerät: beim
        // Gerätewechsel beenden, sonst landen Messwerte des neu gewählten
        // TP-2.0-Geräts in derselben Datei.
        self.tp_csv = None;
        let m = self.active_vehicle.as_deref().and_then(ecu_werkbank::history::letzter).and_then(|(_, last)| last.modules.get(i).cloned());
        if let Some(m) = m {
            self.modul_kontext_setzen(&m);
        }
    }

    fn modul_kontext_setzen(&mut self, m: &ecu_werkbank::report::ModuleReport) {
        if m.protocol == "TP 2.0" {
            if let Some(a) = m.address.map(|a| a as u8) {
                self.tp_addr = format!("{a:#04x}");
                self.code_geraet_waehlen(Some(a), 0, 0, &m.name);
            }
        } else {
            // UDS-Gerät gewählt: ein TP-2.0-Livestream der alten Adresse
            // darf nicht im Hintergrund weiterlaufen.
            self.tp_live_stoppen();
            if let Some((tx, rx)) = ecu_werkbank::profil::parse_can(&m.can) {
                self.code_geraet_waehlen(None, tx, rx, &m.name);
                self.ident_tx = format!("{tx:#05x}");
                self.svc_tx = format!("{tx:#05x}");
                self.svc_rx = format!("{rx:#05x}");
            }
        }
    }

    /// Liste links + Funktionen rechts (Variante 3); unter einer
    /// Mindestbreite klappt die Liste über dem Inhalt auf statt daneben,
    /// damit auch ein schmales Fenster beides erreichbar hält.
    pub(super) fn ui_geraeteliste_und_detail(&mut self, ui: &mut egui::Ui, last: &ecu_werkbank::report::ScanReport) {
        if ui.available_width() >= 680.0 {
            ui.horizontal_top(|ui| {
                ui.allocate_ui(egui::vec2(230.0, ui.available_height().max(320.0)), |ui| {
                    self.ui_geraeteliste(ui, last);
                });
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    self.ui_geraete_detail(ui, last);
                });
            });
        } else {
            egui::CollapsingHeader::new(tr!("Steuergerät wählen")).id_source("geraeteliste_schmal").default_open(self.fz_sel.is_none()).show(ui, |ui| {
                self.ui_geraeteliste(ui, last);
            });
            ui.add_space(6.0);
            self.ui_geraete_detail(ui, last);
        }
    }

    fn ui_geraeteliste(&mut self, ui: &mut egui::Ui, last: &ecu_werkbank::report::ScanReport) {
        let mut pick = None;
        egui::ScrollArea::vertical().id_source("fzmods").max_height(420.0).show(ui, |ui| {
            egui::Grid::new("fzgrid").striped(true).spacing([8.0, 3.0]).show(ui, |ui| {
                for (i, m) in last.modules.iter().enumerate() {
                    let n = m.dtc_count();
                    dot(ui, stufe_color(if n > 0 { Stufe::Hinweis } else { Stufe::Gut }));
                    let name = if m.name.is_empty() { tr!("(unbekannt)").to_string() } else { m.name.clone() };
                    if ui.selectable_label(self.fz_sel == Some(i), name).clicked() {
                        pick = Some(i);
                    }
                    ui.end_row();
                    ui.weak("");
                    ui.weak(format!("{}  {}", m.protocol, m.addr_text()));
                    ui.end_row();
                }
            });
        });
        if let Some(i) = pick {
            self.modul_waehlen(i);
        }
    }

    fn ui_geraete_detail(&mut self, ui: &mut egui::Ui, last: &ecu_werkbank::report::ScanReport) {
        let Some(m) = self.fz_sel.and_then(|i| last.modules.get(i)).cloned() else {
            ui.weak(tr!("Kein Steuergerät gewählt — links eines anklicken."));
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{}  ({} {})", m.title(), m.protocol, m.addr_text()));
            let teil = ecu_werkbank::verbauliste::teilenummer(&m.ident);
            if !teil.is_empty() {
                ui.weak(format!("·  {teil}"));
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (reiter, label) in [
                (ModulReiter::Fehler, tr!("Fehler")),
                (ModulReiter::Messwerte, tr!("Messwerte")),
                (ModulReiter::Anpassung, tr!("Anpassung")),
                (ModulReiter::Codierung, tr!("Codierung")),
                (ModulReiter::Identifikation, tr!("Identifikation")),
            ] {
                let resp = ui.selectable_label(self.fz_reiter == reiter, label);
                if resp.has_focus() {
                    let rect = resp.rect;
                    ui.painter().rect_stroke(rect.shrink(1.0), egui::Rounding::same(3.0), ui.visuals().selection.stroke);
                }
                if resp.clicked() {
                    self.fz_reiter = reiter;
                }
            }
        });
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);
        match self.fz_reiter {
            ModulReiter::Fehler => self.ui_modul_fehler(ui, &m),
            ModulReiter::Messwerte => self.ui_modul_messwerte(ui, &m),
            ModulReiter::Anpassung => self.ui_modul_anpassung(ui, &m),
            ModulReiter::Codierung => self.ui_codierung(ui),
            ModulReiter::Identifikation => self.ui_modul_identifikation(ui, &m),
        }
    }

    fn ui_modul_fehler(&mut self, ui: &mut egui::Ui, m: &ecu_werkbank::report::ModuleReport) {
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr!("🛠 Fehler lesen")).clicked() {
                self.fz_read(m, false);
            }
            if !self.fz_clear_confirm {
                if ui.button(tr!("🧹 Fehler löschen…")).clicked() {
                    self.fz_clear_confirm = true;
                }
            } else {
                ui.colored_label(stufe_color(Stufe::Hinweis), tr!("Fehlerspeicher dieses Steuergeräts löschen?"));
                if ui.button(tr!("Ja, löschen")).clicked() {
                    self.fz_clear_confirm = false;
                    self.fz_clear(m);
                }
                if ui.button(tr!("Abbrechen")).clicked() {
                    self.fz_clear_confirm = false;
                }
            }
        });
        if !self.fz_info.is_empty() {
            ui.label(&self.fz_info);
        }
        let model = self.vehicle_model();
        // Nur bei bereits eindeutiger Variante (siehe web_belege_fuer_modul) —
        // bei Mehrdeutigkeit zeigt erst die Identifikation-Ansicht die Auswahl;
        // bis dahin keine möglicherweise falsch zugeordnete Beobachtung zeigen.
        let web_belege = self.web_belege_fuer_modul(m);
        for line in self.fz_lines.clone() {
            if let Some(code) = code_in(&line) {
                let notes = self.repairs_for(&code);
                self.dtc_row(ui, &line, &model, &notes);
                // `self.dtc_codes` trägt den exakten Code wie `uds::Dtc::code()`
                // ihn liefert (bei Herstellercodes die volle interne VAG-Nummer,
                // auch mit mehr als 5 Ziffern) — `code_in` als Rückfallebene nur
                // für Zeilen außerhalb der UDS-Erfassung (z. B. TP 2.0).
                let web_code = self.dtc_codes.get(&line).cloned().unwrap_or(code);
                let treffer = web_beleg::fehler_treffer(&web_belege, &web_code);
                self.ui_web_fehler_treffer(ui, &line, treffer);
            } else {
                ui.monospace(line);
            }
        }
    }

    /// Anzeige zu [`web_beleg::fehler_treffer`] für eine Fehlerzeile: sichere
    /// Treffer (interne Nummer bekannt und passend, oder einziger Kandidat)
    /// als „Webbeleg“, unsichere (nur SAE-Code bekannt, mehrere Kandidaten
    /// mit unterschiedlicher interner Nummer) deutlich als „Mögliche
    /// Webbelege“ — nie stillschweigend einen davon auswählen.
    fn ui_web_fehler_treffer(&mut self, ui: &mut egui::Ui, line: &str, treffer: FehlerTreffer) {
        let (ueberschrift, liste) = match treffer {
            FehlerTreffer::Keine => return,
            FehlerTreffer::Sicher(v) => (tr!("🌐 Webbeleg"), v),
            FehlerTreffer::Moeglich(v) => (tr!("🌐 Mögliche Webbelege (interne Nummer unbekannt)"), v),
        };
        ui.indent(("web_fehler", line), |ui| {
            for b in liste {
                egui::CollapsingHeader::new(format!("{ueberschrift} · {}", b.belegart)).id_source(("web_fehler_beleg", line, b.tabelle.clone(), b.zeile)).show(ui, |ui| {
                    self.ui_web_beleg_felder(ui, b);
                });
            }
        });
    }

    fn ui_modul_identifikation(&mut self, ui: &mut egui::Ui, m: &ecu_werkbank::report::ModuleReport) {
        if m.protocol == "TP 2.0" {
            if ui.button(tr!("⬇ Lesen")).clicked() {
                self.fz_read(m, true);
            }
            if !self.fz_ident_info.is_empty() {
                ui.label(&self.fz_ident_info);
            }
            for line in self.fz_ident_lines.clone() {
                ui.monospace(line);
            }
        } else {
            self.ui_ident(ui);
        }
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(4.0);
        self.ui_diagnosenachweise(ui, m);
    }

    /// Teilenummer und Diagnoseadresse eines Steuergeräts — gemeinsame
    /// Grundlage für [`Self::ui_diagnosenachweise`] und
    /// [`Self::web_belege_fuer_modul`]. `None`, wenn eines von beidem
    /// unbekannt ist (keine Teilenummer im Ident, keine Adresse gemeldet).
    fn web_identitaet(m: &ecu_werkbank::report::ModuleReport) -> Option<(String, u16)> {
        let teil = ecu_werkbank::verbauliste::teilenummer(&m.ident);
        let adresse = m.address?;
        (!teil.is_empty()).then_some((teil, adresse))
    }

    /// Web-Diagnosenachweise einer bereits eindeutigen Variante für dieses
    /// Steuergerät — leer bei Mehrdeutigkeit (die löst erst die
    /// Identifikation-Ansicht auf) oder ohne bekannte Teilenummer/Adresse.
    fn web_belege_fuer_modul(&self, m: &ecu_werkbank::report::ModuleReport) -> Vec<web_beleg::WebBeleg> {
        let Some((teil, adresse)) = Self::web_identitaet(m) else { return Vec::new() };
        let z = AsamZuordnung { name: String::new(), version: String::new(), rod: String::new() };
        let Ok(erg) = mit_db(|d| d.web_zuordnung(&teil, adresse, &z)) else { return Vec::new() };
        match erg.ergebnis {
            WebErgebnis::Eindeutig(v) => mit_db(|d| d.web_belege(&teil, &v)).unwrap_or_default(),
            WebErgebnis::Keine | WebErgebnis::Mehrdeutig(_) => Vec::new(),
        }
    }

    /// Label/Wert-Felder eines Web-Diagnosenachweises als Tabelle — der
    /// formatierte Katalogtext bleibt dabei vollständig sichtbar, auch wenn
    /// einzelne Felder fehlen.
    fn ui_web_beleg_felder(&self, ui: &mut egui::Ui, b: &web_beleg::WebBeleg) {
        egui::Grid::new(("web_beleg_felder", b.tabelle.clone(), b.zeile)).striped(true).spacing([10.0, 2.0]).show(ui, |ui| {
            ui.weak(tr!("Kategorie"));
            ui.label(&b.kategorie);
            ui.end_row();
            for (label, wert) in &b.felder {
                if label.is_empty() {
                    ui.weak("");
                } else {
                    ui.weak(label);
                }
                ui.label(wert);
                ui.end_row();
            }
        });
    }

    /// Von „Bestätigen“ in [`Self::ui_diagnosenachweise`] aufgerufen.
    fn web_knopf_bestaetigen(&mut self, teil: &str, adresse: u16, v: &WebVariante) -> bool {
        self.status = match mit_db(|d| d.web_bestaetigen(teil, adresse, v)) {
            Ok(()) => tr!("Variante {a} bestätigt.", a = &v.rod),
            Err(e) => format!("{e:#}"),
        };
        true
    }

    /// Von „Bestätigung aufheben“ in [`Self::ui_diagnosenachweise`] aufgerufen.
    fn web_knopf_aufheben(&mut self, teil: &str, adresse: u16) -> bool {
        self.status = match mit_db(|d| d.web_bestaetigung_aufheben(teil, adresse)) {
            Ok(_) => tr!("Bestätigung aufgehoben."),
            Err(e) => format!("{e:#}"),
        };
        true
    }

    /// Neuer Bereich „Diagnosenachweise“ unter Identifikation (Auftrag
    /// „Webnachweise in ECUWerkbank nutzen“): Belege aus dem Web-Textkatalog
    /// zum gewählten Steuergerät, nach Varianten aufgelöst wie beim
    /// ASAM-/ROD-Resolver (eindeutig/mehrdeutig/keine, mit Bestätigung).
    fn ui_diagnosenachweise(&mut self, ui: &mut egui::Ui, m: &ecu_werkbank::report::ModuleReport) {
        let Some((teil, adresse)) = Self::web_identitaet(m) else {
            ui.weak(tr!("Diagnosenachweise: keine Teilenummer bekannt."));
            return;
        };
        let z = AsamZuordnung { name: String::new(), version: String::new(), rod: String::new() };
        let erg = match mit_db(|d| d.web_zuordnung(&teil, adresse, &z)) {
            Ok(e) => e,
            Err(e) => {
                ui.weak(format!("{e:#}"));
                return;
            }
        };
        egui::CollapsingHeader::new(tr!("Diagnosenachweise")).id_source("diagnosenachweise").default_open(!matches!(erg.ergebnis, WebErgebnis::Keine)).show(ui, |ui| match &erg.ergebnis {
            WebErgebnis::Keine => {
                if erg.bestaetigung == Some(ecu_werkbank::db::asam_katalog::AsamPruefstand::Fehlt) {
                    ui.colored_label(stufe_color(Stufe::Hinweis), format!("⚠ {}", tr!("Webbeleg seit Bestätigung entfernt")));
                    if ui.small_button(tr!("Bestätigung aufheben")).clicked() {
                        self.web_knopf_aufheben(&teil, adresse);
                    }
                } else {
                    ui.weak(tr!("Keine Diagnosenachweise für dieses Steuergerät."));
                }
            }
            WebErgebnis::Eindeutig(v) => {
                let text = web_beleg::web_zusatztext(&erg).unwrap_or_default();
                let mut r = egui::RichText::new(text);
                if erg.bestaetigung == Some(ecu_werkbank::db::asam_katalog::AsamPruefstand::Geaendert) {
                    r = r.color(stufe_color(Stufe::Hinweis));
                }
                ui.label(r);
                if erg.bestaetigung.is_some() && ui.small_button(tr!("Bestätigung aufheben")).clicked() {
                    self.web_knopf_aufheben(&teil, adresse);
                }
                let belege = mit_db(|d| d.web_belege(&teil, v)).unwrap_or_default();
                for b in &belege {
                    egui::CollapsingHeader::new(format!("{} · {}", b.belegart, b.tabelle)).id_source(("web_beleg", b.tabelle.clone(), b.zeile)).show(ui, |ui| {
                        self.ui_web_beleg_felder(ui, b);
                    });
                }
            }
            WebErgebnis::Mehrdeutig(liste) => {
                ui.weak(tr!("{a} Varianten im Webbeleg — bitte bestätigen:", a = liste.len()));
                egui::Grid::new("web_varianten").striped(true).show(ui, |ui| {
                    for v in liste {
                        ui.label(&v.rod);
                        ui.label(&v.asam_kennung);
                        ui.label(&v.asam_version);
                        ui.label(tr!("{a} Belege", a = v.belege));
                        if ui.small_button(tr!("Bestätigen")).on_hover_text(tr!("Diese Variante ausdrücklich für Teilenummer und Adresse verwenden.")).clicked() {
                            self.web_knopf_bestaetigen(&teil, adresse, v);
                        }
                        ui.end_row();
                    }
                });
            }
        });
    }

    fn ui_modul_anpassung(&mut self, ui: &mut egui::Ui, m: &ecu_werkbank::report::ModuleReport) {
        if m.protocol == "TP 2.0" {
            self.ui_anpassung_tp20(ui);
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.weak(tr!("Grundeinstellung und Stellgliedtests bleiben über „Ältere Steuergeräte (TP 2.0)“ erreichbar:"));
                if let Some(a) = m.address.map(|a| a as u8) {
                    let adr = format!("{a:#04x}");
                    if ui.button(tr!("⚙ Grundeinstellung")).clicked() {
                        self.tp_addr = adr.clone();
                        self.ge_zeigen = true;
                        self.tab = Tab::Tp20;
                    }
                    if ui.button(tr!("▶ Stellglieddiagnose")).clicked() {
                        self.tp_addr = adr;
                        self.sg_zeigen = true;
                        self.tab = Tab::Tp20;
                    }
                }
            });
            self.ui_web_belege_abschnitt(ui, m, "anpassung_tp20", WEB_BELEGARTEN_ANPASSUNG);
            return;
        }
        let Some((tx, _rx)) = ecu_werkbank::profil::parse_can(&m.can) else {
            ui.weak(tr!("Keine CAN-ID bekannt — keine Anpassung möglich."));
            return;
        };
        self.ui_modul_anpassung_uds(ui, tx);
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.weak(tr!("Stellglied- und Routinentests bleiben über „Experten: Routine & Stellglied“ erreichbar:"));
            if ui.button(tr!("⚙ Routine / Stellglied")).on_hover_text(tr!("Expertenseite: UDS-Routinen und Stellglieder mit Kennungen von Hand")).clicked() {
                if let Some((tx, rx)) = ecu_werkbank::profil::parse_can(&m.can) {
                    self.svc_tx = format!("{tx:#05x}");
                    self.svc_rx = format!("{rx:#05x}");
                }
                self.tab = Tab::Service;
            }
        });
        self.ui_web_belege_abschnitt(ui, m, "anpassung_uds", WEB_BELEGARTEN_ANPASSUNG);
    }

    /// Zeigt die Web-Diagnosenachweise einer bereits eindeutigen Variante
    /// (siehe `web_belege_fuer_modul`), gefiltert auf die für diesen Reiter
    /// passenden Belegarten — rein informativ, wie bei `ui_diagnosenachweise`:
    /// bei Mehrdeutigkeit bleibt der Abschnitt leer, die Auswahl trifft man
    /// unter Identifikation. Leer bei keinen Treffern (kein eigener Hinweis
    /// nötig, der Reiter hat sonst schon genug Platzhaltertexte). `tag`
    /// unterscheidet die egui-ID der Aufrufstellen voneinander.
    fn ui_web_belege_abschnitt(&mut self, ui: &mut egui::Ui, m: &ecu_werkbank::report::ModuleReport, tag: &'static str, belegarten: &'static [&'static str]) {
        let belege: Vec<web_beleg::WebBeleg> = self.web_belege_fuer_modul(m).into_iter().filter(|b| belegarten.contains(&b.belegart.as_str())).collect();
        if belege.is_empty() {
            return;
        }
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);
        egui::CollapsingHeader::new(tr!("🌐 Diagnosenachweise zu dieser Variante ({n})", n = belege.len())).id_source(("web_belege_abschnitt", tag)).show(ui, |ui| {
            for b in &belege {
                egui::CollapsingHeader::new(format!("{} · {}", b.belegart, b.tabelle)).id_source(("web_belege_abschnitt_item", b.tabelle.clone(), b.zeile)).show(ui, |ui| {
                    self.ui_web_beleg_felder(ui, b);
                });
            }
        });
    }

    /// UDS-Anpassung: nur lesen (Vergleich) + ausgewähltes Zurückschreiben,
    /// anhand der neuesten vollständigen Anpassungs-Sicherung des aktiven
    /// Fahrzeugs — wiederverwendet die bestehende Vergleich/Zurückschreiben-
    /// Seite, nur auf dieses Steuergerät vorbelegt.
    fn ui_modul_anpassung_uds(&mut self, ui: &mut egui::Ui, tx: u16) {
        let Some(key) = self.active_vehicle.clone() else {
            ui.weak(tr!("Kein Fahrzeug gewählt."));
            return;
        };
        let alle = ecu_werkbank::anpassung::liste(&key);
        let vollstaendig: Vec<_> = alle.iter().filter(|x| x.1.vollstaendig()).cloned().collect();
        let Some((datei, sicherung)) = vollstaendig.first() else {
            ui.weak(tr!("Noch keine Anpassungs-Sicherung für dieses Fahrzeug — unter „Fahrzeug & Service → Codier-Sicherung“ anlegen."));
            return;
        };
        let Some(idx) = sicherung.geraete.iter().position(|g| g.tp20.is_none() && g.tx == tx) else {
            ui.weak(tr!("Für dieses Steuergerät liegt in der neuesten Anpassungs-Sicherung nichts vor — entweder noch nicht gesichert, oder das Gerät kennt keine Anpassungskennungen."));
            return;
        };
        if self.motor_anp_datei() != Some(datei) || self.motor_anp_geraet() != idx {
            self.motor_anp_vorbelegen(datei.clone(), idx);
        }
        self.ui_anp_zurueck(ui, &alle);
    }

    fn ui_modul_messwerte(&mut self, ui: &mut egui::Ui, m: &ecu_werkbank::report::ModuleReport) {
        if m.protocol == "TP 2.0" {
            if let Some(a) = m.address.map(|a| a as u8) {
                self.tp_addr = format!("{a:#04x}");
            }
            self.ui_tp20_messwertblock(ui);
            self.ui_web_belege_abschnitt(ui, m, "messwerte_tp20", WEB_BELEGARTEN_MESSWERTE);
            return;
        }
        let Some((tx, rx)) = ecu_werkbank::profil::parse_can(&m.can) else {
            ui.weak(tr!("Keine CAN-ID bekannt — keine Messwerte möglich."));
            return;
        };
        self.ui_modul_messwerte_uds(ui, m, tx, rx);
        self.ui_web_belege_abschnitt(ui, m, "messwerte_uds", WEB_BELEGARTEN_MESSWERTE);
    }

    /// Kompakte Liste: Kennung + Name (ggf. mit Einheit), Wert; „Alle
    /// lesen“ fragt die bekannten Kennungen einmal ab. Ohne Wert gilt der
    /// Name als Referenz (noch nicht gelesen).
    fn ui_modul_messwerte_uds(&mut self, ui: &mut egui::Ui, m: &ecu_werkbank::report::ModuleReport, tx: u16, rx: u16) {
        let liste = did_auswahl(&self.db, tx);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("Bekannte Messwerte dieses Steuergeräts:"));
            if ui.add_enabled(!liste.is_empty(), egui::Button::new(tr!("⬇ Alle lesen"))).clicked() {
                self.mw_uds_lesen(m, tx, rx);
            }
        });
        if liste.is_empty() {
            ui.weak(tr!("Keine Messwertnamen bekannt (Fahrzeug-Datenbank/Labels). Unter „Messen → Live-Grafik“ lässt sich eine Kennung (DID) von Hand eintragen."));
            return;
        }
        egui::Grid::new("mw_uds_grid").striped(true).spacing([12.0, 3.0]).show(ui, |ui| {
            ui.strong(tr!("Kennung"));
            ui.strong(tr!("Wert"));
            ui.end_row();
            for (did, name) in &liste {
                ui.label(format!("{did:04X}  {name}"));
                match self.mw_uds_werte.get(did) {
                    Some(w) => {
                        ui.monospace(w);
                    }
                    None => {
                        ui.weak(tr!("— (Referenz)"));
                    }
                }
                if ui.small_button(tr!("📈")).on_hover_text(tr!("In Live-Grafik öffnen")).clicked() {
                    self.scope_add_did_series(tx, rx, *did);
                    self.tab = Tab::Scope;
                }
                ui.end_row();
            }
        });
    }

    fn mw_uds_lesen(&mut self, m: &ecu_werkbank::report::ModuleReport, tx: u16, rx: u16) {
        let dids: Vec<u16> = did_auswahl(&self.db, tx).into_iter().map(|(d, _)| d).collect();
        if dids.is_empty() {
            return;
        }
        let kontext = self.geraet_kontext(m);
        let be = self.backend();
        let labels_dir = self.labels_dir.clone();
        self.status = tr!("Messwerte {a} werden gelesen …", a = format!("{tx:#05x}"));
        self.im_hintergrund(tr!("Messwerte lesen"), move || {
            let db = LabelDb::load_dir(&labels_dir).unwrap_or_default();
            let res: anyhow::Result<Vec<(u16, Vec<u8>)>> = (|| {
                let tp = be.open(tx, rx)?;
                let uds = Uds::new(&*tp).mit_tx(tx);
                uds.diagnostic_session(0x01)?;
                let mut out = Vec::new();
                for did in dids {
                    if let Ok(d) = uds.read_data_by_id(did) {
                        out.push((did, d));
                    }
                }
                Ok(out)
            })();
            Box::new(move |app: &mut App| {
                if !app.geraet_kontext_aktuell(&kontext) {
                    return;
                }
                match res {
                    Ok(werte) => {
                        let n = werte.len();
                        for (did, raw) in &werte {
                            let text = ecu_werkbank::format_value_fuer(&db, Some(tx), *did, raw);
                            app.mw_uds_werte.insert(*did, text);
                        }
                        app.status = tr!("{a} Messwert(e) gelesen.", a = n);
                    }
                    Err(e) => app.status = tr!("Messwerte: {e}", e = format!("{:#}", e)),
                }
            })
        });
    }
}
