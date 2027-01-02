//! GUI: Fahrzeuge/Fahrzeugakte, Tankbuch, Kosten, Kalender, Datensicherung, Fahrzeug-Erkennung

use super::*;

impl App {
    /// Fahrzeug-Erkennung: Ergebnis abholen, bei freiem Bus neuen Versuch starten.
    pub(super) fn erkennung_tick(&mut self, ctx: &egui::Context) {
        let be = self.backend();
        let fuer = be.describe();
        if fuer != self.erk_fuer {
            // anderer Adapter gewählt: von vorn
            self.erk_fuer = fuer;
            self.erk_fund = None;
            self.erk_zaehler = None;
            self.erk_zuletzt = None;
        }
        if let Some(rx) = &self.erk_job {
            match rx.try_recv() {
                Ok(m) => {
                    self.erk_job = None;
                    self.erkennung_ergebnis(m);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.erk_job = None,
            }
        }
        if !self.erk_an {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        if self.erk_job.is_some() {
            return;
        }
        // nur wenn seit ein paar Sekunden niemand den Bus benutzt
        if !ecu_werkbank::bus::frei_seit().is_some_and(|d| d >= std::time::Duration::from_secs(5)) {
            return;
        }
        let abstand = if self.erk_fund.is_some() { 10 } else { 4 };
        let seit = self.erk_zuletzt.map(|t| t.elapsed()).unwrap_or(std::time::Duration::MAX);
        if seit < std::time::Duration::from_secs(abstand) {
            return;
        }
        self.erk_zuletzt = Some(std::time::Instant::now());
        let (tx, rx) = mpsc::channel();
        let weg = self.erk_fund.as_ref().map(|f| f.weg);
        let vorher = self.erk_zaehler;
        // Bei SocketCAN und DoIP sucht die Erkennung auf beiden Wegen und stellt selbst um.
        let selbst_umstellen = matches!(self.transport.as_str(), "socketcan" | "doip") && ecu_werkbank::can::VERFUEGBAR;
        let iface = (self.transport == "socketcan").then(|| self.iface.clone());
        // nie mitten in einen anderen Auftrag: Adapter belegt → diese Runde still auslassen.
        // Mit Umstellen sucht sie auf allen Schnittstellen und belegt darum alle.
        let sperre = if selbst_umstellen {
            ecu_werkbank::bussperre::alle_belegen(&super::hintergrund::erkennung_name())
        } else {
            ecu_werkbank::bussperre::belegen(&be, &super::hintergrund::erkennung_name())
        };
        let Ok(sperre) = sperre else { return };
        crate::hintergrund::faden(move || {
            let _sperre = sperre;
            use ecu_werkbank::autoerkennung as a;
            use ecu_werkbank::erkennung as e;
            let m = match weg {
                Some(w) => ErkMsg::NochDa(e::noch_da(&be, w)),
                None if selbst_umstellen => {
                    // 1. DoIP: nur ein UDP-Rundruf, kein Verkehr auf dem CAN-Bus
                    if let Some(t) = a::doip_suchen(&a::rundruf_adressen(), a::DOIP_WARTEN_KURZ).into_iter().next() {
                        let f = e::Fund { vin: t.vin.clone(), weg: e::Weg::Doip };
                        ErkMsg::Umstellen(t, f)
                    } else {
                        // 2. CAN: gewähltes Interface oder das erste vorhandene
                        match a::can_schnittstelle(iface.as_deref()) {
                            None => ErkMsg::Ausgelassen,
                            Some(i) => {
                                let cbe = Backend::SocketCan { iface: i.clone() };
                                let gleich = iface.as_deref() == Some(i.as_str());
                                if !e::versuch_lohnt(&cbe, if gleich { vorher } else { None }, seit) {
                                    ErkMsg::Ausgelassen
                                } else {
                                    match e::suchen(&cbe) {
                                        Some(f) if !gleich => ErkMsg::Umstellen(a::Treffer { zugang: a::Zugang::Can { iface: i }, vin: f.vin.clone() }, f),
                                        f => ErkMsg::Gesucht(f, e::zaehler(&cbe)),
                                    }
                                }
                            }
                        }
                    }
                }
                None if !e::versuch_lohnt(&be, vorher, seit) => ErkMsg::Ausgelassen,
                None => {
                    let f = e::suchen(&be);
                    ErkMsg::Gesucht(f, e::zaehler(&be))
                }
            };
            let _ = tx.send(m);
        });
        self.erk_job = Some(rx);
    }

    pub(super) fn erkennung_ergebnis(&mut self, m: ErkMsg) {
        match m {
            ErkMsg::Ausgelassen => {}
            ErkMsg::Gesucht(None, z) => self.erk_zaehler = z,
            ErkMsg::Gesucht(Some(f), z) => {
                self.erk_zaehler = z;
                let v = f.vin.as_deref().and_then(|vin| ecu_werkbank::vehicle::resolve(Some(vin), None).ok());
                match &v {
                    Some(v) => {
                        if self.active_vehicle.as_deref() != Some(v.key.as_str()) {
                            self.set_active_vehicle(Some(v.key.clone()));
                        }
                        self.status = tr!("🚗 Fahrzeug erkannt: {a}", a = v.label());
                    }
                    None => self.status = tr!("🚗 Auto erkannt (Fahrgestellnummer nicht lesbar)."),
                }
                self.erk_fund = Some(f);
            }
            ErkMsg::Umstellen(t, f) => {
                use ecu_werkbank::autoerkennung::Zugang;
                match &t.zugang {
                    Zugang::Can { iface } => {
                        self.transport = "socketcan".into();
                        self.iface = iface.clone();
                    }
                    Zugang::Doip { adresse, .. } => {
                        self.transport = "doip".into();
                        self.port = adresse.clone();
                    }
                }
                // neuer Zugang gilt ab jetzt, nicht wieder von vorn anfangen
                self.erk_fuer = self.backend().describe();
                self.erkennung_ergebnis(ErkMsg::Gesucht(Some(f), None));
                self.status = tr!("{a} — Zugang: {b}", a = self.status.clone(), b = t.text());
            }
            ErkMsg::NochDa(true) => {}
            ErkMsg::NochDa(false) => {
                self.erk_fund = None;
                self.erk_zaehler = None;
                self.status = tr!("Auto getrennt (oder Zündung aus).");
            }
        }
    }

    /// Anzeige in der Kopfzeile: erkanntes Auto bzw. „kein Auto“. Klick schaltet die Erkennung aus/an.
    pub(super) fn erkennung_anzeige(&mut self, ui: &mut egui::Ui) {
        let (text, farbe) = match (&self.erk_fund, self.erk_an) {
            (_, false) => (tr!("Erkennung aus"), ui.visuals().weak_text_color()),
            (Some(f), true) => {
                let name = f.vin.as_deref().and_then(ecu_werkbank::vehicle::find_by_vin).map(|v| v.label()).unwrap_or_else(|| tr!("Auto"));
                (format!("🚗 {name}"), stufe_color(Stufe::Gut))
            }
            (None, true) => (tr!("kein Auto"), ui.visuals().weak_text_color()),
        };
        let hilfe = if self.erk_an {
            tr!("ECUWerkbank schaut alle paar Sekunden (nur lesend), ob ein Auto antwortet, und wählt es automatisch aus. Bei CAN-Adapter und DoIP wird auch der Zugang selbst umgestellt (CAN-Adapter oder Ethernet). Klick: Erkennung ausschalten.")
        } else {
            tr!("Automatische Fahrzeug-Erkennung ist aus. Klick: einschalten.")
        };
        // extend: nicht mitten im Text umbrechen, sondern als Ganzes in die nächste Zeile
        if ui.add(egui::Label::new(egui::RichText::new(text).small().color(farbe)).extend().sense(egui::Sense::click())).on_hover_text(hilfe).clicked() {
            self.erk_an = !self.erk_an;
            let f = ecu_werkbank::history::data_dir().join("erkennung-aus");
            if self.erk_an {
                let _ = ecu_werkbank::ablage::entfernen(f);
            } else {
                let _ = ecu_werkbank::ablage::schreiben(f, "");
                self.erk_fund = None;
            }
        }
    }

    pub(super) fn set_active_vehicle(&mut self, key: Option<String>) {
        // nur umbenannt (dasselbe Auto)? Dann ist das kein Fahrzeugwechsel
        self.umbenennung_uebernehmen();
        self.active_vehicle = key;
        self.code_bk = None; // Codier-Helfer lädt die Sicherung des neuen Fahrzeugs
        // gewähltes Steuergerät und Codierung gehören zum alten Auto
        self.code_tp20 = None;
        self.code_name.clear();
        self.code_bytes.clear();
        self.code_quelle = None;
        self.code_read = None;
        self.code_confirm = false;
        self.code_kurz = None;
        self.code_undo.clear();
        self.code_edit = None;
        let f = ecu_werkbank::history::data_dir().join("aktives-fahrzeug");
        let _ = ecu_werkbank::ablage::schreiben(f, self.active_vehicle.clone().unwrap_or_default());
        // Labeldateien passen zu den Steuergeräten des Fahrzeugs
        // anderes Auto, andere Teilenummern: Datenbank-Wissen neu zuordnen
        self.mw_teile.clear();
        self.mw_texte_neu_laden();
        if let Some(k) = &self.active_vehicle {
            self.hist_vehicle = k.clone();
            self.hist_refresh();
        }
    }

    /// Unterordner des aktiven Fahrzeugs (ohne aktives: „ohne-Fahrzeug“).
    pub(super) fn vehicle_sub(&self, sub: &str) -> Option<PathBuf> {
        ecu_werkbank::vehicle::resolve(None, self.active_vehicle.as_deref()).ok()?.sub(sub).ok()
    }

    /// Sichtbare Kurven als MDF4 in den Fahrzeugordner (scope/).
    pub(super) fn scope_mdf(&mut self) {
        let cols: Vec<ecu_werkbank::csvlog::Column> = self
            .scope_series
            .iter()
            .filter(|s| s.visible && !s.points.is_empty())
            .map(|s| ecu_werkbank::csvlog::Column { name: s.name.clone(), unit: s.unit.clone(), points: s.points.iter().copied().collect(), soll: s.soll })
            .collect();
        if cols.is_empty() {
            self.status = tr!("Keine sichtbaren Kurven mit Daten.");
            return;
        }
        let Some(dir) = self.vehicle_sub("scope") else {
            self.status = tr!("Kein Ordner für die Datei verfügbar.");
            return;
        };
        let kommentar = match self.active_vehicle.as_deref().and_then(ecu_werkbank::vehicle::load) {
            Some(v) => format!("{} · {}", v.label(), ecu_werkbank::report::now_local()),
            None => ecu_werkbank::report::now_local(),
        };
        let path = dir.join(ecu_werkbank::vehicle::stamped("scope", "mf4"));
        self.status = match ecu_werkbank::ablage::schreiben(&path, ecu_werkbank::mdf::schreiben(&cols, &kommentar, ecu_werkbank::mdf::jetzt_ns())) {
            Ok(()) => tr!("MDF4 gespeichert: {a} ({b} Kurve(n))", a = path.display(), b = cols.len()),
            Err(e) => tr!("MDF4: {e}", e = format!("{e:#}")),
        };
    }

    pub(super) fn scope_pdf(&mut self) {
        let cols: Vec<ecu_werkbank::csvlog::Column> = self
            .scope_series
            .iter()
            .filter(|s| s.visible && !s.points.is_empty())
            .map(|s| ecu_werkbank::csvlog::Column { name: s.name.clone(), unit: s.unit.clone(), points: s.points.iter().copied().collect(), soll: s.soll })
            .collect();
        if cols.is_empty() {
            self.status = tr!("Keine sichtbaren Kurven mit Daten.");
            return;
        }
        let mut meta = vec![(tr!("Datum").to_string(), ecu_werkbank::report::now_local())];
        if let Some(v) = self.active_vehicle.as_deref().and_then(ecu_werkbank::vehicle::load) {
            meta.insert(0, (tr!("Fahrzeug"), v.label()));
            if !v.vin.is_empty() {
                meta.insert(1, ("Fahrgestellnummer".into(), v.vin.clone()));
            }
        }
        meta.push((
            tr!("Quelle"),
            self.scope_file.clone().unwrap_or_else(|| tr!("Live über {a}", a = self.backend().describe())),
        ));
        let Some(dir) = self.vehicle_sub("scope") else {
            self.status = tr!("Kein Ordner für das PDF verfügbar.");
            return;
        };
        let path = dir.join(ecu_werkbank::vehicle::stamped("scope", "pdf"));
        match ecu_werkbank::ablage::schreiben(&path, ecu_werkbank::chart::to_pdf_mit("Messwert-Aufzeichnung", &meta, &cols, &self.scope_ereignisse)) {
            Ok(()) => {
                self.status = tr!("Scope-PDF gespeichert: {a} ({b} Kurve(n))", a = path.display(), b = cols.len());
                self.pdf_last = Some(path);
            }
            Err(e) => self.status = tr!("PDF-Fehler: {e}", e = e),
        }
    }

    /// Automatische Sicherung beim Start und Abholen des Ergebnisses.
    pub(super) fn datensicherung_tick(&mut self, ctx: &egui::Context) {
        if !self.ds_geprueft {
            self.ds_geprueft = true;
            // nicht im Demo-/Foto-Betrieb mit fremdem Datenordner stören
            if self.foto.is_none() {
                let e = ecu_werkbank::datensicherung::laden();
                if e.faellig(ecu_werkbank::report::unix_now()) {
                    self.datensicherung_starten(PathBuf::from(e.ziel.trim()), e.behalten);
                } else if e.ziel_fehlt() && e.faellig_ohne_ziel(ecu_werkbank::report::unix_now()) {
                    self.status = tr!("Datensicherung fällig, aber der Ordner {a} ist nicht erreichbar (USB-Stick einstecken?).", a = e.ziel.trim());
                }
            }
        }
        if let Some(rx) = &self.ds_job {
            match rx.try_recv() {
                Ok(r) => {
                    self.ds_job = None;
                    self.ds = ecu_werkbank::datensicherung::laden();
                    self.status = match r {
                        Ok((p, n)) => tr!("Datensicherung: {a} Dateien gesichert in {b}", a = n, b = p.display()),
                        Err(e) => tr!("Datensicherung fehlgeschlagen: {e}", e = e),
                    };
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
                Err(mpsc::TryRecvError::Disconnected) => self.ds_job = None,
            }
        }
        if let Some(rx) = &self.ds_inhalt_job {
            match rx.try_recv() {
                Ok(r) => {
                    self.ds_inhalt_job = None;
                    match r {
                        Ok(x) => {
                            self.status = tr!("Sicherung gelesen: {a} Fahrzeug(e)", a = x.1.fahrzeuge.len());
                            // Auswahl nur bei einer ANDEREN Sicherung neu vorbelegen — sonst würde
                            // jedes Auffrischen nach einer Einzelübernahme die Checkboxen der
                            // Nutzerin/des Nutzers stillschweigend zurücksetzen. Die Restliste einer
                            // laufenden Sammel-Übernahme gehört dann auch nicht mehr zu dieser Sicherung.
                            if self.ds_auswahl_zip.as_deref() != Some(x.0.as_path()) {
                                self.ds_rest_verwerfen();
                                self.ds_auswahl = x.1.quellen.as_ref().map(|qs| aktuelle_version_vorauswahl(qs).iter().map(|f| f.quelle.id).collect()).unwrap_or_default();
                                self.ds_auswahl_zip = Some(x.0.clone());
                            }
                            self.ds_inhalt = Some(x);
                        }
                        Err(e) => self.sicherung_unlesbar(e),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.ds_inhalt_job = None;
                    self.sicherung_unlesbar(tr!("Auftrag ohne Ergebnis beendet."));
                }
            }
        }
        if let Some(rx) = &self.ds_quelle_job {
            match rx.try_recv() {
                Ok(r) => {
                    self.ds_quelle_job = None;
                    let (gut, text) = match r {
                        Ok(u) => match &u.ersetzt {
                            Some((_, vorher)) => (true, tr!("Quelle „{a}“ ersetzt: {b} Einträge (vorher {c})", a = &u.name, b = u.eintraege, c = vorher)),
                            None => (true, tr!("Quelle „{a}“ übernommen: {b} Einträge", a = &u.name, b = u.eintraege)),
                        },
                        Err(e) => (false, e),
                    };
                    self.sicherung_melden(gut, text);
                    self.reload_labels();
                    self.dbs_zaehler_neu();
                    // Ansicht auffrischen, damit „neu“/„gleich“ stimmt
                    if let Some((zip, _)) = &self.ds_inhalt {
                        self.sicherung_ansehen(zip.clone());
                    }
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(200)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.ds_quelle_job = None;
                    self.sicherung_melden(false, tr!("Übernahme einer Quelle ohne Ergebnis beendet."));
                }
            }
        }
        // Sammel-Übernahme: sobald der letzte Auftrag frei wurde, die nächste ausgewählte Quelle anstoßen
        self.ds_auswahl_weiter();
    }

    /// Ergebnis einer Übernahme oder eines Lesefehlers festhalten. Die Statuszeile
    /// allein reicht nicht: der nächste Schritt („Sicherung wird gelesen …“)
    /// überschreibt sie sofort.
    fn sicherung_melden(&mut self, gut: bool, text: String) {
        self.status = text.clone();
        self.dbs.zip_meldungen.push((gut, text));
    }

    /// Eine Sicherung ließ sich nicht lesen: melden und mit der nächsten aus der
    /// Warteschlange weitermachen (ohne Ansicht gibt es kein „schließen“, das sie weiterschaltet).
    fn sicherung_unlesbar(&mut self, fehler: String) {
        self.ds_rest_verwerfen();
        self.sicherung_melden(false, tr!("Sicherung kann nicht gelesen werden: {e}", e = fehler));
        self.zip_warteschlange_weiter();
    }

    /// Nächste ZIP aus „Datei importieren…“ anzeigen, falls noch eine wartet.
    fn zip_warteschlange_weiter(&mut self) {
        if !self.dbs.zip_warteschlange.is_empty() {
            let naechste = self.dbs.zip_warteschlange.remove(0);
            self.sicherung_ansehen(naechste);
        }
    }

    /// Restliste einer abgebrochenen Sammel-Übernahme leeren — nicht ohne Hinweis.
    fn ds_rest_verwerfen(&mut self) {
        let offen = self.ds_auswahl_rest.len();
        if offen > 0 {
            self.ds_auswahl_rest.clear();
            self.sicherung_melden(false, tr!("Sammel-Übernahme abgebrochen: {a} ausgewählte Quelle(n) nicht übernommen.", a = offen));
        }
    }

    /// Lesestand, Meldungen und Inhalt der geöffneten Sicherung — für jeden Reiter, der sie zeigt.
    pub(super) fn ui_sicherung_ansicht(&mut self, ui: &mut egui::Ui) {
        if self.ds_inhalt_job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr!("Sicherung wird gelesen …"));
            });
        }
        if self.ds_quelle_job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr!("Quelle wird übernommen …"));
            });
        }
        if !self.dbs.zip_meldungen.is_empty() {
            let gut = self.dbs.zip_meldungen.iter().filter(|(g, _)| *g).count();
            let mut ausblenden = false;
            ui.horizontal_wrapped(|ui| {
                ui.strong(tr!("Ergebnis: {a} erledigt, {b} fehlgeschlagen", a = gut, b = self.dbs.zip_meldungen.len() - gut));
                ausblenden = ui.small_button(tr!("Meldungen ausblenden")).clicked();
            });
            for (gut, text) in &self.dbs.zip_meldungen {
                let (zeichen, stufe) = if *gut { ("✓", Stufe::Gut) } else { ("✗", Stufe::Warnung) };
                ui.colored_label(stufe_color(stufe), format!("{zeichen} {text}"));
            }
            if ausblenden {
                self.dbs.zip_meldungen.clear();
            }
        }
        self.ui_sicherung_inhalt(ui);
    }

    /// Nächste noch offene Quelle aus `ds_auswahl_rest` anstoßen, sobald `ds_quelle_job` frei ist
    /// (sonst würde „Ausgewählte übernehmen“ nach der ersten Quelle stehen bleiben). Prüft dabei
    /// über `naechste_batch_quelle`, dass die Restliste noch zur aktuell offenen Sicherung gehört
    /// (sonst könnte nach „schließen“ + nächster Sicherung aus der Warteschlange eine Quellen-`id`
    /// der VORHERIGEN Sicherung zufällig auf eine andere Quelle der NEUEN Sicherung treffen).
    fn ds_auswahl_weiter(&mut self) {
        if self.ds_quelle_job.is_some() || self.ds_inhalt_job.is_some() {
            return;
        }
        let zip_pfad = self.ds_inhalt.as_ref().map(|(zip, _)| zip.clone());
        let gefunden = {
            let aktuelles_zip = self.ds_inhalt.as_ref().map(|(zip, _)| zip.as_path());
            let quellen = self.ds_inhalt.as_ref().and_then(|(_, inh)| inh.quellen.as_deref());
            naechste_batch_quelle(&mut self.ds_auswahl_rest, aktuelles_zip, self.ds_auswahl_zip.as_deref(), quellen)
        };
        let (Some((id, ersetzen)), Some(zip)) = (gefunden, zip_pfad) else { return };
        self.sicherung_quelle_uebernehmen(zip, id, ersetzen);
    }

    /// Eine Diagnosequelle aus einer Sicherung im Hintergrund übernehmen.
    pub(super) fn sicherung_quelle_uebernehmen(&mut self, zip: PathBuf, id: i64, ersetzen: bool) {
        if self.ds_quelle_job.is_some() {
            return;
        }
        let name = self.ds_inhalt.as_ref().and_then(|(_, inh)| inh.quellen.as_ref()?.iter().find(|f| f.quelle.id == id)).map(|f| f.quelle.name.clone()).unwrap_or_else(|| id.to_string());
        let (tx, rx) = mpsc::channel();
        crate::hintergrund::faden(move || {
            let r = ecu_werkbank::datensicherung::quelle_zurueckspielen(&zip, id, ersetzen);
            let _ = tx.send(r.map_err(|e| tr!("Quelle „{a}“ nicht übernommen: {e}", a = name, e = format!("{e:#}"))));
        });
        self.ds_quelle_job = Some(rx);
        self.status = tr!("Quelle wird übernommen …");
    }

    /// Inhalt einer Sicherung im Hintergrund lesen (nur Dateien, kein Adapter).
    pub(super) fn sicherung_ansehen(&mut self, zip: PathBuf) {
        if self.ds_inhalt_job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        crate::hintergrund::faden(move || {
            let name = zip.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let r = ecu_werkbank::datensicherung::inhalt(&zip).map(|i| (zip, i)).map_err(|e| format!("{name}: {e:#}"));
            let _ = tx.send(r);
        });
        self.ds_inhalt_job = Some(rx);
        self.ds_inhalt = None;
        self.status = tr!("Sicherung wird gelesen …");
    }

    /// Gelesenen Sicherungsinhalt anzeigen, mit Knöpfen je Fahrzeug.
    fn ui_sicherung_inhalt(&mut self, ui: &mut egui::Ui) {
        use ecu_werkbank::datensicherung as ds;
        let Some((zip, inh)) = &self.ds_inhalt else { return };
        let zip = zip.clone();
        let mut schliessen = false;
        let mut aktion: Option<(String, ds::FahrzeugZiel)> = None;
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong(tr!("Inhalt von {a}", a = zip.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
            if ui.small_button(tr!("✖ schließen")).clicked() {
                schliessen = true;
            }
        });
        if inh.fahrzeuge.is_empty() {
            ui.weak(tr!("Keine Fahrzeuge in dieser Sicherung."));
        }
        for f in &inh.fahrzeuge {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(&f.bezeichnung).strong());
                ui.weak(format!("({}, {})", f.schluessel, tr!("{a} Datei(en)", a = f.dateien)));
            });
            ui.indent(("ds_fz", &f.schluessel), |ui| {
                let farbe = if f.anders.is_empty() { stufe_color(Stufe::Gut) } else { stufe_color(Stufe::Hinweis) };
                ui.colored_label(farbe, f.zustand());
                for a in f.anders.iter().take(5) {
                    ui.weak(tr!("anders: {a}", a = a));
                }
                if f.anders.len() > 5 {
                    ui.weak(tr!("… und {a} weitere", a = f.anders.len() - 5));
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(f.neu > 0, egui::Button::new(tr!("↩ nur dieses einspielen")))
                        .on_hover_text(tr!("Holt die fehlenden Dateien dieses Fahrzeugs zurück. Vorhandene Dateien bleiben unverändert."))
                        .clicked()
                    {
                        aktion = Some((f.schluessel.clone(), ds::FahrzeugZiel::Hier { ueberschreiben: false }));
                    }
                    if ui
                        .button(tr!("📂 in eigenen Ordner …"))
                        .on_hover_text(tr!("Legt die Dateien dieses Fahrzeugs lesbar in einem Ordner deiner Wahl ab — zum Ansehen oder Vergleichen, ohne die Daten hier anzufassen."))
                        .clicked()
                    {
                        if let Some(o) = rfd::FileDialog::new().set_title(tr!("Ordner für das Fahrzeug")).pick_folder() {
                            aktion = Some((f.schluessel.clone(), ds::FahrzeugZiel::Ordner(o)));
                        }
                    }
                });
            });
        }
        let mut quelle: Option<(i64, bool)> = None;
        let mut sammel_uebernehmen = false;
        if let Some(qs) = inh.quellen.as_ref().filter(|q| !q.is_empty()) {
            use ecu_werkbank::db::umzug::QuellStand;
            let laeuft = self.ds_quelle_job.is_some();
            let anzahl_ausgewaehlt =
                qs.iter().filter(|f| self.ds_auswahl.contains(&f.quelle.id) && matches!(f.stand, QuellStand::Neu | QuellStand::Konflikt(_))).count();
            egui::CollapsingHeader::new(tr!("Diagnosequellen ({a})", a = qs.len())).id_source("ds_inhalt_quellen").default_open(true).show(ui, |ui| {
                ui.weak(tr!(
                    "Für den Umzug auf einen neuen Rechner: nur die angehakten/gewählten Quellen werden aus der Datenbank-Kopie übernommen, mit Herkunft, Lizenz und „nur lokal“. Fahrzeuge und andere Quellen bleiben unberührt; die Weitergaberegeln gelten weiter."
                ));
                for f in qs {
                    ui.horizontal_wrapped(|ui| {
                        if !matches!(f.stand, QuellStand::Gleich(_)) {
                            let mut angehakt = self.ds_auswahl.contains(&f.quelle.id);
                            if ui.checkbox(&mut angehakt, "").on_hover_text(tr!("Für „Ausgewählte übernehmen“ vormerken")).changed() {
                                if angehakt {
                                    self.ds_auswahl.insert(f.quelle.id);
                                } else {
                                    self.ds_auswahl.remove(&f.quelle.id);
                                }
                            }
                        }
                        ui.label(f.text());
                        let farbe = match f.stand {
                            QuellStand::Konflikt(_) => stufe_color(Stufe::Hinweis),
                            _ => stufe_color(Stufe::Gut),
                        };
                        ui.colored_label(farbe, f.zustand());
                        match &f.stand {
                            QuellStand::Neu => {
                                if ui.add_enabled(!laeuft, egui::Button::new(tr!("↩ übernehmen"))).clicked() {
                                    quelle = Some((f.quelle.id, false));
                                }
                            }
                            QuellStand::Konflikt(h) => {
                                if ui
                                    .add_enabled(!laeuft, egui::Button::new(tr!("⇄ ersetzen")))
                                    .on_hover_text(tr!("Ersetzt „{a}“ hier ({b} Einträge) durch die Fassung aus der Sicherung. Die Nummer der Quelle bleibt.", a = &h.name, b = h.zeilen))
                                    .clicked()
                                {
                                    quelle = Some((f.quelle.id, true));
                                }
                            }
                            QuellStand::Gleich(_) => {}
                        }
                    });
                }
                ui.add_space(4.0);
                if ui
                    .add_enabled(!laeuft && anzahl_ausgewaehlt > 0, egui::Button::new(tr!("⇓ Ausgewählte übernehmen ({a})", a = anzahl_ausgewaehlt)))
                    .on_hover_text(tr!("Übernimmt die angehakten Quellen nacheinander im Hintergrund."))
                    .clicked()
                {
                    sammel_uebernehmen = true;
                }
            });
        }
        if sammel_uebernehmen {
            use ecu_werkbank::db::umzug::QuellStand;
            if let Some(qs) = inh.quellen.as_ref() {
                let mut ziel: Vec<(i64, bool)> = qs
                    .iter()
                    .filter(|f| self.ds_auswahl.contains(&f.quelle.id))
                    .filter_map(|f| match f.stand {
                        QuellStand::Neu => Some((f.quelle.id, false)),
                        QuellStand::Konflikt(_) => Some((f.quelle.id, true)),
                        QuellStand::Gleich(_) => None,
                    })
                    .collect();
                if !ziel.is_empty() {
                    // erste Quelle sofort anstoßen, den Rest in umgekehrter Reihenfolge merken (für `Vec::pop`)
                    let (erste_id, erste_ersetzen) = ziel.remove(0);
                    self.ds_auswahl_rest = ziel.into_iter().map(|(id, _)| id).rev().collect();
                    quelle = Some((erste_id, erste_ersetzen));
                }
            }
        }
        egui::CollapsingHeader::new(tr!("Übrige Daten")).id_source("ds_inhalt_rest").show(ui, |ui| {
            for z in inh.zeilen_rest() {
                ui.label(z);
            }
        });
        if let Some((schluessel, ziel)) = aktion {
            self.status = match ds::fahrzeug_zurueckspielen(&zip, &schluessel, &ziel) {
                Ok((n, u)) => match &ziel {
                    ds::FahrzeugZiel::Ordner(o) => tr!("{a} Datei(en) von {b} abgelegt in {c}", a = n, b = schluessel, c = o.display()),
                    ds::FahrzeugZiel::Hier { .. } => tr!("{a} Datei(en) von {b} eingespielt, {c} vorhandene unverändert", a = n, b = schluessel, c = u),
                },
                Err(e) => format!("{e:#}"),
            };
            if matches!(ziel, ds::FahrzeugZiel::Hier { .. }) {
                // Ansicht auffrischen, damit „neu“/„gleich“ stimmt
                self.sicherung_ansehen(zip.clone());
            }
        }
        if let Some((id, ersetzen)) = quelle {
            self.sicherung_quelle_uebernehmen(zip.clone(), id, ersetzen);
        }
        if schliessen {
            self.ds_rest_verwerfen();
            self.ds_inhalt = None;
            // ZIP-Warteschlange aus „Datei importieren…“: nächste Sicherung gleich anzeigen
            self.zip_warteschlange_weiter();
        }
    }

    pub(super) fn datensicherung_starten(&mut self, ziel: PathBuf, behalten: usize) {
        if self.ds_job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        crate::hintergrund::faden(move || {
            let _ = tx.send(ecu_werkbank::datensicherung::sichern(&ziel, behalten).map_err(|e| format!("{e:#}")));
        });
        self.ds_job = Some(rx);
        self.status = tr!("Datensicherung läuft …");
    }

    /// Einstellungen und Knöpfe der Datensicherung.
    pub(super) fn ui_datensicherung(&mut self, ui: &mut egui::Ui) {
        use ecu_werkbank::datensicherung as ds;
        egui::CollapsingHeader::new(tr!("💾 Datensicherung (alle Fahrzeuge)")).id_source("datensicherung").default_open(self.ds_inhalt_job.is_some() || self.ds_inhalt.is_some() || !self.dbs.zip_meldungen.is_empty()).show(ui, |ui| {
            ui.label(tr!("Sichert den ganzen Datenordner (Fahrzeuge, Scans, Sicherungen, eigene Texte) und deine eigenen Labels als ZIP in einen Ordner deiner Wahl — am besten USB-Stick oder Cloud-Ordner. Beim Start sichert ecu-werkbank von selbst, wenn es wieder Zeit ist und der Ordner erreichbar ist."));
            ui.horizontal_wrapped(|ui| {
                ui.label(tr!("Ordner:"));
                ui.add(egui::TextEdit::singleline(&mut self.ds.ziel).desired_width(320.0).hint_text(tr!("z. B. /media/…/USB-Stick/ecu-werkbank")));
                if ui.button(tr!("📂 wählen …")).clicked() {
                    if let Some(p) = rfd::FileDialog::new().set_title(tr!("Ordner für die Datensicherung")).pick_folder() {
                        self.ds.ziel = p.display().to_string();
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(tr!("alle"));
                ui.add(egui::DragValue::new(&mut self.ds.tage).range(1..=90));
                ui.label(tr!("Tage, die neuesten"));
                ui.add(egui::DragValue::new(&mut self.ds.behalten).range(1..=50));
                ui.label(tr!("Sicherungen behalten"));
            });
            ui.horizontal_wrapped(|ui| {
                let gespeichert = ds::laden();
                let geaendert = gespeichert.ziel.trim() != self.ds.ziel.trim() || gespeichert.tage != self.ds.tage || gespeichert.behalten != self.ds.behalten;
                if ui.add_enabled(geaendert, egui::Button::new(tr!("✔ Einstellung speichern"))).clicked() {
                    let e = ds::Einstellung { ziel: self.ds.ziel.trim().to_string(), zuletzt: gespeichert.zuletzt, ..self.ds.clone() };
                    self.status = match ds::speichern(&e) {
                        Ok(()) if e.ziel.is_empty() => tr!("Automatische Datensicherung ausgeschaltet."),
                        Ok(()) => tr!("Datensicherung eingerichtet: alle {a} Tage nach {b}", a = e.tage, b = e.ziel),
                        Err(e) => format!("{e:#}"),
                    };
                }
                let ziel = PathBuf::from(self.ds.ziel.trim());
                let busy = self.ds_job.is_some();
                if ui.add_enabled(!busy && !self.ds.ziel.trim().is_empty(), egui::Button::new(tr!("💾 Jetzt sichern"))).clicked() {
                    let behalten = self.ds.behalten;
                    self.datensicherung_starten(ziel.clone(), behalten);
                }
                if busy {
                    ui.spinner();
                }
                let liest = self.ds_inhalt_job.is_some();
                if ui
                    .add_enabled(!liest, egui::Button::new(tr!("🔍 Sicherung ansehen …")))
                    .on_hover_text(tr!("Zeigt, was in einer Sicherung steckt und was davon hier schon vorhanden ist — einzelne Fahrzeuge lassen sich gezielt einspielen."))
                    .clicked()
                {
                    let mut dlg = rfd::FileDialog::new().add_filter("ZIP", &["zip"]).set_title(tr!("Datensicherung wählen"));
                    if ziel.is_dir() {
                        dlg = dlg.set_directory(&ziel);
                    }
                    if let Some(z) = dlg.pick_file() {
                        self.dbs.zip_meldungen.clear();
                        self.sicherung_ansehen(z);
                    }
                }
                if liest {
                    ui.spinner();
                }
                if ui.button(tr!("↩ Sicherung einspielen …")).on_hover_text(tr!("Holt fehlende Dateien aus einer Sicherung zurück (z. B. nach Neuinstallation). Vorhandene Dateien bleiben unverändert.")).clicked() {
                    let mut dlg = rfd::FileDialog::new().add_filter("ZIP", &["zip"]).set_title(tr!("Datensicherung wählen"));
                    if ziel.is_dir() {
                        dlg = dlg.set_directory(&ziel);
                    }
                    if let Some(z) = dlg.pick_file() {
                        self.status = match ds::zurueckspielen(&z, false) {
                            Ok(e) => {
                                self.reload_labels();
                                e.text()
                            }
                            Err(e) => format!("{e:#}"),
                        };
                    }
                }
            });
            let g = ds::laden();
            if g.zuletzt > 0 {
                let tage = ecu_werkbank::report::unix_now().saturating_sub(g.zuletzt) / 86_400;
                ui.weak(match tage {
                    0 => tr!("Letzte Sicherung: heute"),
                    1 => tr!("Letzte Sicherung: gestern"),
                    t => tr!("Letzte Sicherung: vor {a} Tagen", a = t),
                });
            } else if !g.ziel.is_empty() {
                ui.weak(tr!("Noch keine Sicherung gemacht."));
            }
            if g.ziel_fehlt() {
                ui.colored_label(stufe_color(Stufe::Hinweis), tr!("Ordner gerade nicht erreichbar — USB-Stick eingesteckt?"));
            }
            self.ui_sicherung_ansicht(ui);
        });
    }

    /// Firmenkopf (Werkstatt) mit Logo — steht oben auf jeder Seite aller PDF-Berichte.
    fn ui_firmenkopf(&mut self, ui: &mut egui::Ui) {
        let f = self.firmenkopf.get_or_insert_with(ecu_werkbank::firmenkopf::laden);
        let titel = if f.ist_leer() { tr!("🏢 Firmenkopf für Berichte (Werkstatt)") } else { tr!("🏢 Firmenkopf: {a}", a = f.name) };
        let mut speichern = false;
        let mut meldung = None;
        egui::CollapsingHeader::new(titel).id_source("firmenkopf").show(ui, |ui| {
            ui.weak(tr!("Steht oben auf jeder Seite aller PDF-Berichte — auf Seite 1 rechts im Titelbalken, mit Logo. Alles leer lassen = kein Firmenkopf."));
            egui::Grid::new("firmenkopf_grid").num_columns(2).show(ui, |ui| {
                for (name, feld) in [(trn!("Name"), &mut f.name), (trn!("Anschrift"), &mut f.adresse), (trn!("Telefon"), &mut f.telefon), (trn!("E-Mail"), &mut f.email), (trn!("Zusatz"), &mut f.zusatz)] {
                    ui.label(ecu_werkbank::i18n::t(name));
                    ui.add(egui::TextEdit::singleline(feld).desired_width(320.0));
                    ui.end_row();
                }
                ui.label(tr!("Logo"));
                ui.horizontal_wrapped(|ui| {
                    match f.logo_bild() {
                        Some(b) => {
                            ui.label(tr!("{a} × {b} Pixel", a = b.breite, b = b.hoehe));
                        }
                        None if !f.logo.is_empty() => {
                            ui.colored_label(stufe_color(Stufe::Warnung), tr!("Logo nicht lesbar"));
                        }
                        None => {
                            ui.weak(tr!("kein Logo"));
                        }
                    }
                    if ui.button(tr!("🖼 Logo wählen…")).on_hover_text(tr!("PNG oder JPG, am besten quer und mit wenig Rand. Große PNG werden automatisch verkleinert; durchsichtiger Hintergrund bleibt durchsichtig.")).clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter(tr!("Bild"), &["png", "jpg", "jpeg"]).pick_file() {
                            meldung = Some(match std::fs::read(&p).map_err(anyhow::Error::from).and_then(|roh| f.logo_setzen(&roh)) {
                                Ok(b) => tr!("Logo übernommen ({a} × {b} Pixel) — mit „Speichern“ festhalten.", a = b.breite, b = b.hoehe),
                                Err(e) => tr!("Logo: {e}", e = format!("{e:#}")),
                            });
                        }
                    }
                    if !f.logo.is_empty() && ui.button(tr!("✖ Logo entfernen")).clicked() {
                        f.logo.clear();
                    }
                });
                ui.end_row();
                ui.label(tr!("Hausfarbe"));
                ui.horizontal_wrapped(|ui| {
                    use ecu_werkbank::pdf;
                    let c = pdf::farbe_lesen(&f.farbe).unwrap_or(pdf::STANDARD_AKZENT);
                    let mut rgb = [c.0, c.1, c.2];
                    if ui.color_edit_button_rgb(&mut rgb).on_hover_text(tr!("Farbe des Titelbalkens und der Überschriften in allen PDF-Berichten")).changed() {
                        f.farbe = pdf::farbe_text((rgb[0], rgb[1], rgb[2]));
                    }
                    // kleine Vorschau: Balken mit Schrift in den abgeleiteten Farben
                    let fb = pdf::Farben::aus(c);
                    let farbe = |x: pdf::Rgb| egui::Color32::from_rgb((x.0 * 255.0) as u8, (x.1 * 255.0) as u8, (x.2 * 255.0) as u8);
                    egui::Frame::none().fill(farbe(fb.akzent)).inner_margin(egui::Margin::symmetric(8.0, 3.0)).show(ui, |ui| {
                        ui.label(egui::RichText::new(tr!("Fehlerspeicher-Protokoll")).strong().color(farbe(fb.balken_text)));
                    });
                    ui.label(egui::RichText::new(tr!("Überschrift")).strong().color(farbe(fb.ueberschrift)));
                    ui.monospace(if f.farbe.is_empty() { tr!("Standard") } else { f.farbe.clone() });
                    if !f.logo.is_empty() && ui.small_button(tr!("🎨 aus dem Logo")).on_hover_text(tr!("Die kräftigste Farbe des Logos als Hausfarbe nehmen (nur PNG)")).clicked() {
                        match f.logo_farbe() {
                            Some(c) => f.farbe = pdf::farbe_text(c),
                            None => meldung = Some(tr!("Im Logo keine kräftige Farbe gefunden (oder kein PNG).")),
                        }
                    }
                    if !f.farbe.is_empty() && ui.small_button(tr!("↺ Standard")).on_hover_text(tr!("Zurück zum Standardblau")).clicked() {
                        f.farbe.clear();
                    }
                });
                ui.end_row();
                ui.label(tr!("Werkstattcode"));
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut f.werkstattcode).hint_text("12345/123/12345").desired_width(140.0));
                    let w = f.werkstattcode.trim();
                    if w.is_empty() {
                        ui.weak(tr!("nötig zum Codieren und Anpassen (Betriebsnummer/Importeur/Gerätenummer)"));
                    } else if ecu_werkbank::kwp::werkstattcode_aus(w).is_some() {
                        ui.weak(tr!("✓ wird beim Schreiben mitgeschickt (nicht im Bericht)"));
                    } else {
                        ui.colored_label(stufe_color(Stufe::Warnung), tr!("ungültig — Schreibweise 12345/123/12345"));
                    }
                });
                ui.end_row();
            });
            let z = f.zeilen();
            if !z.is_empty() {
                ui.weak(tr!("Vorschau: {a}", a = z.join("  ·  ")));
            }
            speichern = ui.button(tr!("💾 Speichern")).clicked();
        });
        if let Some(m) = meldung {
            self.status = m;
        }
        if speichern {
            let f = self.firmenkopf.clone().unwrap_or_default();
            let w = f.werkstattcode.trim();
            self.status = if !w.is_empty() && ecu_werkbank::kwp::werkstattcode_aus(w).is_none() {
                tr!("Werkstattcode „{a}“ ungültig — Schreibweise Betriebsnummer/Importeur/Gerätenummer, z. B. 12345/123/12345.", a = w)
            } else { match ecu_werkbank::firmenkopf::speichern(&f) {
                Ok(()) if f.ist_leer() && !w.is_empty() => tr!("Werkstattcode gespeichert."),
                Ok(()) if f.ist_leer() => tr!("Firmenkopf entfernt."),
                Ok(()) => tr!("Firmenkopf gespeichert — erscheint oben in allen neuen Berichten."),
                Err(e) => tr!("Firmenkopf: {e}", e = format!("{e:#}")),
            } };
        }
    }

    pub(super) fn ui_fahrzeuge(&mut self, ui: &mut egui::Ui) {
        use ecu_werkbank::vehicle;
        ui.heading(tr!("Fahrzeuge"));
        ui.label(tr!("Je Fahrzeug ein Ordner (nach Fahrgestellnummer) mit allen Berichten, Scans, Sicherungen und Aufzeichnungen. Das Kennzeichen dient zum leichteren Finden."));
        ui.weak(tr!("Allgemeine Datensicherungen: unter „⚙ Konfiguration“."));
        self.ui_update_einstellungen(ui);
        self.ui_firmenkopf(ui);
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([120.0, 20.0], egui::TextEdit::singleline(&mut self.veh_new_plate).hint_text(tr!("Kennzeichen")));
            ui.add_sized([170.0, 20.0], egui::TextEdit::singleline(&mut self.veh_new_vin).hint_text(tr!("Fahrgestellnr. (optional)")));
            ui.add_sized([180.0, 20.0], egui::TextEdit::singleline(&mut self.veh_new_name).hint_text(tr!("Bezeichnung, z. B. Golf 6")));
            if ui.button(tr!("+ Fahrzeug anlegen")).clicked() {
                match vehicle::create(&self.veh_new_plate, &self.veh_new_vin, &self.veh_new_name) {
                    Ok(v) => {
                        self.status = tr!("Angelegt: {a} ({b})", a = v.label(), b = v.dir().display());
                        self.veh_new_plate.clear();
                        self.veh_new_vin.clear();
                        self.veh_new_name.clear();
                        self.veh_sel = Some(v.key.clone());
                        self.veh_edit = v.clone();
                        self.set_active_vehicle(Some(v.key));
                    }
                    Err(e) => self.status = format!("{e:#}"),
                }
            }
        });
        ui.separator();
        let list = vehicle::list();
        if list.is_empty() {
            ui.weak(tr!("Noch keine Fahrzeuge. Oben anlegen — oder einfach scannen: mit lesbarer Fahrgestellnummer entsteht das Fahrzeug automatisch."));
            return;
        }
        // Breites Fenster: Liste links, Details rechts. Schmal: untereinander.
        if ui.available_width() >= 720.0 {
            let h = ui.available_height();
            let lw = (ui.available_width() * 0.28).clamp(170.0, 280.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(egui::vec2(lw, h), egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    ui.set_width(lw);
                    egui::ScrollArea::vertical().id_source("vehlist").show(ui, |ui| self.fz_liste(ui, &list));
                });
                ui.separator();
                ui.vertical(|ui| {
                    egui::ScrollArea::vertical().id_source("vehdetail").show(ui, |ui| self.fz_details(ui, &list));
                });
            });
        } else {
            egui::ScrollArea::vertical().id_source("vehlist").max_height(110.0).show(ui, |ui| self.fz_liste(ui, &list));
            ui.separator();
            self.fz_details(ui, &list);
        }
    }

    /// Fahrzeugliste (links bzw. oben).
    pub(super) fn fz_liste(&mut self, ui: &mut egui::Ui, list: &[ecu_werkbank::vehicle::Vehicle]) {
        for v in list {
            let sel = self.veh_sel.as_deref() == Some(v.key.as_str());
            let active = self.active_vehicle.as_deref() == Some(v.key.as_str());
            let text = format!("{}{}", if active { "▶ " } else { "" }, v.label());
            if ui.selectable_label(sel, text).clicked() {
                self.veh_sel = Some(v.key.clone());
                self.veh_edit = v.clone();
            }
        }
    }

    /// Daten, km-Stand, Wartung und Teile des gewählten Fahrzeugs.
    /// Tankbuch: Liste, Verbrauch und Eingabezeile.
    pub(super) fn fz_tankbuch(&mut self, ui: &mut egui::Ui, key: &str) {
        use ecu_werkbank::kosten::{euro, komma, zahl_lesen};
        use ecu_werkbank::vehicle;
        let Some(v) = vehicle::load(key) else { return };
        ui.add_space(6.0);
        ui.strong(tr!("Tankbuch"));
        let vb = ecu_werkbank::kosten::verbrauch(&v.tankbuch);
        if v.tankbuch.is_empty() {
            ui.weak(tr!("Noch keine Tankfüllung. Mit „voll“ getankt lässt sich der Verbrauch berechnen (ab der zweiten vollen Füllung)."));
        } else {
            let mut zeile = Vec::new();
            if let Some(s) = vb.schnitt {
                zeile.push(tr!("Verbrauch im Schnitt: {a} l/100 km", a = komma(s, 1)));
            }
            if let Some(a) = vb.abschnitte.last() {
                zeile.push(tr!("zuletzt {a} l/100 km", a = komma(a.l_100km, 1)));
            }
            if let Some(p) = vb.euro_pro_liter {
                zeile.push(tr!("im Schnitt {a} €/l", a = komma(p, 3)));
            }
            if !zeile.is_empty() {
                ui.label(zeile.join("  ·  "));
            }
            let mut del: Option<usize> = None;
            egui::CollapsingHeader::new(tr!("{a} Tankfüllungen", a = v.tankbuch.len())).id_source(("tankliste", key)).show(ui, |ui| {
                egui::Grid::new("tankbuch").striped(true).spacing([8.0, 2.0]).show(ui, |ui| {
                    for h in [tr!("Datum"), tr!("km"), tr!("Liter"), tr!("Preis"), tr!("€/l"), tr!("l/100 km"), tr!("Notiz")] {
                        ui.weak(h);
                    }
                    ui.end_row();
                    for (i, t) in v.tankbuch.iter().enumerate() {
                        ui.label(&t.datum);
                        ui.label(ecu_werkbank::report::group_thousands(t.km));
                        ui.label(if t.voll { komma(t.liter, 2) } else { tr!("{a} (teil)", a = komma(t.liter, 2)) });
                        ui.label(t.preis.map(euro).unwrap_or_default());
                        ui.label(t.preis.filter(|_| t.liter > 0.0).map(|p| komma(p / t.liter, 3)).unwrap_or_default());
                        ui.label(vb.abschnitte.iter().find(|a| a.km == t.km).map(|a| komma(a.l_100km, 1)).unwrap_or_default());
                        ui.label(&t.notiz);
                        if ui.small_button("🗑").on_hover_text(tr!("Eintrag löschen")).clicked() {
                            del = Some(i);
                        }
                        ui.end_row();
                    }
                });
            });
            if let Some(i) = del {
                let mut v = v.clone();
                v.tankbuch.remove(i);
                if vehicle::save(&v).is_ok() {
                    self.status = tr!("Tankfüllung gelöscht.");
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([80.0, 20.0], egui::TextEdit::singleline(&mut self.tk_km).hint_text(v.km.map(|k| k.to_string()).unwrap_or_else(|| tr!("km"))))
                .on_hover_text(tr!("km-Stand beim Tanken (Pflicht)"));
            ui.add_sized([60.0, 20.0], egui::TextEdit::singleline(&mut self.tk_liter).hint_text(tr!("Liter")));
            ui.add_sized([70.0, 20.0], egui::TextEdit::singleline(&mut self.tk_preis).hint_text(tr!("Preis €"))).on_hover_text(tr!("Bezahlt gesamt, optional"));
            ui.add_sized([80.0, 20.0], egui::TextEdit::singleline(&mut self.tk_datum).hint_text(vehicle::today())).on_hover_text(tr!("TT.MM.JJJJ, leer = heute"));
            ui.checkbox(&mut self.tk_voll, tr!("voll")).on_hover_text(tr!("Bis zum Abschalten der Zapfpistole getankt — nur dann lässt sich der Verbrauch berechnen"));
            ui.add_sized([120.0, 20.0], egui::TextEdit::singleline(&mut self.tk_notiz).hint_text(tr!("Notiz")));
            let km = self.tk_km.trim().replace('.', "").parse::<u32>().ok();
            let liter = zahl_lesen(&self.tk_liter).filter(|&l| l > 0.0);
            if ui.add_enabled(km.is_some() && liter.is_some(), egui::Button::new(tr!("+ tanken"))).on_hover_text(tr!("km-Stand und Liter angeben")).clicked() {
                let preis_text = self.tk_preis.trim().to_string();
                let preis = zahl_lesen(&preis_text);
                let datum = self.tk_datum.trim().to_string();
                if !preis_text.is_empty() && preis.is_none() {
                    self.status = tr!("Preis bitte als Zahl eingeben, z. B. 45,90");
                } else if !datum.is_empty() && vehicle::days_of(&datum).is_none() {
                    self.status = tr!("Datum bitte als TT.MM.JJJJ eingeben.");
                } else if let (Some(km), Some(liter)) = (km, liter) {
                    let mut v = v.clone();
                    v.tanken_eintragen(vehicle::Tankung { datum, km, liter, preis, voll: self.tk_voll, notiz: self.tk_notiz.clone() });
                    match vehicle::save(&v) {
                        Ok(()) => {
                            let vb = ecu_werkbank::kosten::verbrauch(&v.tankbuch);
                            self.status = match vb.abschnitte.iter().find(|a| a.km == km) {
                                Some(a) => tr!("Getankt: {a} l — {b} l/100 km seit der letzten vollen Füllung.", a = komma(liter, 2), b = komma(a.l_100km, 1)),
                                None => tr!("Getankt: {a} l", a = komma(liter, 2)),
                            };
                            self.veh_edit.km = v.km;
                            self.veh_edit.km_datum = v.km_datum.clone();
                            for f in [&mut self.tk_km, &mut self.tk_liter, &mut self.tk_preis, &mut self.tk_datum, &mut self.tk_notiz] {
                                f.clear();
                            }
                            self.tk_voll = true;
                        }
                        Err(e) => self.status = format!("{e:#}"),
                    }
                }
            }
        });
    }

    /// Kostenübersicht aus Teilen (mit Preis) und Tankbuch.
    pub(super) fn fz_kosten(&mut self, ui: &mut egui::Ui, key: &str) {
        use ecu_werkbank::kosten::{euro, komma};
        let Some(v) = ecu_werkbank::vehicle::load(key) else { return };
        let k = ecu_werkbank::kosten::kosten(&v, &ecu_werkbank::vehicle::today());
        ui.add_space(6.0);
        ui.strong(tr!("Kosten"));
        if k.gesamt <= 0.0 {
            ui.weak(tr!("Noch keine Preise eingetragen — bei Teilen und Tankfüllungen den Preis angeben."));
            return;
        }
        ui.label(tr!("Seit {a}: {b} gesamt (Teile {c}, Tanken {d})", a = &k.von, b = euro(k.gesamt), c = euro(k.teile), d = euro(k.tanken)));
        let mut z = Vec::new();
        if let Some(m) = k.je_monat {
            z.push(tr!("{a} pro Monat", a = euro(m)));
        }
        if let Some(t) = k.je_1000km {
            z.push(tr!("{a} pro 1000 km", a = euro(t)));
        }
        if let Some(s) = k.strecke_km {
            z.push(tr!("{a} km gefahren", a = ecu_werkbank::report::group_thousands(s)));
        }
        if !z.is_empty() {
            ui.label(z.join("  ·  "));
        }
        if k.jahre.len() > 1 || k.jahre.values().any(|j| j.liter > 0.0) {
            egui::Grid::new("kostenjahre").striped(true).spacing([14.0, 2.0]).show(ui, |ui| {
                for h in [tr!("Jahr"), tr!("Teile"), tr!("Tanken"), tr!("Liter"), tr!("gesamt")] {
                    ui.weak(h);
                }
                ui.end_row();
                for (j, w) in k.jahre.iter().rev() {
                    ui.label(j.to_string());
                    ui.label(euro(w.teile));
                    ui.label(euro(w.tanken));
                    ui.label(komma(w.liter, 0));
                    ui.strong(euro(w.teile + w.tanken));
                    ui.end_row();
                }
            });
        }
    }

    /// Wartungstermine als .ics in den Fahrzeugordner schreiben und öffnen.
    pub(super) fn kalender_export(&mut self, key: &str) {
        let Some(v) = ecu_werkbank::vehicle::load(key) else { return };
        let t = ecu_werkbank::kalender::termine(&v, &ecu_werkbank::vehicle::today());
        if t.is_empty() {
            self.status = tr!("Keine Termine: Beim Wartungsplan erst die letzte Durchführung eintragen.");
            return;
        }
        let pfad = v.sub("berichte").unwrap_or_else(|_| v.dir()).join("wartung.ics");
        match ecu_werkbank::ablage::schreiben(&pfad, ecu_werkbank::kalender::ics(&v, &t)) {
            Ok(()) => {
                self.status = tr!("{a} Termine gespeichert: {b} — Datei aufs Handy schicken oder im Kalender importieren.", a = t.len(), b = pfad.display());
                if let Some(ordner) = pfad.parent() {
                    open_path(ordner, &mut self.status);
                }
            }
            Err(e) => self.status = format!("{e:#}"),
        }
    }

    pub(super) fn fz_details(&mut self, ui: &mut egui::Ui, list: &[ecu_werkbank::vehicle::Vehicle]) {
        use ecu_werkbank::vehicle;
        let Some(key) = self.veh_sel.clone().filter(|k| list.iter().any(|v| v.key == *k)) else {
            ui.weak(tr!("Fahrzeug in der Liste wählen."));
            return;
        };
        if self.veh_edit.key != key {
            self.veh_edit = vehicle::load(&key).unwrap_or_default();
        }
        egui::Grid::new("vehedit").spacing([8.0, 4.0]).show(ui, |ui| {
            ui.label(tr!("Kennzeichen:"));
            ui.add_sized([160.0, 20.0], egui::TextEdit::singleline(&mut self.veh_edit.kennzeichen));
            ui.end_row();
            ui.label(tr!("Bezeichnung:"));
            ui.add_sized([160.0, 20.0], egui::TextEdit::singleline(&mut self.veh_edit.bezeichnung));
            ui.end_row();
            ui.label("Fahrgestellnr.:");
            ui.add_sized([160.0, 20.0], egui::TextEdit::singleline(&mut self.veh_edit.vin));
            ui.end_row();
            ui.label(tr!("Motor:"));
            ui.add_sized([160.0, 20.0], egui::TextEdit::singleline(&mut self.veh_edit.motor).hint_text(tr!("Kennbuchstabe, kommt aus dem Scan")));
            ui.end_row();
            ui.label(tr!("Hubraum:"));
            let mut h = self.veh_edit.hubraum_l.unwrap_or(0.0);
            if ui.add(egui::DragValue::new(&mut h).speed(0.1).range(0.0..=8.0).suffix(" l")).on_hover_text(tr!("für die Luftmassen-Plausibilität im Gemisch-Assistenten (0 = unbekannt)")).changed() {
                self.veh_edit.hubraum_l = (h > 0.0).then_some((h * 10.0).round() / 10.0);
            }
            ui.end_row();
            ui.label(tr!("Notiz:"));
            ui.add_sized([160.0, 50.0], egui::TextEdit::multiline(&mut self.veh_edit.notiz));
            ui.end_row();
        });
        ui.horizontal(|ui| {
            if ui.button(tr!("💾 Speichern")).clicked() {
                let was_active = self.active_vehicle.as_deref() == Some(key.as_str());
                // Wartungsplan und Teile werden direkt gespeichert — den
                // aktuellen Stand nehmen, nicht die Kopie aus dem Formular.
                let mut neu = self.veh_edit.clone();
                if let Some(cur) = vehicle::load(&key) {
                    neu.wartung = cur.wartung;
                    neu.teile = cur.teile;
                    neu.tankbuch = cur.tankbuch;
                    neu.service = cur.service;
                    neu.dpf = cur.dpf;
                }
                match vehicle::update(neu) {
                    Ok(v) => {
                        self.status = tr!("Gespeichert: {a} ({b})", a = v.label(), b = v.dir().display());
                        self.veh_sel = Some(v.key.clone());
                        if was_active {
                            self.set_active_vehicle(Some(v.key.clone()));
                        }
                        self.veh_edit = v;
                    }
                    Err(e) => self.status = format!("{e:#}"),
                }
            }
            if ui.button(tr!("▶ Als aktiv wählen")).clicked() {
                self.set_active_vehicle(Some(key.clone()));
            }
            if ui.button(tr!("📂 Ordner öffnen")).clicked() {
                open_path(&vehicle::dir(&key), &mut self.status);
            }
        });
        ui.horizontal(|ui| {
            if ui.button(tr!("📄 Fahrzeugakte (PDF)")).on_hover_text(tr!("Verlauf, Wartung, Reparaturen und Codierung als ein PDF")).clicked() {
                if let Some(v) = vehicle::load(&key) {
                    let res = v.sub("berichte").and_then(|d| {
                        let p = d.join(vehicle::stamped("fahrzeugakte", "pdf"));
                        ecu_werkbank::ablage::schreiben(&p, ecu_werkbank::akte::to_pdf(&v, &self.db))?;
                        Ok(p)
                    });
                    match res {
                        Ok(p) => {
                            self.status = tr!("Fahrzeugakte gespeichert: {a}", a = p.display());
                            self.pdf_last = Some(p);
                        }
                        Err(e) => self.status = format!("{e:#}"),
                    }
                }
            }
            if ui.button(tr!("📦 Als ZIP sichern…")).on_hover_text(tr!("Ganzen Fahrzeugordner in eine ZIP-Datei, z. B. auf USB-Stick")).clicked() {
                if let Some(v) = vehicle::load(&key) {
                    let name = tr!("ecu-werkbank-{a}-{b}.zip", a = vehicle::plate_key(&v.kennzeichen).if_empty(&v.key), b = vehicle::today().replace('.', "-"));
                    if let Some(out) = rfd::FileDialog::new().set_file_name(&name).add_filter("ZIP", &["zip"]).save_file() {
                        self.status = match ecu_werkbank::ablage::ordner_zippen(&v.dir(), &out, &v.key) {
                            Ok(n) => tr!("{n} Datei(en) gesichert: {a}", n = n, a = out.display()),
                            Err(e) => tr!("ZIP: {e}", e = format!("{:#}", e)),
                        };
                    }
                }
            }
        });

        // Kilometerstand
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let cur = self.veh_edit.km.map(|k| tr!("{a} km ({b})", a = ecu_werkbank::report::group_thousands(k), b = self.veh_edit.km_datum)).unwrap_or_else(|| "unbekannt".into());
            ui.label(format!("km-Stand: {cur}"));
            ui.add_sized([80.0, 20.0], egui::TextEdit::singleline(&mut self.veh_km).hint_text(tr!("neu")));
            if ui.small_button(tr!("übernehmen")).clicked() {
                match self.veh_km.trim().replace('.', "").parse::<u32>() {
                    Ok(k) => {
                        if let Some(mut v) = vehicle::load(&key) {
                            v.km = Some(k);
                            v.km_datum = vehicle::today();
                            if vehicle::save(&v).is_ok() {
                                self.veh_edit.km = v.km;
                                self.veh_edit.km_datum = v.km_datum.clone();
                                self.veh_km.clear();
                                self.status = tr!("km-Stand {k} gespeichert.", k = k);
                            }
                        }
                    }
                    Err(_) => self.status = tr!("km-Stand: bitte eine Zahl eingeben."),
                }
            }
            let tacho = self.veh_km.trim().replace('.', "").parse::<u32>().ok();
            let knopf = if tacho.is_some() { tr!("🔍 Stelle im Kombi suchen") } else { tr!("⬇ Genau aus dem Kombi lesen") };
            let hilfe = tr!("Ohne Eingabe: genauen Stand lesen (wenn die Stelle bekannt ist). Mit Tachostand im Feld: einmal die Stelle im Kombi suchen und merken (nur lesen, bis 1 Minute).");
            if ui.add_enabled(self.km_job.is_none(), egui::Button::new(knopf)).on_hover_text(hilfe).clicked() {
                let be = self.backend();
                let (tx, rx) = mpsc::channel();
                let Some(sperre) = self.bus_belegen(tr!("Kilometerstand lesen")) else { return };
                crate::hintergrund::faden(move || {
                    let _sperre = sperre; // Adapter bis zum Ende dieses Threads belegt
                    let _ = tx.send(ecu_werkbank::km::ermitteln(&be, tacho, |_, _| {}).map_err(|e| format!("{e:#}")));
                });
                self.km_job = Some(rx);
                self.km_lines = vec![if tacho.is_some() { tr!("Suche im Kombi — nur lesen, dauert bis zu einer Minute…") } else { tr!("Lese Kombi …") }];
            }
            if self.km_job.is_some() {
                ui.spinner();
            }
        });
        if let Some(rx) = &self.km_job {
            match rx.try_recv() {
                Ok(Ok(e)) => {
                    self.km_job = None;
                    self.km_lines = e.zeilen.clone();
                    if let (Some(k), Some(mut v)) = (e.km, vehicle::load(&key).filter(|v| e.passt_zu(v))) {
                        v.km = Some(k);
                        v.km_datum = vehicle::today();
                        if vehicle::save(&v).is_ok() {
                            self.veh_edit.km = v.km;
                            self.veh_edit.km_datum = v.km_datum.clone();
                            self.veh_km.clear();
                            self.status = tr!("km-Stand {k} gespeichert.", k = k);
                        }
                    }
                }
                Ok(Err(e)) => {
                    self.km_job = None;
                    self.km_lines = vec![e];
                }
                Err(mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(200)),
                Err(mpsc::TryRecvError::Disconnected) => self.km_job = None,
            }
        }
        for l in &self.km_lines {
            ui.monospace(l);
        }

        // Wartung
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.strong(tr!("Wartung"));
            if ui
                .small_button(tr!("📅 Termine in den Kalender"))
                .on_hover_text(tr!("Fällige Termine als Kalenderdatei (.ics) — öffnen oder aufs Handy schicken und in den Kalender übernehmen. Erinnerung jeweils eine Woche vorher."))
                .clicked()
            {
                self.kalender_export(&key);
            }
        });
        let heute = vehicle::today();
        let mut done: Option<usize> = None;
        let mut del: Option<usize> = None;
        if let Some(v) = vehicle::load(&key) {
            if v.wartung.is_empty() {
                ui.weak(tr!("Noch kein Wartungsplan."));
            }
            egui::Grid::new("wartung").striped(true).spacing([8.0, 2.0]).show(ui, |ui| {
                for (i, w) in v.wartung.iter().enumerate() {
                    let f = w.faellig(v.km, &heute);
                    dot(ui, stufe_color(f.stufe));
                    ui.label(&w.name).on_hover_text(tr!("Intervall: {a}{b}\nzuletzt: {c}{d}", a = w.km_intervall.map(|k| format!("{} km ", ecu_werkbank::report::group_thousands(k))).unwrap_or_default(), b = w.monate.map(|m| tr!("{m} Monate", m = m)).unwrap_or_default(), c = if w.letztes_datum.is_empty() { "—".to_string() } else { w.letztes_datum.clone() }, d = w.letzte_km.map(|k| tr!(" bei {a} km", a = ecu_werkbank::report::group_thousands(k))).unwrap_or_default()));
                    ui.colored_label(stufe_color(f.stufe), &f.text);
                    if ui.small_button(tr!("✔ heute erledigt")).clicked() {
                        done = Some(i);
                    }
                    if ui.small_button("🗑").clicked() {
                        del = Some(i);
                    }
                    ui.end_row();
                }
            });
            if done.is_some() || del.is_some() {
                let mut v = v.clone();
                if let Some(i) = done {
                    let name = v.wartung[i].name.clone();
                    v.wartung_erledigt(&name, None);
                    self.status = tr!("{name}: heute erledigt{a}.", name = name, a = v.km.map(|k| tr!(" bei {k} km", k = k)).unwrap_or_default());
                }
                if let Some(i) = del {
                    v.wartung.remove(i);
                }
                if let Err(e) = vehicle::save(&v) {
                    self.status = tr!("Wartungsplan nicht gespeichert: {e}", e = format!("{e:#}"));
                }
            }
            ui.horizontal(|ui| {
                if ui.small_button(tr!("+ Vorlage (Öl, Filter, Kerzen …)")).clicked() {
                    let mut v = v.clone();
                    for w in vehicle::wartung_vorlage() {
                        if !v.wartung.iter().any(|x| x.name == w.name) {
                            v.wartung.push(w);
                        }
                    }
                    if let Err(e) = vehicle::save(&v) {
                    self.status = tr!("Wartungsplan nicht gespeichert: {e}", e = format!("{e:#}"));
                }
                }
            });
            ui.horizontal(|ui| {
                ui.add_sized([130.0, 20.0], egui::TextEdit::singleline(&mut self.wt_new_name).hint_text(tr!("eigener Posten")));
                ui.add_sized([60.0, 20.0], egui::TextEdit::singleline(&mut self.wt_new_km).hint_text("km"));
                ui.add_sized([50.0, 20.0], egui::TextEdit::singleline(&mut self.wt_new_mon).hint_text(tr!("Monate")));
                if ui.small_button("+").clicked() && !self.wt_new_name.trim().is_empty() {
                    let mut v = v.clone();
                    v.wartung.push(vehicle::Wartung {
                        name: self.wt_new_name.trim().to_string(),
                        km_intervall: self.wt_new_km.trim().replace('.', "").parse().ok(),
                        monate: self.wt_new_mon.trim().parse().ok(),
                        ..Default::default()
                    });
                    if let Err(e) = vehicle::save(&v) {
                    self.status = tr!("Wartungsplan nicht gespeichert: {e}", e = format!("{e:#}"));
                }
                    self.wt_new_name.clear();
                    self.wt_new_km.clear();
                    self.wt_new_mon.clear();
                }
            });
        }

        // Gewechselte Teile
        ui.add_space(6.0);
        ui.strong(tr!("Gewechselte Teile"));
        if let Some(v) = vehicle::load(&key) {
            let mut del: Option<usize> = None;
            if v.teile.is_empty() {
                ui.weak(tr!("Noch nichts eingetragen."));
            } else {
                egui::Grid::new("teile").striped(true).spacing([8.0, 2.0]).show(ui, |ui| {
                    for h in [tr!("Datum"), tr!("km"), tr!("Teil"), tr!("Teilenummer"), tr!("Preis"), tr!("Notiz")] {
                        ui.weak(h);
                    }
                    ui.end_row();
                    for (i, t) in v.teile.iter().enumerate() {
                        ui.label(&t.datum);
                        ui.label(t.km.map(ecu_werkbank::report::group_thousands).unwrap_or_else(|| "–".into()));
                        ui.strong(&t.name);
                        ui.monospace(&t.teilenummer);
                        ui.label(t.preis.map(ecu_werkbank::kosten::euro).unwrap_or_default());
                        ui.label(&t.notiz);
                        if ui.small_button("🗑").on_hover_text(tr!("Eintrag löschen")).clicked() {
                            del = Some(i);
                        }
                        ui.end_row();
                    }
                });
            }
            if let Some(i) = del {
                let mut v = v.clone();
                let t = v.teile.remove(i);
                if vehicle::save(&v).is_ok() {
                    self.status = tr!("Eintrag gelöscht: {a}", a = t.name);
                }
            }
            // Eingabe
            let km_hint = v.km.map(|k| k.to_string()).unwrap_or_else(|| tr!("km"));
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_source("teil_vorschlag")
                    .width(18.0)
                    .selected_text("")
                    .show_ui(ui, |ui| {
                        for w in &v.wartung {
                            if ui.selectable_label(false, &w.name).clicked() {
                                self.teil_name = w.name.clone();
                            }
                        }
                    })
                    .response
                    .on_hover_text(tr!("Posten aus dem Wartungsplan übernehmen"));
                ui.add_sized([170.0, 20.0], egui::TextEdit::singleline(&mut self.teil_name).hint_text(tr!("Teil, z. B. Bremsbeläge vorn")));
                ui.add_sized([110.0, 20.0], egui::TextEdit::singleline(&mut self.teil_nr).hint_text(tr!("Teilenummer")));
                ui.add_sized([70.0, 20.0], egui::TextEdit::singleline(&mut self.teil_km).hint_text(km_hint))
                    .on_hover_text(tr!("leer = aktueller km-Stand"));
                ui.add_sized([80.0, 20.0], egui::TextEdit::singleline(&mut self.teil_datum).hint_text(vehicle::today()))
                    .on_hover_text(tr!("TT.MM.JJJJ, leer = heute"));
                ui.add_sized([70.0, 20.0], egui::TextEdit::singleline(&mut self.teil_preis).hint_text(tr!("Preis €")))
                    .on_hover_text(tr!("Kosten in Euro (Teil + Arbeit), optional"));
                ui.add_sized([150.0, 20.0], egui::TextEdit::singleline(&mut self.teil_notiz).hint_text(tr!("Notiz, z. B. Marke, Werkstatt")));
                let km_text = self.teil_km.trim().replace('.', "");
                let preis_text = self.teil_preis.trim().to_string();
                let preis = ecu_werkbank::kosten::zahl_lesen(&preis_text);
                let km = if km_text.is_empty() { Ok(v.km) } else { km_text.parse::<u32>().map(Some) };
                let datum = self.teil_datum.trim().to_string();
                let datum_ok = datum.is_empty() || vehicle::days_of(&datum).is_some();
                let klick = ui
                    .add_enabled(!self.teil_name.trim().is_empty(), egui::Button::new(tr!("+ eintragen")))
                    .on_hover_text(tr!("Heißt das Teil wie ein Wartungsposten, wird der Posten mit eingetragen."))
                    .clicked();
                if klick {
                    match (km, datum_ok) {
                        (Err(_), _) => self.status = tr!("km-Stand: bitte eine Zahl eingeben."),
                        (_, false) => self.status = tr!("Datum bitte als TT.MM.JJJJ eingeben."),
                        _ if !preis_text.is_empty() && preis.is_none() => self.status = tr!("Preis bitte als Zahl eingeben, z. B. 45,90"),
                        (Ok(km), true) => {
                            let mut v = v.clone();
                            let posten = v.teil_eintragen(vehicle::Teil {
                                datum,
                                km,
                                name: self.teil_name.clone(),
                                teilenummer: self.teil_nr.clone(),
                                notiz: self.teil_notiz.clone(),
                                preis,
                            });
                            match vehicle::save(&v) {
                                Ok(()) => {
                                    self.status = match posten {
                                        Some(p) => tr!("Eingetragen: {a} — Wartungsposten „{p}“ mit aktualisiert.", a = self.teil_name.trim(), p = p),
                                        None => tr!("Eingetragen: {a}", a = self.teil_name.trim()),
                                    };
                                    self.veh_edit.km = v.km;
                                    self.veh_edit.km_datum = v.km_datum.clone();
                                    for f in [&mut self.teil_name, &mut self.teil_nr, &mut self.teil_km, &mut self.teil_datum, &mut self.teil_notiz, &mut self.teil_preis] {
                                        f.clear();
                                    }
                                }
                                Err(e) => self.status = format!("{e:#}"),
                            }
                        }
                    }
                }
            });
        }

        self.fz_tankbuch(ui, &key);
        self.fz_kosten(ui, &key);

        ui.add_space(6.0);
        let v = vehicle::load(&key).unwrap_or_default();
        ui.weak(v.dir().display().to_string());
        for (sub, n) in vehicle::stats(&v) {
            ui.horizontal(|ui| {
                ui.label(format!("{sub}: {n}"));
                if n > 0 && ui.small_button(tr!("öffnen")).clicked() {
                    open_path(&v.dir().join(sub), &mut self.status);
                }
            });
        }
        // Neueste Berichte direkt öffnen
        let mut pdfs: Vec<PathBuf> = ["berichte", "scope"]
            .iter()
            .flat_map(|s| std::fs::read_dir(v.dir().join(s)).into_iter().flatten().flatten().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("pdf"))
            .collect();
        pdfs.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
        if !pdfs.is_empty() {
            ui.add_space(4.0);
            ui.strong(tr!("Neueste PDFs"));
            for p in pdfs.iter().rev().take(6) {
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if ui.link(format!("📄 {name}")).clicked() {
                    open_path(p, &mut self.status);
                }
            }
        }
    }
}

