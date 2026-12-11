//! GUI: Verbindung, Gebrauchtwagen-Check, geführte Fehlersuche, Reparatur-Modus, Lernhilfe

use super::*;

impl App {
    pub(super) fn connect_window(&mut self, ctx: &egui::Context) {
        let Some(items) = self.con_result.clone() else { return };
        let mut open = true;
        egui::Window::new(tr!("Verbindung prüfen")).open(&mut open).collapsible(false).show(ctx, |ui| {
            ui.weak(self.backend().describe());
            for (st, t) in &items {
                ui.horizontal_wrapped(|ui| {
                    dot(ui, stufe_color(*st));
                    ui.label(t);
                });
            }
            let adapter = ecu_werkbank::adapter::liste();
            ui.add_space(6.0);
            ui.strong(tr!("Angesteckte Adapter"));
            if adapter.is_empty() {
                ui.weak(tr!("Keine Adapter gefunden."));
            }
            egui::Grid::new("adapter_liste").num_columns(4).spacing([10.0, 3.0]).show(ui, |ui| {
                for a in &adapter {
                    dot(ui, stufe_color(a.stufe));
                    ui.label(a.art.name());
                    ui.monospace(&a.name);
                    ui.vertical(|ui| {
                        ui.weak(&a.text);
                        if let Some(h) = &a.hinweis {
                            ui.label(egui::RichText::new(format!("→ {h}")).small());
                        }
                    });
                    ui.end_row();
                }
            });
            ui.horizontal(|ui| {
                if ui.button(tr!("↻ erneut prüfen")).clicked() {
                    self.verbindung_pruefen();
                }
                if ui.button(tr!("🔎 Auto suchen (CAN und DoIP)")).clicked() {
                    self.zugang_erkennen();
                }
            });
        });
        if !open {
            self.con_result = None;
        }
    }

    pub(super) fn start_kaufcheck(&mut self) {
        if self.kc_job.is_some() {
            return;
        }
        let be = self.backend();
        let labels_dir = self.labels_dir.clone();
        let (tx, rx) = mpsc::channel();
        let Some(sperre) = self.bus_belegen(tr!("Kaufcheck")) else { return };
        crate::hintergrund::faden(move || {
            let _sperre = sperre; // Adapter bis zum Ende dieses Threads belegt
            let db = LabelDb::load_dir(&labels_dir).unwrap_or_default();
            let res = ecu_werkbank::usedcar::run(&be, &db, |p| {
                let _ = tx.send(KcMsg::Progress(p.to_string()));
            })
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(KcMsg::Done(res));
        });
        self.kc_job = Some(rx);
        self.kc_result = None;
    }

    pub(super) fn poll_kaufcheck(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.kc_job else { return };
        let mut done = None;
        while let Ok(m) = rx.try_recv() {
            match m {
                KcMsg::Progress(p) => self.kc_progress = p,
                KcMsg::Done(r) => done = Some(r),
            }
        }
        let Some(res) = done else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        self.kc_job = None;
        match res {
            Ok(mut e) => {
                e.report.note = self.kc_note.trim().to_string();
                // Kauf-Check: Fahrzeug nur über die VIN zuordnen (nicht das aktive Fahrzeug!)
                let mut probleme = Vec::new();
                let path = merken(&mut probleme, &tr!("Fahrzeugordner"), e.report.assign_vehicle(None).and_then(|v| v.sub("berichte")))
                    .map(|d| d.join(ecu_werkbank::vehicle::stamped("kaufcheck", "pdf")));
                let saved = path.and_then(|p| merken(&mut probleme, &p.display().to_string(), ecu_werkbank::ablage::schreiben(&p, e.to_pdf())).map(|_| p));
                merken(&mut probleme, &tr!("Scan"), ecu_werkbank::history::save(&e.report));
                if let Some(p) = &saved {
                    self.pdf_last = Some(p.clone());
                }
                self.status = tr!("Gebrauchtwagen-Check: {a}", a = e.gesamt.text());
                probleme_melden(&mut self.status, &probleme);
                self.kc_result = Some((e.punkte.clone(), e.gesamt, e.urteil().to_string(), saved));
            }
            Err(err) => self.status = tr!("Gebrauchtwagen-Check: {err}", err = err),
        }
    }

