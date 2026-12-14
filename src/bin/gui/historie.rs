//! GUI: Fahrzeug-Historie und Trends

use super::*;

impl App {
    pub(super) fn hist_refresh(&mut self) {
        let vehicles = ecu_werkbank::history::vehicles();
        if let Some(a) = self.active_vehicle.clone().filter(|a| vehicles.iter().any(|(v, _, _)| v.key == *a)) {
            self.hist_vehicle = a;
        }
        if self.hist_vehicle.is_empty() || !vehicles.iter().any(|(v, _, _)| v.key == self.hist_vehicle) {
            self.hist_vehicle = vehicles.last().map(|(v, _, _)| v.key.clone()).unwrap_or_default();
        }
        self.hist_scans = if self.hist_vehicle.is_empty() { vec![] } else { ecu_werkbank::history::list(&self.hist_vehicle) };
        self.hist_eingriffe = if self.hist_vehicle.is_empty() { vec![] } else { ecu_werkbank::rechte::protokoll::eingriffe(&self.hist_vehicle) };
        let n = self.hist_scans.len();
        self.hist_b = n.checked_sub(1);
        self.hist_a = n.checked_sub(2);
    }

    /// Offene Steuergeräte eines gespeicherten Scans erneut abfragen und ihn ergänzen.
    pub(super) fn hist_nachholen(&mut self, pfad: PathBuf, mut r: ecu_werkbank::report::ScanReport) {
        let be = self.backend();
        let labels_dir = self.labels_dir.clone();
        let fahrzeug = r.vehicle.clone();
        self.im_hintergrund(tr!("Offene Steuergeräte erneut prüfen"), move || {
            let db = LabelDb::load_dir(&labels_dir).unwrap_or_default();
            let res = ecu_werkbank::report::nachholen(&be, &db, &mut r, |_| {}).and_then(|e| {
                if e.gelesen.is_empty() {
                    return Ok((e, None));
                }
                ecu_werkbank::history::ersetzen(&pfad, &r)?;
                r.comparison = ecu_werkbank::history::compare_with_previous(&r);
                let d = ecu_werkbank::vehicle::load(&fahrzeug).ok_or_else(|| anyhow::anyhow!(tr!("Fahrzeug {a} nicht gefunden", a = fahrzeug)))?.sub("berichte")?;
                let p = ecu_werkbank::vehicle::frei_in(&d, "fehlerspeicher", "pdf");
                r.save(&p)?;
                Ok((e, Some(p)))
            });
            Box::new(move |app: &mut App| {
                match res {
                    Ok((e, p)) => {
                        app.status = e.text();
                        if let Some(p) = p {
                            app.status.push_str(&tr!(" Scan ergänzt, PDF: {a}", a = p.display()));
                            app.pdf_last = Some(p);
                        }
                    }
                    Err(e) => app.status = tr!("Erneut prüfen: {e}", e = format!("{e:#}")),
                }
                app.hist_refresh();
            })
        });
    }

    /// Datenabdeckung zum Scan Nummer `b` bestimmen (einmal je Scan, zwischengespeichert).
    pub(super) fn hist_datenabdeckung_fuer(&mut self, b: usize) {
        let Some((pfad, r)) = self.hist_scans.get(b) else { return };
        if self.hist_datenabdeckung.as_ref().map(|(p, _)| p) != Some(pfad) {
            let a = ecu_werkbank::db::eigen::mit_db(|d| d.datenabdeckung(r)).map_err(|e| format!("{e:#}"));
            self.hist_datenabdeckung = Some((pfad.clone(), a));
        }
    }

    /// Vorschlag für einen Labelauftrag zum Scan Nummer `b` (aus seiner Datenabdeckung);
    /// vorausgewählt sind alle passenden Geräte.
    pub(super) fn hist_labelauftrag_vorbereiten(&mut self, b: usize) {
        self.hist_datenabdeckung_fuer(b);
        let Some((pfad, r)) = self.hist_scans.get(b) else { return };
        let v = match &self.hist_datenabdeckung {
            Some((_, Ok(a))) => ecu_werkbank::db::eigen::mit_db(|d| d.labelauftrag_vorschlag(r, a)).map_err(|e| format!("{e:#}")),
            Some((_, Err(e))) => Err(e.clone()),
            None => return,
        };
        let auswahl = match &v {
            Ok(v) => v.kandidaten.iter().map(|k| k.passend()).collect(),
            Err(_) => Vec::new(),
        };
        self.hist_labelauftrag = Some((pfad.clone(), v, auswahl));
    }

    /// Gewählte Geräte als Labelauftrag speichern; Anzahl der Geräte.
    pub(super) fn hist_labelauftrag_speichern(&self, ziel: &std::path::Path) -> anyhow::Result<usize> {
        let Some((_, Ok(v), auswahl)) = &self.hist_labelauftrag else { anyhow::bail!(tr!("Kein Labelauftrag vorbereitet.")) };
        let gewaehlt: Vec<usize> = auswahl.iter().enumerate().filter(|(_, a)| **a).map(|(i, _)| i).collect();
        let a = v.auftrag(&gewaehlt);
        if a.steuergeraet.is_empty() {
            anyhow::bail!(tr!("Kein passendes Gerät ausgewählt — kein Auftrag gespeichert."));
        }
        std::fs::write(ziel, a.text()?).map_err(|e| anyhow::anyhow!(tr!("{a} schreiben: {e}", a = ziel.display(), e = e)))?;
        Ok(a.steuergeraet.len())
    }

