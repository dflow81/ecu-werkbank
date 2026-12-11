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
                });
            if offen.fully_closed() {
                // beim nächsten Öffnen neu bestimmen (Datenbank kann sich geändert haben)
                self.hist_datenabdeckung = None;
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
}