/// Vergleicht zwei Versionsangaben: erst über [`ecu_werkbank::update::version_teile`],
/// sonst als reine Dezimalzahl; `None`, wenn keine der beiden Arten beide Seiten deutet.
fn cmp_versionen(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    match (ecu_werkbank::update::version_teile(a), ecu_werkbank::update::version_teile(b)) {
        (Some(ta), Some(tb)) => Some(ta.cmp(&tb)),
        _ => match (a.trim().parse::<u64>(), b.trim().parse::<u64>()) {
            (Ok(na), Ok(nb)) => Some(na.cmp(&nb)),
            _ => None,
        },
    }
}

/// Quellenname ohne den Unterscheidungszusatz am Ende: kommt eine Quelle unter
/// schon vergebenem Namen in den Bestand, heißt sie „Name [Dateikennung]“
/// (z. B. „ECUWerkbank Komplettdaten VAG [ecuwerkbank-komplett]“).
fn name_ohne_zusatz(name: &str) -> &str {
    match name.strip_suffix(']').and_then(|n| n.rfind(" [")) {
        Some(i) if i > 0 => name[..i].trim_end(),
        _ => name,
    }
}

/// Je Namensgruppe (siehe [`name_ohne_zusatz`]) die Quelle mit der höchsten Version unter den `Neu`-Einträgen
/// vorschlagen — `Konflikt`/`Gleich` werden nie automatisch vorausgewählt. Ein
/// `Konflikt` sperrt die ganze Gruppe: erst entscheidet der Nutzer selbst, was mit
/// der vorhandenen Quelle geschieht. Kann eine Gruppe nicht geordnet werden (nicht deutbare
/// Versionen), bekommt sie keine Vorauswahl, statt willkürlich eine zu wählen.
/// Ist hier schon eine gleich neue oder neuere Fassung vorhanden (`Gleich`), rückt
/// auch keine ältere nach.
fn aktuelle_version_vorauswahl(quellen: &[ecu_werkbank::db::umzug::FremdeQuelle]) -> Vec<&ecu_werkbank::db::umzug::FremdeQuelle> {
    use ecu_werkbank::db::umzug::QuellStand;
    let mut gruppen: std::collections::BTreeMap<&str, Vec<&ecu_werkbank::db::umzug::FremdeQuelle>> = Default::default();
    for f in quellen {
        if matches!(f.stand, QuellStand::Neu) {
            gruppen.entry(name_ohne_zusatz(&f.quelle.name)).or_default().push(f);
        }
    }
    let mut erg = Vec::new();
    for (name, gruppe) in gruppen {
        if quellen.iter().any(|f| matches!(f.stand, QuellStand::Konflikt(_)) && name_ohne_zusatz(&f.quelle.name) == name) {
            continue;
        }
        let mut beste: Option<&ecu_werkbank::db::umzug::FremdeQuelle> = None;
        let mut geordnet = true;
        for f in gruppe {
            beste = match beste {
                None => Some(f),
                Some(b) => match cmp_versionen(&f.quelle.version, &b.quelle.version) {
                    Some(std::cmp::Ordering::Greater) => Some(f),
                    Some(_) => Some(b),
                    None => {
                        geordnet = false;
                        break;
                    }
                },
            };
        }
        if geordnet {
            let ueberholt = |b: &ecu_werkbank::db::umzug::FremdeQuelle| {
                quellen
                    .iter()
                    .filter(|f| matches!(f.stand, QuellStand::Gleich(_)) && name_ohne_zusatz(&f.quelle.name) == name)
                    .any(|f| cmp_versionen(&b.quelle.version, &f.quelle.version) != Some(std::cmp::Ordering::Greater))
            };
            erg.extend(beste.filter(|b| !ueberholt(b)));
        }
    }
    erg
}