    /// Auswahl und Speichern des Labelauftrags (unter der Datenabdeckung).
    fn ui_labelauftrag(&mut self, ui: &mut egui::Ui) {
        let mut schliessen = false;
        let mut speichern = false;
        let Some((_, v, auswahl)) = &mut self.hist_labelauftrag else { return };
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.strong(tr!("Labelauftrag für den Konverter"));
            match v {
                Err(e) => {
                    ui.colored_label(stufe_color(Stufe::Hinweis), e.as_str());
                }
                Ok(v) => {
                    ui.weak(tr!("Enthält nur Hersteller, Teilenummer, Diagnoseadresse, einen relativen Katalogpfad und die fehlenden Kategorien — keine Fahrgestellnummer, kein Kennzeichen, keine Notizen. Der Konverter sucht die Namen im dort gewählten Klartext-Katalog; sein Datenpaket kommt über die normale Importvorschau."));
                    ui.label(match &v.hersteller {
                        Some(h) => tr!("Hersteller: {h}", h = h),
                        None => tr!("Hersteller: nicht eindeutig — der Konverter nimmt seine eigene Auswahl."),
                    });
                    ui.horizontal(|ui| {
                        if ui.button(tr!("Alle passenden")).clicked() {
                            for (a, k) in auswahl.iter_mut().zip(&v.kandidaten) {
                                *a = k.passend();
                            }
                        }
                        if ui.button(tr!("Keine")).clicked() {
                            auswahl.iter_mut().for_each(|a| *a = false);
                        }
                    });
                    egui::ScrollArea::vertical().id_source("hist_labelauftrag").max_height(320.0).show(ui, |ui| {
                        for (k, a) in v.kandidaten.iter().zip(auswahl.iter_mut()) {
                            let z = k.zeilen();
                            ui.add_enabled(k.passend(), egui::Checkbox::new(a, &z[0]));
                            for zeile in &z[1..] {
                                ui.add(egui::Label::new(egui::RichText::new(zeile).monospace().weak()).wrap());
                            }
                        }
                    });
                    let n = auswahl.iter().filter(|a| **a).count();
                    ui.horizontal(|ui| {
                        if ui.add_enabled(n > 0, egui::Button::new(tr!("💾 Speichern … ({a} Geräte)", a = n))).clicked() {
                            speichern = true;
                        }
                        if ui.button(tr!("Schließen")).clicked() {
                            schliessen = true;
                        }
                    });
                }
            }
        });
        if speichern {
            if let Some(p) = rfd::FileDialog::new().add_filter("TOML", &["toml"]).set_file_name("labelauftrag.toml").save_file() {
                self.status = match self.hist_labelauftrag_speichern(&p) {
                    Ok(n) => tr!("Labelauftrag mit {n} Steuergerät(en) gespeichert: {a}", n = n, a = p.display()),
                    Err(e) => format!("{e:#}"),
                };
            }
        }
        if schliessen {
            self.hist_labelauftrag = None;
        }
    }

    pub(super) fn ui_historie(&mut self, ui: &mut egui::Ui) {
        use ecu_werkbank::history;
        self.ui_anonym(&ui.ctx().clone());
        ui.heading(tr!("Fahrzeug-Historie"));
        ui.label(tr!("Jedes Fehler-PDF speichert den Scan automatisch im Fahrzeugordner. Zwei Scans wählen, darunter stehen die Unterschiede."));
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(tr!("📥 Auto-Scan-Protokolle importieren"))
                .on_hover_text(tr!("Auto-Scan-Protokolle als Textdatei (auch mehrere auf einmal): Fehler mit km-Stand und Datum kommen in den Verlauf des Fahrzeugs (erkannt an der Fahrgestellnummer). Fehlertexte und Labeldatei gelten nur für das jeweilige Steuergerät (Teilenummer und Adresse) und kommen in die Fahrzeug-Datenbank; deine eigenen Fehlertexte gehen weiter vor."))
                .clicked()
            {
                if let Some(dateien) = rfd::FileDialog::new().add_filter(tr!("Textdateien"), &["txt", "TXT"]).set_title(tr!("Auto-Scan-Protokolle wählen")).pick_files() {
                    let (mut neu, mut texte, mut ohne, mut fehler) = (0, 0, 0, Vec::new());
                    let mut zuletzt = None;
                    for d in &dateien {
                        match ecu_werkbank::scanprotokoll::importieren(d) {
                            Ok(e) => {
                                neu += usize::from(e.neu_im_verlauf);
                                texte += e.neue_texte;
                                ohne += e.ohne_teilenummer;
                                zuletzt = Some(e.fahrzeug);
                            }
                            Err(e) => fehler.push(format!("{}: {e:#}", d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())),
                        }
                    }
                    // gerätebezogene Texte und Labeldateien sofort überall nutzen
                    self.reload_labels();
                    self.status = tr!("Import: {a} von {b} Protokoll(en) neu im Verlauf, {c} neue Fehlertexte.", a = neu, b = dateien.len(), c = texte);
                    if ohne > 0 {
                        self.status += &format!("  {}", tr!("{a} Fehlertexte ohne Teilenummer des Steuergeräts nicht übernommen.", a = ohne));
                    }
                    if !fehler.is_empty() {
                        self.status += &format!("  {}", tr!("Nicht erkannt: {a}", a = fehler.join("; ")));
                    }
                    if let Some(k) = zuletzt.and_then(|l| history::vehicles().into_iter().find(|(v, _, _)| v.label() == l).map(|(v, _, _)| v.key)) {
                        self.hist_vehicle = k;
                    }
                    self.hist_refresh();
                }
            }
        });
        let vehicles = history::vehicles();
        ui.horizontal(|ui| {
            ui.label(tr!("Fahrzeug:"));
            let mut pick = None;
            let current = vehicles
                .iter()
                .find(|(v, _, _)| v.key == self.hist_vehicle)
                .map(|(v, _, _)| v.label())
                .unwrap_or_else(|| "—".into());
            egui::ComboBox::from_id_source("histveh")
                .selected_text(current)
                .width(260.0)
                .show_ui(ui, |ui| {
                    for (v, n, last) in &vehicles {
                        if ui.selectable_label(v.key == self.hist_vehicle, tr!("{a}  ({n} Scans, zuletzt {last})", a = v.label(), n = n, last = last)).clicked() {
                            pick = Some(v.key.clone());
                        }
                    }
                });
            if let Some(k) = pick {
                self.hist_vehicle = k;
                self.hist_refresh();
            }
            if ui.button(tr!("↻ Neu laden")).clicked() {
                self.hist_refresh();
            }
        });
        eingriffe_anzeigen(ui, &self.hist_eingriffe);
        if self.hist_scans.is_empty() {
            ui.add_space(8.0);
            ui.weak(tr!("Noch keine Scans gespeichert. Oben „📄 Fehler-PDF“ erstellt den ersten."));
            return;
        }
        if let Some(v) = ecu_werkbank::vehicle::load(&self.hist_vehicle) {
            verlauf_diagramme(ui, &v);
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_source("histlist").max_height(180.0).show(ui, |ui| {
            egui::Grid::new("histscans").striped(true).spacing([14.0, 2.0]).show(ui, |ui| {
                ui.weak(tr!("älter"));
                ui.weak(tr!("neuer"));
                ui.weak(tr!("Datum"));
                ui.weak(tr!("Steuergeräte"));
                ui.weak(tr!("Fehler"));
                ui.weak("km");
                ui.weak(tr!("Reparatur / Notiz"));
                ui.end_row();
                for (i, (_, r)) in self.hist_scans.iter().enumerate().rev() {
                    ui.radio_value(&mut self.hist_a, Some(i), "");
                    ui.radio_value(&mut self.hist_b, Some(i), "");
                    ui.label(&r.created);
                    ui.label(r.modules.len().to_string());
                    ui.label(r.total_dtcs().to_string());
                    ui.label(r.km.map(ecu_werkbank::report::group_thousands).unwrap_or_default());
                    let note = [r.reparatur.as_str(), r.note.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · ");
                    ui.label(note);
                    ui.end_row();
                }
            });
        });
        // Reparatur-Notiz zum „neueren“ Scan
        if let Some(b) = self.hist_b.filter(|b| *b < self.hist_scans.len()) {
            if self.hist_note_for != Some(b) {
                self.hist_note = self.hist_scans[b].1.reparatur.clone();
                self.hist_note_for = Some(b);
            }
            ui.horizontal(|ui| {
                ui.label(tr!("Reparatur zum Scan vom {a}:", a = self.hist_scans[b].1.created));
                ui.add_sized([300.0, 20.0], egui::TextEdit::singleline(&mut self.hist_note).hint_text(tr!("z. B. Zündspule Zyl. 3 getauscht, 45 €")));
                if ui.button("💾").on_hover_text(tr!("Notiz speichern")).clicked() {
                    let path = self.hist_scans[b].0.clone();
                    match ecu_werkbank::history::set_repair_note(&path, &self.hist_note) {
                        Ok(()) => {
                            self.status = tr!("Reparatur-Notiz gespeichert.");
                            self.hist_scans[b].1.reparatur = self.hist_note.trim().to_string();
                        }
                        Err(e) => self.status = format!("{e:#}"),
                    }
                }
            });
        }
        // Abdeckung des „neueren“ Scans: was gelesen wurde, was offen blieb
        if let Some(b) = self.hist_b.filter(|b| *b < self.hist_scans.len()) {
            let (pfad, r) = &self.hist_scans[b];
            let offen = r.offen();
            let mut starten = false;
            ui.horizontal_wrapped(|ui| {
                let farbe = if offen > 0 { stufe_color(Stufe::Hinweis) } else { ui.visuals().weak_text_color() };
                ui.colored_label(farbe, tr!("Abdeckung: {a}", a = r.abdeckung_kurz()));
                if offen > 0 {
                    starten = ui
                        .button(tr!("🔁 Offene erneut prüfen ({a})", a = offen))
                        .on_hover_text(tr!("Fragt nur die offenen Steuergeräte erneut ab und ergänzt diesen Scan. Nur am selben Auto (Fahrgestellnummer wird geprüft)."))
                        .clicked();
                }
                if ui
                    .button(tr!("🕶 Anonym teilen …"))
                    .on_hover_text(tr!("Diesen Scan als Text ohne Fahrgestellnummer, Kennzeichen, Notizen und Seriennummern — für Forum oder Support. Mit Vorschau."))
                    .clicked()
                {
                    let e = ecu_werkbank::anonym::scan(r, &ecu_werkbank::anonym::bekannt());
                    self.anonym = Some((tr!("Scan vom {a}", a = r.created), "scan-anonym.txt".into(), e));
                }
            });
            for (t, z) in r.abdeckung().into_iter().filter(|(_, z)| *z != ecu_werkbank::report::Abdeckung::Gelesen) {
                ui.weak(format!("   {}  —  {}", t.trim(), z.text()));
            }
            for (d, t) in &r.nachgeholt {
                ui.weak(tr!("   Ergänzt am {d}: {t}", d = d, t = t));
            }
            if starten {
                let (pfad, r) = (pfad.clone(), r.clone());
                self.hist_nachholen(pfad, r);
            }
            // eigener Befund: welche Namen die Datenbank für die identifizierten Geräte kennt
            let offen = egui::CollapsingHeader::new(tr!("📚 Datenabdeckung: Namen aus der Datenbank je Steuergerät"))
                .id_source("hist_datenabdeckung")
                .show(ui, |ui| {
                    self.hist_datenabdeckung_fuer(b);
                    match &self.hist_datenabdeckung {
                        Some((_, Ok(a))) => {
                            use ecu_werkbank::db::datenabdeckung::Stand;
                            ui.label(a.kurz());
                            ui.weak(tr!("Messwertfelder, Anpassungskanäle und Codierbeschreibungen mit ihrer Quelle — unabhängig davon, welche Steuergeräte geantwortet haben (Scan-Abdeckung oben)."));
                            for g in &a.geraete {
                                let farbe = match g.stand {
                                    Stand::Vorhanden => stufe_color(Stufe::Gut),
                                    Stand::Teilweise | Stand::Keine => ui.visuals().text_color(),
                                    Stand::Mehrdeutig | Stand::Unbekannt => stufe_color(Stufe::Hinweis),
                                };
                                let z = g.zeilen();
                                ui.colored_label(farbe, &z[0]);
                                for zeile in &z[1..] {
                                    ui.add(egui::Label::new(egui::RichText::new(zeile).monospace().weak()).wrap());
                                }
                            }
                        }
                        Some((_, Err(e))) => {
                            ui.colored_label(stufe_color(Stufe::Hinweis), e);
                        }
                        None => {}
                    }
                    if matches!(&self.hist_datenabdeckung, Some((_, Ok(_)))) {
                        let fuer_diesen = self.hist_labelauftrag.as_ref().is_some_and(|(p, _, _)| Some(p) == self.hist_scans.get(b).map(|(p, _)| p));
                        if !fuer_diesen {
                            self.hist_labelauftrag = None;
                            if ui.button(tr!("📤 Labelauftrag exportieren …")).on_hover_text(tr!("Fehlende Namen eindeutig identifizierter Steuergeräte als Auftrag für den Konverter speichern.")).clicked() {
                                self.hist_labelauftrag_vorbereiten(b);
                            }
                        }
                        self.ui_labelauftrag(ui);
                    }
                });
            if offen.fully_closed() {
                // beim nächsten Öffnen neu bestimmen (Datenbank kann sich geändert haben)
                self.hist_datenabdeckung = None;
                self.hist_labelauftrag = None;
            }
        }
        let (Some(a), Some(b)) = (self.hist_a, self.hist_b) else { return };
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        if a == b {
            ui.weak(tr!("Zum Vergleich zwei verschiedene Scans wählen."));
            return;
        }
        let earlier: Vec<_> = self.hist_scans[..a].iter().map(|(_, r)| r.clone()).collect();
        let (old, new) = (&self.hist_scans[a].1, &self.hist_scans[b].1);
        let cmp = history::Comparison { since: old.created.clone(), diff: history::diff(old, new, &earlier) };
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong(format!("{}  bis  {}", old.created, new.created));
            if ui.button(tr!("📄 PDF mit diesem Vergleich…")).clicked() {
                let mut r = new.clone();
                r.comparison = Some(cmp.clone());
                let target = ecu_werkbank::vehicle::load(&self.hist_vehicle)
                    .and_then(|v| v.sub("berichte").ok())
                    .map(|d| d.join(ecu_werkbank::vehicle::stamped("vergleich", "pdf")));
                if let Some(p) = target {
                    match r.save(&p) {
                        Ok(()) => {
                            self.status = tr!("PDF gespeichert: {a}", a = p.display());
                            self.pdf_last = Some(p);
                        }
                        Err(e) => self.status = tr!("PDF-Fehler: {e}", e = format!("{:#}", e)),
                    }
                }
            }
        });
        self.ui_trends(ui);
        egui::ScrollArea::vertical().id_source("histdiff").show(ui, |ui| {
            if cmp.diff.is_empty() {
                ui.label(tr!("Keine Fehler – weder im älteren noch im neueren Scan."));
            }
            let red = egui::Color32::from_rgb(230, 110, 90);
            let green = egui::Color32::from_rgb(90, 190, 110);
            for (label, items, color) in [
                (tr!("Neu"), &cmp.diff.new, red),
                (tr!("Behoben"), &cmp.diff.gone, green),
                (tr!("Weiterhin vorhanden"), &cmp.diff.still, egui::Color32::GRAY),
                (tr!("Nicht nachgeprüft (Steuergerät nicht lesbar)"), &cmp.diff.ungeprueft, egui::Color32::from_rgb(220, 170, 60)),
            ] {
                if items.is_empty() {
                    continue;
                }
                ui.add_space(4.0);
                ui.colored_label(color, egui::RichText::new(format!("{label} ({})", items.len())).strong());
                let model = ecu_werkbank::vehicle::load(&self.hist_vehicle).map(|v| v.bezeichnung).unwrap_or_default();
                for (i, it) in items.iter().enumerate() {
                    let rec = if it.recurring { "  (wiederkehrend)" } else { "" };
                    ui.horizontal(|ui| {
                        let km = it.km.as_ref().map(|k| tr!("  · gespeichert bei {a}", a = k)).unwrap_or_default();
                        ui.label(format!("   {}  {}   —  {}{rec}{km}", it.code, it.text, it.module));
                        if ui.small_button("🔎").on_hover_text(tr!("im Internet nachschlagen")).clicked() {
                            open_code_search(&it.code, &model, &mut self.status);
                        }
                    });
                    umgebung_zeigen(ui, ("hist_umg", label.as_str(), i), &it.umgebung);
                }
            }
        });
    }
}