    /// Andere Marken (z. B. Mercedes): Steuergeräte suchen, Kennung + Fehler lesen.
    pub(super) fn ui_fremd(&mut self, ui: &mut egui::Ui) {
        // Ergebnis der Suche abholen
        if let Some(rx) = &self.fm_job {
            let mut fertig = None;
            while let Ok(m) = rx.try_recv() {
                match m {
                    FmMsg::Progress(p) => self.fm_progress = p,
                    FmMsg::Done(r) => fertig = Some(r),
                }
            }
            match fertig {
                Some(Ok((mut r, s))) => {
                    self.fm_job = None;
                    // Fahrzeugordner (nach Fahrgestellnummer), Historie, PDF
                    let mut probleme = Vec::new();
                    self.fm_pdf = None;
                    if let Some(v) = merken(&mut probleme, &tr!("Fahrzeugordner"), r.assign_vehicle(self.active_vehicle.as_deref())) {
                        if self.active_vehicle.as_deref() != Some(v.key.as_str()) {
                            self.set_active_vehicle(Some(v.key.clone()));
                        }
                        if let Some(d) = merken(&mut probleme, &tr!("Berichte-Ordner"), v.sub("berichte")) {
                            let p = d.join(ecu_werkbank::vehicle::stamped("fehlerspeicher", "pdf"));
                            self.fm_pdf = merken(&mut probleme, &p.display().to_string(), ecu_werkbank::ablage::schreiben(&p, r.to_pdf())).map(|_| p);
                        }
                    }
                    merken(&mut probleme, &tr!("Scan"), ecu_werkbank::history::save(&r));
                    if let Some(p) = &self.fm_pdf {
                        self.pdf_last = Some(p.clone());
                    }
                    self.status = tr!("{a} Steuergerät(e) gefunden, {b} Fehler.", a = r.modules.len(), b = r.total_dtcs());
                    probleme_melden(&mut self.status, &probleme);
                    self.fm_result = Some((r, s));
                }
                Some(Err(e)) => {
                    self.fm_job = None;
                    self.status = tr!("Suche fehlgeschlagen: {e}", e = e);
                }
                None => ui.ctx().request_repaint_after(std::time::Duration::from_millis(200)),
            }
        }
        ui.heading(tr!("Andere Marken (z. B. Mercedes, BMW, Opel)"));
        ui.label(tr!("Sucht die Steuergeräte an der OBD-Buchse und liest Kennung und Fehlerspeicher mit den genormten Diensten (UDS / KWP2000 auf CAN). Fehlercodes erscheinen genormt (P/C/B/U); Klartext gibt es nur für genormte Codes."));
        ui.weak(tr!("Sicher: erst wird nur zugehört, benutzte CAN-IDs werden nie angesprochen, gefragt wird nur „Tester Present“. Ist die Buchse an einem Fahrzeug-Bus mit viel Verkehr, werden nur die OBD-Adressen gefragt. Nicht möglich: Codierung, Anpassungen, Herstellertexte, ältere Autos mit K-Leitung."));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let laeuft = self.fm_job.is_some();
            if ui.add_enabled(!laeuft, egui::Button::new(tr!("🔍 Steuergeräte suchen und Fehler lesen"))).on_hover_text(tr!("Dauert mit CAN-Adapter etwa 30 Sekunden. Zündung an, Motor aus.")).clicked() {
                let be = self.backend();
                let labels_dir = self.labels_dir.clone();
                let (tx, rx) = mpsc::channel();
                let Some(sperre) = self.bus_belegen(tr!("Andere Marken: Steuergeräte suchen")) else { return };
                crate::hintergrund::faden(move || {
                    let _sperre = sperre; // Adapter bis zum Ende dieses Threads belegt
                    let db = LabelDb::load_dir(&labels_dir).unwrap_or_default();
                    let res = ecu_werkbank::fremd::scan(&be, &db, |p| {
                        let _ = tx.send(FmMsg::Progress(p.to_string()));
                    })
                    .map_err(|e| format!("{e:#}"));
                    let _ = tx.send(FmMsg::Done(res));
                });
                self.fm_job = Some(rx);
                self.fm_result = None;
                self.fm_confirm = None;
                self.fm_progress = tr!("Starte…");
            }
            if laeuft {
                ui.spinner();
                ui.weak(&self.fm_progress);
            }
            if let Some(p) = self.fm_pdf.clone() {
                if ui.button(tr!("📄 PDF öffnen")).clicked() {
                    let _ = std::process::Command::new(OEFFNER).arg(&p).spawn();
                }
            }
        });
        let Some((r, s)) = self.fm_result.clone() else { return };
        ui.separator();
        if s.nur_obd {
            ui.colored_label(stufe_color(Stufe::Hinweis), tr!("Nur die OBD-Adressen wurden gefragt ({a} CAN-IDs mit Verkehr gesehen bzw. kein CAN-Adapter). Weitere Steuergeräte sind so nicht erreichbar.", a = s.verkehr));
        }
        if let Some(v) = &r.vin {
            ui.label(tr!("Fahrgestellnummer: {a}", a = v));
            if let Some(m) = ecu_werkbank::marken::aus_vin(v) {
                ui.label(egui::RichText::new(tr!("Marke: {a}", a = m)).strong());
                ui.weak(ecu_werkbank::marken::hinweis(m));
            }
        }
        if r.modules.is_empty() {
            ui.label(tr!("Kein Steuergerät hat geantwortet. Zündung an? Bitrate 500 kbit/s? Ältere Autos (K-Leitung) gehen mit diesem Adapter nicht."));
            return;
        }
        let mut loeschen = None;
        egui::ScrollArea::vertical().id_source("fremd").show(ui, |ui| {
            for (i, m) in r.modules.iter().enumerate() {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        dot(ui, stufe_color(if m.dtc_count() > 0 { Stufe::Warnung } else { Stufe::Gut }));
                        let name = if m.name.is_empty() { tr!("Steuergerät") } else { m.name.clone() };
                        ui.strong(format!("{name}  ·  {}  ·  {}", m.can, m.protocol));
                    });
                    for id in &m.ident {
                        ui.weak(id);
                    }
                    match &m.dtcs {
                        None => {
                            ui.weak(tr!("Fehlerspeicher nicht lesbar"));
                        }
                        Some(l) if l.is_empty() => {
                            ui.label(tr!("Keine Fehler gespeichert"));
                        }
                        Some(l) => {
                            for d in l {
                                let mut t = format!("{}  {}", d.code, if d.text.is_empty() { tr!("(kein Klartext)") } else { d.text.clone() });
                                if let Some(a) = &d.alt {
                                    t.push_str(&format!("  ·  {a}"));
                                }
                                ui.label(egui::RichText::new(t).monospace());
                                ui.weak(format!("    {}", d.status));
                            }
                            if let Some((tx, rx)) = ecu_werkbank::fremd::ids_aus_text(&m.can) {
                                if self.fm_confirm == Some(i) {
                                    ui.horizontal(|ui| {
                                        ui.colored_label(stufe_color(Stufe::Hinweis), tr!("Fehler in diesem Steuergerät wirklich löschen?"));
                                        if m.protocol == "OBD" {
                                            ui.colored_label(stufe_color(Stufe::Hinweis), tr!("(über OBD — setzt auch die Readiness zurück)"));
                                        }
                                        if ui.button(tr!("Ja, löschen")).clicked() {
                                            loeschen = Some((i, tx, rx, m.protocol.clone()));
                                        }
                                        if ui.button(tr!("Nein")).clicked() {
                                            self.fm_confirm = None;
                                        }
                                    });
                                } else if ui.button(tr!("✖ Fehler löschen…")).clicked() {
                                    self.fm_confirm = Some(i);
                                }
                            }
                        }
                    }
                });
            }
        });
        if let Some((i, tx, rx, prot)) = loeschen {
            self.fm_confirm = None;
            let be = self.backend();
            let dir = self.labels_dir.clone();
            self.im_hintergrund_schreiben(tr!("Fehler löschen"), move || {
                let r = ecu_werkbank::fremd::loeschen(&be, tx, rx, &prot).map(|()| {
                    // nachlesen
                    let db = LabelDb::load_dir(&dir).unwrap_or_default();
                    ecu_werkbank::fremd::lesen(&be, &db, tx, rx).ok()
                });
                Box::new(move |app: &mut App| match r {
                    Ok(neu) => {
                        if let (Some(neu), Some((r, _))) = (neu, app.fm_result.as_mut()) {
                            if let Some(m) = r.modules.get_mut(i) {
                                *m = neu;
                            }
                        }
                        app.status = tr!("Fehler gelöscht und nachgelesen.");
                    }
                    Err(e) => app.status = tr!("Löschen nicht möglich: {e}", e = format!("{e:#}")),
                })
            });
        }
    }

    /// Gebrauchtwagen-Check aus dem letzten gespeicherten Scan (ohne Auto).
    pub(super) fn kaufcheck_aus_scan(&mut self) {
        let Some(key) = self.active_vehicle.clone() else { return };
        let Some(r) = ecu_werkbank::usedcar::letzter_scan(&key) else {
            self.status = tr!("Für dieses Fahrzeug ist noch kein Scan gespeichert");
            return;
        };
        let mut e = ecu_werkbank::usedcar::aus_scan(r);
        if !self.kc_note.trim().is_empty() {
            e.report.note = self.kc_note.trim().to_string();
        }
        let saved = ecu_werkbank::vehicle::load(&key)
            .and_then(|v| v.sub("berichte").ok())
            .map(|d| d.join(ecu_werkbank::vehicle::stamped("kaufcheck", "pdf")))
            .and_then(|p| ecu_werkbank::ablage::schreiben(&p, e.to_pdf()).ok().map(|_| p));
        if let Some(p) = &saved {
            self.pdf_last = Some(p.clone());
        }
        self.status = tr!("Gebrauchtwagen-Check aus dem Scan vom {a}: {b}", a = e.aus_scan.clone().unwrap_or_default(), b = e.gesamt.text());
        self.kc_result = Some((e.punkte.clone(), e.gesamt, e.urteil().to_string(), saved));
    }

    /// Codes aus dem letzten Scan des aktiven Fahrzeugs (für die Fehlersuche).
    pub(super) fn recent_codes(&self) -> Vec<(String, String)> {
        let Some(k) = &self.active_vehicle else { return vec![] };
        ecu_werkbank::history::letzter(k)
            .map(|(_, r)| {
                r.modules
                    .iter()
                    .flat_map(|m| m.dtcs.iter().flatten().map(|d| (d.alt_code().unwrap_or(&d.code).to_string(), d.text.clone())))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn open_tool(&mut self, w: ecu_werkbank::guide::Werkzeug) {
        use ecu_werkbank::guide::Werkzeug::*;
        match w {
            Gemisch => self.status = tr!("Gemisch-Assistent: weiter unten in diesem Reiter starten."),
            Pruefergebnisse => {
                self.run_mode06();
                self.status = tr!("Prüfergebnisse gelesen — weiter unten in diesem Reiter.");
            }
            Batterie => self.tab = Tab::Batterie,
            Readiness => {
                self.tab = Tab::Obd;
                self.obd_ready_live = true;
            }
            FreezeFrame => {
                self.tab = Tab::Obd;
                self.freeze_frame_lesen();
            }
            LiveWerte => self.tab = Tab::Scope,
            Websuche => {
                let model = self.vehicle_model();
                open_code_search(&self.gf_code.clone(), &model, &mut self.status);
            }
            FehlerLoeschen => self.status = tr!("Reparatur-Modus: in diesem Reiter oben (Schritt 3 löscht die Fehler)."),
        }
    }

    pub(super) fn rp_scan(&mut self, step: u8) {
        let be = self.backend();
        let labels_dir = self.labels_dir.clone();
        let (tx, rx) = mpsc::channel();
        let Some(sperre) = self.bus_belegen(tr!("Reparatur-Scan")) else { return };
        if step == 1 {
            // ein neuer Versuch ersetzt den alten Vorher-Stand — schlägt er fehl,
            // gilt der alte nicht stillschweigend weiter (auch nicht der gespeicherte Fall)
            self.rp_verwerfen();
            self.rp_fall_fuer = self.active_vehicle.clone();
        }
        self.rp_nr = self.verbindung_nr();
        crate::hintergrund::faden(move || {
            let _sperre = sperre; // Adapter bis zum Ende dieses Threads belegt
            let db = LabelDb::load_dir(&labels_dir).unwrap_or_default();
            let r = ecu_werkbank::report::scan(&be, &db, true, |_| {}).map(|r| {
                // nach der Reparatur: welche Abgas-Tests sind noch offen? (für den Bericht)
                let rd = if step == 2 { ecu_werkbank::repair::readiness_lesen(&be) } else { ecu_werkbank::repair::Readiness::Geprueft(Vec::new()) };
                (r, rd)
            });
            let _ = tx.send(r.map_err(|e| format!("{e:#}")));
        });
        self.rp_job = Some((step, rx));
    }

    /// „Ja, löschen“ im Reparatur-Modus: Fehlerspeicher löschen — nur zum
    /// Vorher-Stand dieser Verbindung und nur, wenn die VIN des angeschlossenen
    /// Autos passt (geprüft im Auftrag, direkt vor dem Senden).
    pub(super) fn rp_loeschen(&mut self) {
        self.rp_confirm_clear = false;
        if self.verbindung_nr() != self.rp_nr {
            // Sicherheitsnetz: sollte nach einem Wechsel schon verworfen sein
            self.rp_verwerfen();
            self.status = tr!("Reparatur-Modus: Fahrzeug oder Verbindung gewechselt — Vorher-Stand verworfen, nichts gelöscht.");
        } else if let Some(b) = self.rp_before.clone() {
            let be = self.backend();
            self.im_hintergrund_schreiben(tr!("Alle Fehler löschen"), move || {
                // nur löschen, wenn das angeschlossene Auto das des Vorher-Stands ist
                let r = ecu_werkbank::repair::loeschen_geprueft(&be, &b);
                let key = b.vehicle.clone();
                Box::new(move |app: &mut App| match r {
                    Ok(r) => {
                        let text = tr!("{ok} von {a} Steuergerät(en) gelöscht.", ok = r.iter().filter(|(_, x)| x.is_ok()).count(), a = r.len());
                        let kurz = tr!("{ok} von {a}", ok = r.iter().filter(|(_, x)| x.is_ok()).count(), a = r.len());
                        app.status = text;
                        // im Reparaturfall vermerken (falls einer gespeichert ist)
                        if ecu_werkbank::reparaturfall::laden(&key).is_some() {
                            if let Err(e) = ecu_werkbank::reparaturfall::aendern(&key, |f| f.geloescht = Some((ecu_werkbank::reparaturfall::jetzt(), kurz))) {
                                app.status.push_str(&format!(" ({e:#})"));
                            }
                        }
                        app.rp_cleared = r;
                    }
                    Err(e) => app.status = format!("{e:#}"),
                })
            });
        } else {
            self.status = tr!("Reparatur-Modus: kein Vorher-Stand — bitte zuerst Schritt 1.");
        }
    }

    /// Vorher-Stand, Lösch-Bestätigung und Lösch-Ergebnis verwerfen (neuer
    /// Versuch, Fahrzeug- oder Adapterwechsel).
    pub(super) fn rp_verwerfen(&mut self) {
        self.rp_before = None;
        self.rp_confirm_clear = false;
        self.rp_ohne_vin = false;
        self.rp_cleared.clear();
        // gespeicherter Fall bleibt; beim nächsten Bild für das (neue) aktive Fahrzeug prüfen
        self.rp_fall_fuer = None;
        self.rp_probefahrt.clear();
    }

    /// Gespeicherten Reparaturfall des aktiven Fahrzeugs fortsetzen (nach Neustart oder
    /// Wechsel). Gibt keine Freigabe: Löschen und Nachprüfung prüfen weiter die VIN.
    pub(super) fn rp_fall_tick(&mut self) {
        if self.rp_before.is_some() || self.rp_job.is_some() {
            return;
        }
        let Some(key) = self.active_vehicle.clone() else { return };
        if self.rp_fall_fuer.as_deref() == Some(key.as_str()) {
            return;
        }
        self.rp_fall_fuer = Some(key.clone());
        let Some(f) = ecu_werkbank::reparaturfall::laden(&key) else { return };
        match f.vorher_laden(&key) {
            Ok(r) => {
                // zur aktuellen Verbindung; ein späterer Wechsel verwirft ihn wieder aus dem Speicher
                let nr = self.verbindung_nr();
                if self.active_vehicle.as_deref() != Some(key.as_str()) {
                    return;
                }
                self.rp_nr = nr;
                self.rp_before = Some(r);
                self.rp_fall_fuer = Some(key);
                self.rp_arbeiten = f.arbeiten.clone();
                self.rp_cleared.clear();
                self.status = tr!("Offener Reparaturfall vom {a} fortgesetzt. {b}", a = f.begonnen, b = f.naechster_schritt());
            }
            Err(e) => self.status = format!("{e:#}"),
        }
    }

    /// Arbeiten im gespeicherten Fall festhalten.
    pub(super) fn rp_arbeiten_speichern(&mut self) {
        let Some(key) = self.rp_before.as_ref().map(|b| b.vehicle.clone()) else { return };
        if ecu_werkbank::reparaturfall::laden(&key).is_some() {
            let a = self.rp_arbeiten.clone();
            if let Err(e) = ecu_werkbank::reparaturfall::aendern(&key, |f| f.arbeiten = a) {
                self.status = format!("{e:#}");
            }
        }
    }

    /// Probefahrt im Fall vermerken.
    pub(super) fn rp_probefahrt_eintragen(&mut self) {
        let Some(key) = self.rp_before.as_ref().map(|b| b.vehicle.clone()) else { return };
        let notiz = self.rp_probefahrt.trim().to_string();
        self.status = match ecu_werkbank::reparaturfall::aendern(&key, |f| f.probefahrten.push((ecu_werkbank::reparaturfall::jetzt(), notiz))) {
            Ok(f) => {
                self.rp_probefahrt.clear();
                tr!("Probefahrt eingetragen. {a}", a = f.naechster_schritt())
            }
            Err(e) => format!("{e:#}"),
        };
    }

    /// Fall abbrechen: gespeicherten Stand löschen (Vorher-Scan bleibt in der Historie).
    pub(super) fn rp_fall_abbrechen(&mut self) {
        let key = self.rp_before.as_ref().map(|b| b.vehicle.clone()).or_else(|| self.active_vehicle.clone());
        if let Some(k) = &key {
            if let Err(e) = ecu_werkbank::reparaturfall::beenden(k) {
                self.status = format!("{e:#}");
                return;
            }
        }
        self.rp_verwerfen();
        self.rp_arbeiten.clear();
        self.rp_fall_fuer = self.active_vehicle.clone();
        self.status = tr!("Reparaturfall abgebrochen. Der Vorher-Scan bleibt in der Historie.");
    }

    pub(super) fn poll_repair(&mut self, ctx: &egui::Context) {
        let vorher = self.rp_before.is_some();
        self.rp_fall_tick();
        if !vorher && self.rp_before.is_some() {
            ctx.request_repaint(); // fortgesetzten Fall gleich zeigen
        }
        let Some((step, rx)) = &self.rp_job else { return };
        let step = *step;
        let Ok(res) = rx.try_recv() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        };
        self.rp_job = None;
        if self.verbindung_nr() != self.rp_nr {
            self.status = tr!("Reparatur-Modus: Fahrzeug oder Verbindung wurde gewechselt — Scan verworfen.");
            return;
        }
        let (mut r, readiness) = match res {
            Ok(r) => r,
            Err(e) => {
                self.status = tr!("Reparatur-Modus: {e}", e = e);
                return;
            }
        };
        if let Err(e) = r.assign_vehicle(self.active_vehicle.as_deref()) {
            self.status = tr!("Fahrzeugordner nicht verfügbar: {e}", e = format!("{e:#}"));
            return;
        }
        if step == 1 {
            // erst nach erfolgreicher Speicherung gilt der Scan als Vorher-Stand
            match ecu_werkbank::repair::vorher_festhalten(&mut r) {
                Ok(p) => {
                    self.status = tr!("Vorher-Stand gesichert: {a} Fehler ({b}).", a = r.total_dtcs(), b = p.display());
                    if r.vin.as_deref().and_then(ecu_werkbank::bindung::gueltige_vin).is_none() {
                        // ohne VIN gibt es später weder Löschen noch Vergleich — gleich sagen, nicht erst nach der Reparatur
                        self.status.push_str(&tr!(" Achtung: keine lesbare Fahrgestellnummer — Löschen ist gesperrt, der Bericht nur mit Haken „ohne VIN“. Besser: Zündung an und Schritt 1 wiederholen."));
                    }
                    // als Reparaturfall speichern — dann geht es auch nach einem Neustart weiter
                    match ecu_werkbank::reparaturfall::beginnen(&p, &r) {
                        Ok(_) => {
                            self.rp_fall_fuer = Some(r.vehicle.clone());
                            if !self.rp_arbeiten.trim().is_empty() {
                                let a = self.rp_arbeiten.clone();
                                let _ = ecu_werkbank::reparaturfall::aendern(&r.vehicle, |f| f.arbeiten = a);
                            }
                        }
                        Err(e) => self.status.push_str(&tr!(" (Reparaturfall nicht gespeichert, geht beim Beenden verloren: {e})", e = format!("{e:#}"))),
                    }
                    self.rp_before = Some(r);
                    self.rp_cleared.clear();
                }
                Err(e) => self.status = tr!("Reparatur-Modus: {e}", e = format!("{e:#}")),
            }
            return;
        }
        let Some(before) = self.rp_before.clone() else {
            self.status = tr!("Reparatur-Modus: kein Vorher-Stand — bitte zuerst Schritt 1.");
            return;
        };
        // gehört der Nachher-Scan zum selben Auto? (Haken „ohne VIN“ gilt nur einmal)
        let ohne_vin = std::mem::take(&mut self.rp_ohne_vin);
        let zuordnung = match ecu_werkbank::repair::zuordnen(&before, &r, ohne_vin) {
            Ok(z) => z,
            Err(e) => {
                self.status = tr!("Reparatur-Modus: {e}", e = format!("{e:#}"));
                return;
            }
        };
        r.reparatur = self.rp_arbeiten.trim().to_string();
        r.comparison = ecu_werkbank::history::compare_with_previous(&r);
        if let Err(e) = ecu_werkbank::history::save(&r) {
            // Vorher-Stand bleibt: Nachprüfung lässt sich wiederholen
            self.status = tr!("Reparatur-Modus: Nachher-Scan nicht gesichert — {e}", e = format!("{e:#}"));
            return;
        }
        let path = ecu_werkbank::vehicle::load(&r.vehicle)
            .ok_or_else(|| anyhow::anyhow!(tr!("Fahrzeug {a} nicht gefunden", a = r.vehicle)))
            .and_then(|v| v.sub("berichte"))
            .map(|d| d.join(ecu_werkbank::vehicle::stamped("reparaturbericht", "pdf")));
        let p: PathBuf = match path {
            Ok(p) => p,
            Err(e) => {
                self.status = tr!("Reparaturbericht: Ordner nicht verfügbar — {e}", e = format!("{e:#}"));
                return;
            }
        };
        // Arbeiten plus Ablauf aus dem gespeicherten Fall (Löschen, Probefahrten)
        let fall = ecu_werkbank::reparaturfall::laden(&before.vehicle);
        let arbeiten = fall.as_ref().map_or_else(|| self.rp_arbeiten.clone(), |f| f.bericht_text(&self.rp_arbeiten));
        if let Err(e) = ecu_werkbank::ablage::schreiben(&p, ecu_werkbank::repair::bericht_pdf(&before, &r, &arbeiten, &readiness, zuordnung)) {
            self.status = tr!("Reparaturbericht nicht gespeichert ({a}): {e}", a = p.display(), e = e);
            return;
        }
        let b = ecu_werkbank::repair::bewerten(&before, &r, &readiness);
        self.status = tr!(
            "Reparaturbericht gespeichert — {u} ({a} behoben, {b} noch da, {c} nicht nachgeprüft): {d}",
            u = b.urteil.text(),
            a = b.diff.gone.len(),
            b = b.diff.still.len(),
            c = b.diff.ungeprueft.len(),
            d = p.display()
        );
        if fall.is_some() {
            if let Err(e) = ecu_werkbank::reparaturfall::beenden(&before.vehicle) {
                self.status.push_str(&format!(" ({e:#})"));
            }
        }
        self.pdf_last = Some(p);
        self.rp_verwerfen();
        self.rp_arbeiten.clear();
        self.hist_refresh();
    }

    pub(super) fn ui_diag_extra(&mut self, ui: &mut egui::Ui) {
        // ---------- Gebrauchtwagen-Check ----------
        ui.heading(tr!("Gebrauchtwagen-Check"));
        ui.label(tr!("Vor dem Autokauf: gelöschte Fehler, Tacho-Plausibilität, Fahrgestellnummern aller Steuergeräte, Readiness, Abgas-Tests, Batterie — mit PDF „Kaufberatung“."));
        ui.horizontal(|ui| {
            ui.add_sized([260.0, 20.0], egui::TextEdit::singleline(&mut self.kc_note).hint_text(tr!("Notiz, z. B. Verkäufer / Inserat")));
            if ui.add_enabled(self.kc_job.is_none(), egui::Button::new(tr!("🔍 Check starten"))).clicked() {
                self.start_kaufcheck();
            }
            if ui
                .add_enabled(self.kc_job.is_none() && self.active_vehicle.is_some(), egui::Button::new(tr!("📄 Aus letztem Scan (ohne Auto)")))
                .on_hover_text(tr!("Erstellt den Check aus dem letzten gespeicherten Scan des gewählten Fahrzeugs — am besten einem Schnell-Check, der enthält Readiness und Abgas-Prüfwerte."))
                .clicked()
            {
                self.kaufcheck_aus_scan();
            }
            if self.kc_job.is_some() {
                ui.spinner();
                ui.weak(&self.kc_progress);
            }
        });
        if let Some((pts, gesamt, urteil, path)) = self.kc_result.clone() {
            ui.label(egui::RichText::new(urteil).strong().color(stufe_color(gesamt)));
            for x in &pts {
                ui.horizontal_wrapped(|ui| {
                    dot(ui, stufe_color(x.stufe));
                    ui.strong(format!("{}:", x.bereich));
                    ui.label(&x.text);
                });
            }
            if let Some(p) = path {
                if ui.button(tr!("📄 Kaufberatung (PDF) öffnen")).clicked() {
                    open_path(&p, &mut self.status);
                }
            }
        }

        // ---------- Geführte Fehlersuche ----------
        ui.add_space(10.0);
        ui.separator();
        ui.heading(tr!("Geführte Fehlersuche"));
        ui.horizontal(|ui| {
            ui.label(tr!("Fehlercode:"));
            ui.add_sized([90.0, 20.0], egui::TextEdit::singleline(&mut self.gf_code).hint_text("P0300"));
            let codes = self.recent_codes();
            if !codes.is_empty() {
                egui::ComboBox::from_id_source("gfcodes").selected_text(tr!("aus letztem Scan …")).width(240.0).show_ui(ui, |ui| {
                    for (c, t) in &codes {
                        if ui.selectable_label(false, format!("{c}  {t}")).clicked() {
                            self.gf_code = c.clone();
                        }
                    }
                });
            }
        });
        let code = self.gf_code.trim().to_uppercase();
        if !code.is_empty() {
            let plan = ecu_werkbank::guide::plan_for(&code);
            if self.gf_for != code {
                self.gf_for = code.clone();
                self.gf_done = vec![false; plan.schritte.len()];
            }
            let text = self.db.dtc_description(&code).or_else(|| self.db.dtc_description(&ecu_werkbank::guide::normalize(&code))).unwrap_or("").to_string();
            ui.strong(format!("{} — {}", plan.titel, text));
            for (q, t) in ecu_werkbank::wissen::suchen(&code, &self.vehicle_model()).into_iter().filter(|(q, _)| q.starts_with("eigene")) {
                ui.colored_label(egui::Color32::from_rgb(120, 180, 240), tr!("Fehlerbild [{q}]: {t}", q = q, t = t));
            }
            for n in self.repairs_for(&code) {
                ui.colored_label(egui::Color32::from_rgb(225, 150, 50), tr!("Früher: {n}", n = n));
            }
            let mut open: Option<ecu_werkbank::guide::Werkzeug> = None;
            for (i, st) in plan.schritte.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.gf_done[i], "");
                    ui.add(egui::Label::new(format!("{}. {}", i + 1, st.text)).wrap());
                    if let Some(w) = st.werkzeug {
                        if ui.small_button(format!("▶ {}", w.name())).clicked() {
                            open = Some(w);
                        }
                    }
                });
            }
            if let Some(w) = open {
                self.open_tool(w);
            }
            ui.horizontal(|ui| {
                ui.add_sized([300.0, 20.0], egui::TextEdit::singleline(&mut self.gf_note).hint_text(tr!("Ergebnis / Ursache, z. B. Zündspule Zyl. 3 defekt")));
                if ui.button(tr!("💾 Als Reparatur-Notiz speichern")).on_hover_text(tr!("Erledigte Schritte + Notiz zum letzten Scan des aktiven Fahrzeugs")).clicked() {
                    let done: Vec<String> = plan.schritte.iter().zip(&self.gf_done).filter(|(_, d)| **d).map(|(s, _)| s.text.split(['.', ':', '—']).next().unwrap_or(s.text).to_string()).collect();
                    let note = format!("{code}: {}{}", self.gf_note.trim(), if done.is_empty() { String::new() } else { tr!(" (geprüft: {a})", a = done.join("; ")) });
                    match self.active_vehicle.clone().and_then(|k| ecu_werkbank::history::letzter(&k)) {
                        Some((p, _)) => match ecu_werkbank::history::set_repair_note(&p, &note) {
                            Ok(()) => {
                                self.status = tr!("Notiz gespeichert.");
                                self.rep_cache.clear();
                            }
                            Err(e) => self.status = format!("{e:#}"),
                        },
                        None => self.status = tr!("Kein Scan des aktiven Fahrzeugs — erst Fehler-PDF oder Schnell-Check."),
                    }
                }
            });
        }

        // ---------- Reparatur-Modus ----------
        ui.add_space(10.0);
        ui.separator();
        ui.heading(tr!("Reparatur-Modus (vorher / nachher)"));
        let busy = self.rp_job.is_some();
        ui.horizontal(|ui| {
            let label = if self.rp_before.is_some() { tr!("1. Vorher-Stand gesichert ✔").replace('✔', "(OK)") } else { tr!("1. Vorher-Stand sichern") };
            if ui.add_enabled(!busy, egui::Button::new(label)).clicked() {
                self.rp_scan(1);
            }
            if busy {
                ui.spinner();
            }
            if let Some(b) = &self.rp_before {
                ui.weak(tr!("{a} · {b} Fehler", a = b.created, b = b.total_dtcs()));
            }
        });
        if self.rp_before.is_some() {
            let mut speichern = false;
            ui.horizontal(|ui| {
                ui.label(tr!("2. Durchgeführte Arbeiten:"));
                speichern = ui.add_sized([320.0, 20.0], egui::TextEdit::singleline(&mut self.rp_arbeiten).hint_text(tr!("z. B. Zündkerzen + Zündspule Zyl. 3 erneuert"))).lost_focus();
            });
            if speichern {
                self.rp_arbeiten_speichern();
            }
            ui.horizontal(|ui| {
                if !self.rp_confirm_clear {
                    if ui.button(tr!("3. Alle Fehler löschen…")).clicked() {
                        self.rp_confirm_clear = true;
                    }
                } else {
                    ui.colored_label(stufe_color(Stufe::Hinweis), tr!("Löscht alle Fehler und die Readiness."));
                    if ui.button(tr!("Ja, löschen")).clicked() {
                        self.rp_loeschen();
                    }
                    if ui.button(tr!("Abbrechen")).clicked() {
                        self.rp_confirm_clear = false;
                    }
                }
                if ui.button(tr!("4. Probefahrt: Readiness-Assistent")).clicked() {
                    self.tab = Tab::Obd;
                    self.obd_ready_live = true;
                }
                if ui.add_enabled(!busy, egui::Button::new(tr!("5. Nachher prüfen » Reparaturbericht"))).clicked() {
                    self.rp_scan(2);
                }
                ui.checkbox(&mut self.rp_ohne_vin, tr!("ohne VIN"))
                    .on_hover_text(tr!("Nur wenn sicher dasselbe Auto: Bericht auch ohne lesbare Fahrgestellnummer, im PDF als „nicht bestätigt“ gekennzeichnet. Gilt für einen Versuch. Löschen bleibt gesperrt."));
            });
            for (m, r) in &self.rp_cleared {
                ui.weak(format!("  {m}: {}", match r { Ok(()) => tr!("gelöscht").to_string(), Err(e) => e.clone() }));
            }
            // gespeicherter Fall: Probefahrt eintragen, Ablauf, abbrechen
            let key = self.rp_before.as_ref().map(|b| b.vehicle.clone()).unwrap_or_default();
            if let Some(f) = ecu_werkbank::reparaturfall::laden(&key) {
                let (mut eintragen, mut abbrechen) = (false, false);
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr!("Probefahrt:"));
                    ui.add_sized([240.0, 20.0], egui::TextEdit::singleline(&mut self.rp_probefahrt).hint_text(tr!("z. B. 20 km, Ruckeln weg")));
                    eintragen = ui.button(tr!("✔ eintragen")).clicked();
                });
                ui.weak(tr!("Reparaturfall seit {a} — {b}", a = f.begonnen, b = f.naechster_schritt()));
                egui::CollapsingHeader::new(tr!("Ablauf dieses Reparaturfalls")).id_source("rp_fall").show(ui, |ui| {
                    for z in f.verlauf() {
                        ui.weak(z);
                    }
                    ui.weak(tr!("Der Fall bleibt gespeichert, auch nach einem Neustart. Löschen und Nachprüfung prüfen jedes Mal die Fahrgestellnummer."));
                    abbrechen = ui.small_button(tr!("✖ Reparaturfall abbrechen")).clicked();
                });
                if eintragen {
                    self.rp_probefahrt_eintragen();
                }
                if abbrechen {
                    self.rp_fall_abbrechen();
                }
            }
        } else {
            ui.weak(tr!("Ablauf: vorher sichern » reparieren » Fehler löschen » Probefahrt » nachher prüfen. Ergebnis: PDF mit Behoben / Noch vorhanden."));
        }
        ui.add_space(10.0);
        ui.separator();
    }

    /// Mitschnitt-Lernhilfe (im Reiter Mitschnitt).
    pub(super) fn ui_learn(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(tr!("Lernhilfe: Label-Einträge aus einem Werkstatt-Mitschnitt")).default_open(!self.learn.is_empty()).show(ui, |ui| {
            ui.label(tr!("Mitschneiden, während ein Werkstattgerät z. B. die Leerlaufdrehzahl anhebt oder codiert. Optional einen zweiten Mitschnitt desselben Ablaufs OHNE die Aktion laden — dann werden nur die neuen Befehle vorgeschlagen."));
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr!("📂 Vergleich (ohne Aktion) laden…")).clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Log", &["log", "txt"]).pick_file() {
                        if let Ok(t) = ecu_werkbank::ablage::lesen(&p) {
                            self.log_cmp = Some((p.display().to_string(), t));
                        }
                    }
                }
                if let Some((n, _)) = &self.log_cmp {
                    ui.weak(tr!("Vergleich: {n}", n = n));
                    if ui.small_button("✖").clicked() {
                        self.log_cmp = None;
                    }
                }
                if ui.button(tr!("🚗 Beispiel mit Werkstatt-Aktion")).clicked() {
                    self.log_text = ecu_werkbank::canlog::demo_log_aktion();
                    self.log_cmp = Some((tr!("(Beispiel ohne Aktion)"), ecu_werkbank::canlog::demo_log()));
                    let d = ecu_werkbank::canlog::Decoder::decode_text(&self.log_text);
                    self.log_lines = d.lines().iter().map(|l| gui_text(l)).collect();
                    self.log_report = gui_text(&d.pruefbericht());
                    self.log_path = tr!("(Beispiel mit Aktion)");
                }
                if ui.add_enabled(!self.log_text.is_empty(), egui::Button::new(tr!("💡 Vorschläge erzeugen"))).clicked() {
                    self.learn = ecu_werkbank::learn::lernen(&self.log_text, self.log_cmp.as_ref().map(|c| c.1.as_str()));
                    if self.learn.is_empty() {
                        self.status = tr!("Keine Stellfunktionen, Schreibbefehle oder Messwerte im Mitschnitt gefunden.");
                    }
                }
            });
            if self.learn.is_empty() {
                return;
            }
            for v in &self.learn {
                ui.label(format!("• {}", v.titel));
            }
            ui.horizontal(|ui| {
                ui.label(tr!("Steuergerät-Adresse:"));
                ui.add_sized([50.0, 20.0], egui::TextEdit::singleline(&mut self.learn_addr));
                ui.label(tr!("Name:"));
                ui.add_sized([180.0, 20.0], egui::TextEdit::singleline(&mut self.learn_name));
                if ui.button(tr!("💾 Als Label speichern")).clicked() {
                    let addr = parse_hex(&self.learn_addr).unwrap_or(0x01);
                    let text = ecu_werkbank::learn::als_label_datei(&self.learn, addr, &self.learn_name);
                    match toml::from_str::<ecu_werkbank::labels::LabelFile>(&text) {
                        Ok(lf) => match ecu_werkbank::db::eigen::mit_db(|db| db.label_speichern(None, &lf)) {
                            Ok(_) => {
                                self.reload_labels();
                                self.status = tr!("Gespeichert (Fahrzeug-Datenbank, Quelle „Eigene Labels“) — dort Namen, Einheiten und Grenzen prüfen.");
                            }
                            Err(e) => self.status = format!("{e:#}"),
                        },
                        Err(e) => self.status = tr!("Vorschlag ungültig: {e}", e = e),
                    }
                }
            });
            let preview = ecu_werkbank::learn::als_label_datei(&self.learn, parse_hex(&self.learn_addr).unwrap_or(1), &self.learn_name);
            egui::ScrollArea::vertical().id_source("learnprev").max_height(220.0).show(ui, |ui| {
                ui.monospace(preview);
            });
        });
        ui.add_space(4.0);
    }
}