/// Nächste von „Ausgewählte übernehmen“ abzuarbeitende Quelle bestimmen: nimmt `id`s von hinten
/// aus `rest` (FIFO über `Vec::pop`, siehe Aufrufer), überspringt `id`s, die in `quellen` nicht mehr
/// `Neu`/`Konflikt` sind (z. B. schon übernommen). Gehört `rest` nicht zur aktuell offenen Sicherung
/// (`aktuelles_zip != auswahl_zip` — z. B. nach „schließen“ + nächster Sicherung aus der
/// Warteschlange), wird `rest` geleert und nichts übernommen, statt zufällig eine gleichlautende
/// `id` der NEUEN Sicherung zu treffen.
fn naechste_batch_quelle(
    rest: &mut Vec<i64>,
    aktuelles_zip: Option<&std::path::Path>,
    auswahl_zip: Option<&std::path::Path>,
    quellen: Option<&[ecu_werkbank::db::umzug::FremdeQuelle]>,
) -> Option<(i64, bool)> {
    use ecu_werkbank::db::umzug::QuellStand;
    if aktuelles_zip != auswahl_zip {
        rest.clear();
        return None;
    }
    while let Some(id) = rest.pop() {
        let Some(qs) = quellen else { continue };
        let Some(f) = qs.iter().find(|f| f.quelle.id == id) else { continue };
        match f.stand {
            QuellStand::Neu => return Some((id, false)),
            QuellStand::Konflikt(_) => return Some((id, true)),
            QuellStand::Gleich(_) => continue,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecu_werkbank::db::umzug::{FremdeQuelle, QuellStand};
    use ecu_werkbank::db::{Importart, Quelle, QuellArt};

    fn quelle(id: i64, name: &str, version: &str, stand: QuellStand) -> FremdeQuelle {
        FremdeQuelle {
            quelle: Quelle {
                id,
                art: QuellArt::Community,
                name: name.to_string(),
                version: version.to_string(),
                lizenz: String::new(),
                herkunft: String::new(),
                importiert: String::new(),
                zeilen: 0,
                nur_lokal: false,
                import: Importart::default(),
            },
            stand,
        }
    }

    #[test]
    fn waehlt_je_gruppe_die_hoechste_version_unter_den_neuen() {
        let quellen = vec![
            quelle(1, "DBC-Satz", "3", QuellStand::Neu),
            quelle(2, "DBC-Satz", "4", QuellStand::Neu),
            quelle(3, "Anderer", "1.0.0", QuellStand::Gleich(9)),
        ];
        let v = aktuelle_version_vorauswahl(&quellen);
        assert_eq!(v.iter().map(|f| f.quelle.id).collect::<Vec<_>>(), vec![2], "{v:?}");
    }

    /// Der echte Fall: Version 3 wurde beim ursprünglichen Import wegen des schon
    /// vergebenen Namens um die Dateikennung ergänzt — dieselbe Quelle bleibt sie.
    #[test]
    fn unterscheidungszusatz_im_namen_trennt_die_gruppe_nicht() {
        let (v4, v3) = ("ECUWerkbank Komplettdaten VAG", "ECUWerkbank Komplettdaten VAG [ecuwerkbank-komplett]");
        let ids = |q: &[FremdeQuelle]| aktuelle_version_vorauswahl(q).iter().map(|f| f.quelle.id).collect::<Vec<_>>();
        assert_eq!(ids(&[quelle(1, v4, "4", QuellStand::Neu), quelle(2, v3, "3", QuellStand::Neu)]), [1]);
        assert_eq!(ids(&[quelle(2, v3, "3", QuellStand::Neu), quelle(1, v4, "4", QuellStand::Neu)]), [1]);
        // Version 4 ist schon übernommen: Version 3 rückt nicht nach
        assert!(ids(&[quelle(1, v4, "4", QuellStand::Gleich(7)), quelle(2, v3, "3", QuellStand::Neu)]).is_empty());
        // umgekehrt wird eine neuere weiter vorgeschlagen
        assert_eq!(ids(&[quelle(1, v4, "4", QuellStand::Neu), quelle(2, v3, "3", QuellStand::Gleich(7))]), [1]);
        // Klammern, die zum Namen gehören, sind kein Zusatz
        assert_eq!(ids(&[quelle(1, "[a]", "1", QuellStand::Neu), quelle(2, "[b]", "2", QuellStand::Neu)]).len(), 2);
    }

    #[test]
    fn nicht_parsbares_versionspaar_waehlt_nichts_aus() {
        let quellen = vec![quelle(1, "X", "abc", QuellStand::Neu), quelle(2, "X", "xyz", QuellStand::Neu)];
        assert!(aktuelle_version_vorauswahl(&quellen).is_empty());
    }

    /// Ein Konflikt braucht die ausdrückliche Entscheidung des Nutzers: bis dahin
    /// wird aus der ganzen Namensgruppe nichts vorgeschlagen, auch keine neue Variante.
    #[test]
    fn konflikt_sperrt_die_vorauswahl_der_ganzen_namensgruppe() {
        let (v4, v3) = ("ECUWerkbank Komplettdaten VAG", "ECUWerkbank Komplettdaten VAG [ecuwerkbank-komplett]");
        let konflikt = |name: &str| QuellStand::Konflikt(quelle(99, name, "4", QuellStand::Neu).quelle);
        let ids = |q: &[FremdeQuelle]| aktuelle_version_vorauswahl(q).iter().map(|f| f.quelle.id).collect::<Vec<_>>();
        // der echte Fall: Version 4 liegt hier mit anderem Stand, Version 3 wäre neu
        assert!(ids(&[quelle(1, v4, "4", konflikt(v4)), quelle(2, v3, "3", QuellStand::Neu)]).is_empty());
        // auch eine höhere neue Version wartet, und der Zusatz darf am Konflikt stehen
        assert!(ids(&[quelle(1, v3, "3", konflikt(v3)), quelle(2, v4, "4", QuellStand::Neu)]).is_empty());
        // andere Gruppen bleiben unberührt; nur „Gleich“ heißt: nichts vorzuschlagen
        let q = [quelle(1, v4, "4", konflikt(v4)), quelle(2, v3, "3", QuellStand::Neu), quelle(3, "Anderer", "1", QuellStand::Neu), quelle(4, "Z", "2.0.0", QuellStand::Gleich(5))];
        assert_eq!(ids(&q), [3]);
    }

    #[test]
    fn batch_uebernimmt_naechste_offene_quelle_und_ueberspringt_schon_erledigte() {
        let hier_vorhanden = Quelle {
            id: 30,
            art: QuellArt::Community,
            name: "C".into(),
            version: "0.9.0".into(),
            lizenz: String::new(),
            herkunft: String::new(),
            importiert: String::new(),
            zeilen: 0,
            nur_lokal: false,
            import: Importart::default(),
        };
        let quellen = vec![
            quelle(1, "A", "1.0.0", QuellStand::Gleich(1)), // schon erledigt — überspringen
            quelle(2, "B", "1.0.0", QuellStand::Neu),
            quelle(3, "C", "1.0.0", QuellStand::Konflikt(hier_vorhanden)),
        ];
        let zip = std::path::PathBuf::from("/sicherungen/a.zip");
        // rest wird mit Vec::pop() abgearbeitet — „hinten“ ist also zuerst dran: [3, 2, 1] → 3, dann 2
        let mut rest = vec![1, 2, 3];
        let r = naechste_batch_quelle(&mut rest, Some(&zip), Some(&zip), Some(&quellen));
        assert_eq!(r, Some((3, true)), "Konflikt → ersetzen = true");
        let r = naechste_batch_quelle(&mut rest, Some(&zip), Some(&zip), Some(&quellen));
        assert_eq!(r, Some((2, false)), "Neu → ersetzen = false");
        // id 1 ist „Gleich“ (schon erledigt) — wird übersprungen, rest ist danach leer
        let r = naechste_batch_quelle(&mut rest, Some(&zip), Some(&zip), Some(&quellen));
        assert_eq!(r, None);
        assert!(rest.is_empty());
    }

    #[test]
    fn batch_restliste_einer_anderen_sicherung_wird_verworfen_statt_falsch_zuzuordnen() {
        // Quelle 3 ist in der SICHERUNG B eine andere als in der Sicherung, für die `rest` gebaut
        // wurde (A) — ein Treffer über die bloße id wäre hier der falschen Sicherung zuzuschreiben.
        let quellen_b = vec![quelle(3, "Fremde Quelle aus B", "1.0.0", QuellStand::Neu)];
        let zip_a = std::path::PathBuf::from("/sicherungen/a.zip");
        let zip_b = std::path::PathBuf::from("/sicherungen/b.zip");
        let mut rest = vec![3]; // für Sicherung A vorgemerkt
        let r = naechste_batch_quelle(&mut rest, Some(&zip_b), Some(&zip_a), Some(&quellen_b));
        assert_eq!(r, None, "andere Sicherung offen — nichts aus der alten Restliste übernehmen");
        assert!(rest.is_empty(), "Restliste einer anderen Sicherung wird verworfen");
    }

    // --------------------------------------- Task 9: Abnahme gegen die echte Sicherung
    //
    // `aktuelle_version_vorauswahl` gehört zur GUI-Binary (dieses Modul wird
    // über `mod fahrzeuge;` in `src/bin/gui.rs` eingebunden, nicht über die
    // Bibliothek `ecu_werkbank`) — `cargo test --lib` deckt diesen Test NICHT
    // ab; nötig ist `cargo test --bin ecu-werkbank-gui` oder `cargo test` ohne
    // `--lib` (siehe Task-9-Report). Eigener Skip-Helfer, da dieses Modul den
    // in `ecu_werkbank::db::*` liegenden nicht mitbenutzen kann.
    fn testdaten_ordner() -> Option<std::path::PathBuf> {
        let p = std::path::PathBuf::from(std::env::var("VAG_WERKBANK_TESTDATEN").ok()?);
        p.exists().then_some(p)
    }

    /// Die echte Sicherung enthält „ECUWerkbank Komplettdaten VAG“ in Version 4
    /// und Version 3, letztere mit Unterscheidungszusatz im Namen
    /// („… [ecuwerkbank-komplett]“): vorausgewählt wird nur Version 4.
    #[test]
    fn echte_sicherung_waehlt_version_4_und_nicht_version_3() -> anyhow::Result<()> {
        let Some(ordner) = testdaten_ordner() else {
            eprintln!("VAG_WERKBANK_TESTDATEN nicht gesetzt oder Ordner fehlt — Test übersprungen.");
            return Ok(());
        };
        let zip = ordner.join("ecu-werkbank-sicherung-diagnosequellen.zip");

        let tmp = std::env::temp_dir().join(format!("ecuwb-task9-vorauswahl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp)?;
        ecu_werkbank::zip::unzip_to(&zip, &tmp, true)?;
        let kopie = tmp.join("ecu-werkbank-datenbank").join("fahrzeugdaten.sqlite");

        drop(ecu_werkbank::db::Db::oeffnen(&kopie)?); // auf aktuelles Schema bringen
        let backup = ecu_werkbank::db::Db::nur_lesen(&kopie)?;
        let leer = ecu_werkbank::db::Db::im_speicher()?;
        let quellen = leer.fremde_quellen(&backup)?;
        drop(backup);

        let v4 = quellen.iter().find(|f| f.quelle.name == "ECUWerkbank Komplettdaten VAG" && f.quelle.version == "4").expect("Version 4 nicht gefunden").clone();
        let v3 = quellen.iter().find(|f| f.quelle.version == "3" && f.quelle.name.contains("ECUWerkbank Komplettdaten VAG")).expect("Version 3 nicht gefunden").clone();
        assert_ne!(v3.quelle.name, v4.quelle.name, "Version 3 trägt den Unterscheidungszusatz");

        let gewaehlt = aktuelle_version_vorauswahl(&quellen);
        eprintln!("Vorauswahl: {:#?}", gewaehlt.iter().map(|f| f.text()).collect::<Vec<_>>());
        assert!(gewaehlt.iter().any(|f| f.quelle.id == v4.quelle.id), "{gewaehlt:?}");
        assert!(!gewaehlt.iter().any(|f| f.quelle.id == v3.quelle.id), "Version 3 darf nicht neben Version 4 vorausgewählt werden: {gewaehlt:?}");

        let _ = std::fs::remove_dir_all(&tmp);
        Ok(())
    }
}