impl App {
    /// Fenster „Anonym teilen“: was ersetzt wurde, der fertige Text, Kopieren/Speichern.
    pub(super) fn ui_anonym(&mut self, ctx: &egui::Context) {
        let Some((titel, dateiname, e)) = &self.anonym else { return };
        let mut offen = true;
        let mut andere = false;
        let mut meldung = None;
        egui::Window::new(tr!("🕶 Anonym teilen"))
            .open(&mut offen)
            .default_width(640.0)
            .default_height(560.0)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.strong(titel);
                ui.label(tr!("Für Forum oder Support: Fahrgestellnummer (laufende Nummer), Kennzeichen, Notizen, Seriennummern, Werkstattdaten und Benutzernamen in Pfaden werden ersetzt. Teilenummern, Fehlercodes, Messwerte und km bleiben."));
                ui.add_space(4.0);
                ui.strong(tr!("Ersetzt wird:"));
                for z in e.vorschau() {
                    ui.label(format!("  {z}"));
                }
                ui.colored_label(stufe_color(Stufe::Hinweis), tr!("Bitte vor dem Weitergeben selbst durchlesen — Namen oder Telefonnummern in freiem Text erkennt das Programm nicht immer."));
                ui.separator();
                egui::ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(&e.text).monospace().size(11.0)).wrap_mode(egui::TextWrapMode::Extend));
                });
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr!("📋 Kopieren")).clicked() {
                        ui.output_mut(|o| o.copied_text = e.text.clone());
                        meldung = Some(tr!("Anonymisierter Text in der Zwischenablage."));
                    }
                    if ui.button(tr!("💾 Speichern …")).clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter(tr!("Textdateien"), &["txt"]).set_file_name(dateiname).save_file() {
                            meldung = Some(match std::fs::write(&p, &e.text) {
                                Ok(()) => tr!("Anonymisiert gespeichert: {a} — bitte vor dem Weitergeben noch einmal durchlesen.", a = p.display()),
                                Err(err) => format!("{err:#}"),
                            });
                        }
                    }
                    if ui
                        .button(tr!("📄 Andere Textdatei …"))
                        .on_hover_text(tr!("Ein Protokoll, eine CSV-Aufzeichnung oder einen Text-Bericht genauso bereinigen."))
                        .clicked()
                    {
                        andere = true;
                    }
                });
            });
        if andere {
            if let Some(p) = rfd::FileDialog::new().add_filter(tr!("Textdateien"), &["txt", "csv", "log", "asc", "toml", "json"]).pick_file() {
                match ecu_werkbank::anonym::datei(&p, &ecu_werkbank::anonym::bekannt()) {
                    Ok(e) => {
                        let stamm = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                        let endung = p.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "txt".into());
                        let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                        self.anonym = Some((name, format!("{stamm}-anonym.{endung}"), e));
                    }
                    Err(err) => meldung = Some(format!("{err:#}")),
                }
            }
        }
        if let Some(m) = meldung {
            self.status = m;
        }
        if !offen {
            self.anonym = None;
        }
    }
}


/// Eingriffsprotokoll: wer hat wann was geschrieben; gesperrte Versuche in Rot.
fn eingriffe_anzeigen(ui: &mut egui::Ui, eingriffe: &[ecu_werkbank::rechte::protokoll::Eintrag]) {
    if eingriffe.is_empty() {
        return;
    }
    egui::CollapsingHeader::new(tr!("Eingriffe ({a})", a = eingriffe.len())).id_source("histeingriffe").default_open(true).show(ui, |ui| {
        egui::ScrollArea::vertical().id_source("histeingriffe_liste").max_height(200.0).show(ui, |ui| {
            egui::Grid::new("histeingriffe_tab").striped(true).spacing([14.0, 2.0]).show(ui, |ui| {
                for h in [tr!("Zeit"), tr!("Name"), tr!("Eingriff"), tr!("Ergebnis")] {
                    ui.strong(h);
                }
                ui.end_row();
                for e in eingriffe {
                    let farbe = if e.gesperrt() { Some(stufe_color(Stufe::Warnung)) } else { None };
                    let zelle = |ui: &mut egui::Ui, t: String| match farbe {
                        Some(c) => ui.colored_label(c, t),
                        None => ui.label(t),
                    };
                    zelle(ui, e.anzeige.clone());
                    zelle(ui, format!("{} · {}", e.name, e.stufe.name()));
                    zelle(ui, e.beschreibung());
                    zelle(ui, e.ergebnis.clone());
                    ui.end_row();
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hintergrund::tests::testumgebung;
    use ecu_werkbank::db::eigen::mit_db;
    use ecu_werkbank::report::{ModuleReport, ScanReport};

    /// Datenabdeckung in der Historie: zum gewählten Scan, mit Quelle; eigener Befund
    /// neben der Scan-Abdeckung; ein Bild der Seite läuft durch.
    #[test]
    fn datenabdeckung_in_der_historie() {
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-abdeckung-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let paket = ecu_werkbank::db::paket::Datenpaket::aus_text(
            "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\n[[hersteller.steuergeraet]]\nadresse = 0x09\nname = \"Bordnetz\"\nteilenummer = \"9Z9937085E\"\nanpassung = [{ kanal = 3, name = \"Kanal Syn\" }]\n",
            false,
        )
        .unwrap();
        mit_db(|d| d.paket_importieren(&paket, ecu_werkbank::db::QuellArt::User).map(|_| ())).unwrap();
        let v = ecu_werkbank::vehicle::create("T-ABD 1", "", "Demo").unwrap();
        let m = |adr: u16, ident: &str| ModuleReport { protocol: "TP 2.0".into(), address: Some(adr), name: "SG".into(), can: String::new(), ident: vec![ident.into()], vin: None, dtcs: Some(Vec::new()) };
        let mut r = ScanReport { created: "10.12.2026 12:00".into(), timestamp: 1, modules: vec![m(0x20, "9Z9937085E  0010"), m(0x01, "Motor")], ..Default::default() };
        r.vehicle = v.key.clone();
        ecu_werkbank::history::save(&r).unwrap();
        let mut app = App::new();
        app.set_active_vehicle(Some(v.key.clone()));
        app.hist_refresh();
        let b = app.hist_b.expect("ein Scan");
        app.hist_datenabdeckung_fuer(b);
        let a = match &app.hist_datenabdeckung {
            Some((_, Ok(a))) => a.clone(),
            x => panic!("{x:?}"),
        };
        assert_eq!(a.geraete.len(), 2);
        assert!(a.geraete[0].zeilen().iter().any(|z| z.contains("Syn-Paket 1")), "{:?}", a.geraete[0].zeilen());
        assert_eq!(a.geraete[1].stand, ecu_werkbank::db::datenabdeckung::Stand::Unbekannt);
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.ui_historie(ui));
        });
        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }

    /// Attrappe des Konverters (der echte liegt in einem eigenen Projekt): liest den
    /// Auftrag, sucht die Labeldatei im synthetischen Klartext-Katalog (vollständiger
    /// Pfad, sonst eindeutiger Dateiname nach Teilenummer), wertet die Zeilen mit
    /// demselben Parser aus und schreibt ein gewöhnliches lokales Datenpaket nur mit
    /// den gewünschten Kategorien.
    fn konverter_attrappe(auftrag: &str, katalog: &[(&str, &[&str])]) -> String {
        use ecu_werkbank::db::labelauftrag::{Fehlend, Labelauftrag};
        let a = Labelauftrag::lesen(auftrag).unwrap();
        let mut t = format!("[quelle]\nname = \"Labelnachtrag (Konverter)\"\nnur_lokal = true\n[[hersteller]]\nname = \"{}\"\n", a.hersteller.as_deref().unwrap_or("Volkswagen"));
        for g in &a.steuergeraet {
            let datei = match &g.labeldatei {
                Some(l) => katalog.iter().find(|(p, _)| p.ends_with(l.as_str())),
                None => {
                    let muster = format!("{}-{}-{}.clb", &g.teilenummer[..3], &g.teilenummer[3..6], &g.teilenummer[6..9]);
                    let v: Vec<_> = katalog.iter().filter(|(p, _)| p.ends_with(&muster)).collect();
                    (v.len() == 1).then(|| v[0])
                }
            };
            let Some((pfad, zeilen)) = datei else { continue };
            let n = ecu_werkbank::db::rohlabels::auswerten(&zeilen.iter().map(|z| z.to_string()).collect::<Vec<_>>());
            t += &format!("[[hersteller.steuergeraet]]\nadresse = {}\nname = \"{}\"\nteilenummer = \"{}\"\n", g.adresse, g.teilenummer, g.teilenummer);
            if g.fehlend.contains(&Fehlend::Anpassung) {
                t += &format!("anpassung = [{}]\n", n.kanaele.iter().map(|(k, v)| format!("{{ kanal = {k}, name = \"{v}\" }}")).collect::<Vec<_>>().join(", "));
            }
            if g.fehlend.contains(&Fehlend::Codierung) {
                t += &format!(
                    "codierung = [{}]\n",
                    n.codierung.iter().map(|((b, x), v)| match x { Some(x) => format!("{{ byte = {b}, bit = {x}, name = \"{v}\" }}"), None => format!("{{ byte = {b}, name = \"{v}\" }}") }).collect::<Vec<_>>().join(", ")
                );
            }
            if g.fehlend.contains(&Fehlend::Messwertfelder) {
                t += &format!(
                    "[hersteller.steuergeraet.diagnosereferenz]\nmesswertfelder = [{}]\n",
                    n.felder.iter().map(|((b, f), v)| format!("{{ block = {b}, feld = {f}, name = \"{v}\", labeldatei = \"{pfad}\" }}")).collect::<Vec<_>>().join(", ")
                );
            }
        }
        t
    }

    /// Ganzer Ablauf mit synthetischen Dateien: Datenabdeckung öffnen, Labelauftrag
    /// erzeugen, Katalog im Konverter (Attrappe) auswerten, erzeugte TOML in der
    /// Vorschau prüfen, nach einer Änderung der Datenbank neu vergleichen,
    /// übernehmen und die aktualisierte Datenabdeckung kontrollieren.
    #[test]
    fn labelauftrag_ganzer_ablauf() {
        use ecu_werkbank::db::datenabdeckung::Stand;
        use ecu_werkbank::db::importvergleich::Kategorie;
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-labelauftrag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::fs::create_dir_all(&wurzel).unwrap();
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let paket = ecu_werkbank::db::paket::Datenpaket::aus_text(
            "[quelle]\nname = \"Syn-Paket\"\n[[hersteller]]\nname = \"Volkswagen\"\nwmi = [\"WVW\"]\n[[hersteller.steuergeraet]]\nadresse = 0x19\nname = \"Gateway\"\nteilenummer = \"9Z9907530AA\"\nprotokoll = \"TP20\"\nanpassung = [{ kanal = 3, name = \"Kanal Syn\" }]\n",
            false,
        )
        .unwrap();
        mit_db(|d| d.paket_importieren(&paket, ecu_werkbank::db::QuellArt::User).map(|_| ())).unwrap();
        let v = ecu_werkbank::vehicle::create("T-LA 1", "", "Demo").unwrap();
        let m = |p: &str, adr: u16, name: &str, ident: &[&str]| ModuleReport { protocol: p.into(), address: Some(adr), name: name.into(), can: String::new(), ident: ident.iter().map(|s| s.to_string()).collect(), vin: None, dtcs: Some(Vec::new()) };
        let mut r = ScanReport {
            created: "11.12.2026 09:00".into(),
            timestamp: 1,
            vin: Some("WVWZZZ1KZ9W000042".into()),
            note: "Notiz bleibt privat".into(),
            modules: vec![
                m("Import", 0x19, "Gateway", &["9Z9907530AA", "Labeldatei DRV\\9Z9-907-530-V2.clb"]),
                m("UDS", 0x46, "Komfort", &["9Z9959433  0010"]),
                m("UDS", 0x47, "Komfort 2", &["9Z9959433  0010"]),
                m("UDS", 0x44, "Lenkhilfe", &["Lenkung"]),
            ],
            ..Default::default()
        };
        r.vehicle = v.key.clone();
        ecu_werkbank::history::save(&r).unwrap();
        let mut app = App::new();
        app.set_active_vehicle(Some(v.key.clone()));
        app.hist_refresh();
        let b = app.hist_b.expect("ein Scan");

        // 1. Datenabdeckung öffnen, Auftrag vorbereiten: drei passende, Lenkhilfe übersprungen
        app.hist_labelauftrag_vorbereiten(b);
        let (_, vorschlag, auswahl) = app.hist_labelauftrag.as_ref().unwrap();
        let vorschlag = vorschlag.as_ref().unwrap().clone();
        assert_eq!(auswahl, &vec![true, true, true, false]);
        assert!(vorschlag.kandidaten[3].ausschluss.is_some());
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.ui_labelauftrag(ui));
        });
        // nur ein Gerät gewählt: nur das im Auftrag; dann alle passenden
        app.hist_labelauftrag.as_mut().unwrap().2 = vec![false, false, true, false];
        let auftrag_datei = wurzel.join("auftrag.toml");
        assert_eq!(app.hist_labelauftrag_speichern(&auftrag_datei).unwrap(), 1);
        assert!(std::fs::read_to_string(&auftrag_datei).unwrap().contains("adresse = 71"));
        app.hist_labelauftrag.as_mut().unwrap().2 = vec![true, true, true, false];
        assert_eq!(app.hist_labelauftrag_speichern(&auftrag_datei).unwrap(), 3);
        let auftrag = std::fs::read_to_string(&auftrag_datei).unwrap();
        for privat in ["WVWZZZ", "T-LA", "Notiz", "Gateway", wurzel.to_str().unwrap()] {
            assert!(!auftrag.contains(privat), "{privat} im Auftrag:\n{auftrag}");
        }
        assert!(auftrag.contains("labeldatei = \"DRV/9Z9-907-530-V2.clb\""), "{auftrag}");

        // 2. Konverter (Attrappe) mit synthetischem Klartext-Katalog
        let katalog: &[(&str, &[&str])] = &[
            ("Labels/DRV/9Z9-907-530-V2.clb", &["001,1,Syn Drehzahl", "LC,00,1,Syn Bit", "A005,0,Nicht verlangt"]),
            ("Labels/DRV/9Z9-959-433.clb", &["A003,0,Syn Kanal", "LC,01,0,Syn Byte Bit"]),
        ];
        let nachtrag = wurzel.join("nachtrag.toml");
        std::fs::write(&nachtrag, konverter_attrappe(&auftrag, katalog)).unwrap();

        // 3. Vorschau des erzeugten Pakets: neue Namen je Steuergerät
        app.db_dateien_importieren(vec![nachtrag.clone()]);
        app.dbs.auftrag.take().unwrap().rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap()(&mut app);
        let s = app.dbs.vorschau.clone().expect("Vorschau");
        let vg = s.dateien[0].1.as_ref().unwrap().vergleich.clone().unwrap().unwrap();
        assert_eq!(vg.geraete.len(), 3, "{vg:#?}");
        let gw = vg.geraete.iter().find(|g| g.identitaet.adresse == Some(0x19)).unwrap();
        assert_eq!((gw.zaehlung(Kategorie::Messwertfeld), gw.zaehlung(Kategorie::Codierung), gw.zaehlung(Kategorie::Anpassung)), ([1, 0, 0], [1, 0, 0], [0, 0, 0]));
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.ui_datenbank(ui));
        });

        // 4. Datenbank nach der Vorschau geändert: nichts übernommen, Vorschau neu
        let eigen = ecu_werkbank::labels::LabelFile::parse("[ecu]\naddress = 0x46\nname = \"Komfort\"\npart = \"9Z9959433\"\n[[adaptation]]\nchannel = 3\nname = \"Eigener Kanal\"\n").unwrap();
        mit_db(|d| d.label_speichern(None, &eigen).map(|_| ())).unwrap();
        let s = app.dbs.vorschau.take().unwrap();
        app.db_dateien_uebernehmen(s);
        app.dbs.auftrag.take().unwrap().rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap()(&mut app);
        assert!(app.dbs.meldungen[0].contains("seit der Vorschau geändert"), "{:?}", app.dbs.meldungen);
        app.dbs.auftrag.take().expect("neue Vorschau läuft").rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap()(&mut app);
        let s = app.dbs.vorschau.take().expect("neue Vorschau");
        let vg = s.dateien[0].1.as_ref().unwrap().vergleich.clone().unwrap().unwrap();
        let k46 = vg.geraete.iter().find(|g| g.identitaet.adresse == Some(0x46)).unwrap();
        assert_eq!(k46.sicht_zaehlung(Kategorie::Anpassung), [0, 0, 0], "eigener Kanal geht vor: {k46:#?}");

        // 5. übernehmen, Datenabdeckung neu: nichts fehlt mehr
        app.db_dateien_uebernehmen(s);
        app.dbs.auftrag.take().unwrap().rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap()(&mut app);
        assert!(app.dbs.meldungen.iter().all(|m| m.starts_with('✓')), "{:?}", app.dbs.meldungen);
        app.hist_datenabdeckung = None;
        app.hist_datenabdeckung_fuer(b);
        let a = match &app.hist_datenabdeckung {
            Some((_, Ok(a))) => a.clone(),
            x => panic!("{x:?}"),
        };
        assert_eq!(a.geraete[0].stand, Stand::Vorhanden, "{:?}", a.geraete[0]);
        app.hist_labelauftrag_vorbereiten(b);
        let v = app.hist_labelauftrag.as_ref().unwrap().1.as_ref().unwrap();
        assert!(v.passende().is_empty(), "{:#?}", v.kandidaten);
        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }
}
