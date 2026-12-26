//! GUI: Scope — Live-Grafik mit mehreren Kurven

use super::*;

impl App {
    pub(super) fn scope_start_stop(&mut self) {
        self.scope_running = !self.scope_running;
        if self.scope_running {
            self.scope_file = None;
            for s in &mut self.scope_series {
                s.points.clear();
                s.error = None;
            }
            self.scope_series.retain(|s| s.kind != ChanKind::File);
            self.scope_ereignisse.clear();
            self.scope_ereignis_offen.clear();
            self.scope_vergleich = None;
            self.scope_start = std::time::Instant::now();
            self.scope_last = std::time::Instant::now() - std::time::Duration::from_secs(10);
        } else {
            self.scope_kwp_ch.clear();
            // zuletzt gesetzte Marker nicht verlieren: eigene Zeile nur mit dem Ereignis
            if let (Some(l), false) = (self.scope_csv.as_mut(), self.scope_ereignis_offen.is_empty()) {
                let t = self.scope_start.elapsed().as_secs_f64();
                let _ = l.write_at(t, &[(ecu_werkbank::csvlog::EREIGNIS.into(), self.scope_ereignis_offen.join(ecu_werkbank::csvlog::EREIGNIS_TRENNER))]);
            }
            self.scope_ereignis_offen.clear();
            if let Some(l) = self.scope_csv.take() {
                self.status = tr!("CSV gespeichert: {a} Zeile(n) in {b}", a = l.rows(), b = l.path().display());
            }
        }
        // Handy: Marker-Knöpfe nur bei laufender Messung
        let status = self.status.clone();
        self.web_update();
        self.status = status;
    }

    /// Bekannte ältere Steuergeräte (TP 2.0): aus der Suche und dem letzten Scan des Fahrzeugs.
    pub(super) fn tp20_bekannte(&mut self) -> Vec<(u8, String)> {
        if let Some((t, l)) = &self.tp20_bekannt {
            if t.elapsed() < std::time::Duration::from_secs(5) {
                return l.clone();
            }
        }
        let mut l: Vec<(u8, String)> = self.tp_found.iter().map(|f| (f.address, f.name.clone())).collect();
        if let Some(k) = self.active_vehicle.as_deref() {
            if let Some((_, r)) = ecu_werkbank::history::letzter(k) {
                for m in r.modules.iter().filter(|m| m.protocol == "TP 2.0") {
                    if let Some(a) = m.address.and_then(|a| u8::try_from(a).ok()) {
                        if !l.iter().any(|(x, _)| *x == a) {
                            l.push((a, m.name.clone()));
                        }
                    }
                }
            }
        }
        l.sort_by_key(|(a, _)| *a);
        self.tp20_bekannt = Some((std::time::Instant::now(), l.clone()));
        l
    }

    /// Bekannte UDS-Steuergeräte (TX, RX, Name): aus dem laufenden Scan dieser
    /// Sitzung ([`App::scan_results`], ohne Namen — die Suche liest sie nicht
    /// einzeln aus) und dem letzten vollständigen Scan des Fahrzeugs (liefert
    /// die Namen, auch für Geräte, die diese Sitzung noch nicht gefunden hat)
    /// — wie [`Self::tp20_bekannte`] für TP 2.0.
    pub(super) fn uds_bekannte(&mut self) -> Vec<(u16, u16, String)> {
        if let Some((t, l)) = &self.uds_bekannt {
            if t.elapsed() < std::time::Duration::from_secs(5) {
                return l.clone();
            }
        }
        let hist: Vec<(u16, u16, String)> = self
            .active_vehicle
            .as_deref()
            .and_then(ecu_werkbank::history::letzter)
            .map(|(_, r)| r.modules.iter().filter(|m| m.protocol == "UDS").filter_map(|m| uds_tx_rx(&m.can).map(|(tx, rx)| (tx, rx, m.name.clone()))).collect())
            .unwrap_or_default();
        let mut l: Vec<(u16, u16, String)> =
            self.scan_results.iter().map(|&(tx, rx)| (tx, rx, hist.iter().find(|(t, _, _)| *t == tx).map(|(_, _, n)| n.clone()).unwrap_or_default())).collect();
        for (tx, rx, name) in hist {
            if !l.iter().any(|(x, _, _)| *x == tx) {
                l.push((tx, rx, name));
            }
        }
        l.sort_by_key(|(tx, _, _)| *tx);
        self.uds_bekannt = Some((std::time::Instant::now(), l.clone()));
        l
    }

    /// Lesbarer Name einer Messwertblock-Kurve: Steuergerät · Block · eigener
    /// Feldname (sonst Blockname/„~Art“ und Feldnummer).
    pub(super) fn kwp_kanal_name(&mut self, addr: u8, block: u8, field: usize, art: Option<&str>) -> String {
        let geraet = self.tp20_bekannte().into_iter().find(|(a, _)| *a == addr).map(|(_, n)| n).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("{addr:#04x}"));
        let feld = field as u8 + 1;
        match self.mw_texte.name(addr, block, feld) {
            Some(t) => format!("{geraet} · {block:03} {t}"),
            None => {
                let blockname = self.mw_texte.block(addr, block).map(|b| format!(" {b}")).unwrap_or_default();
                let art = art.map(|a| format!(" ~{a}")).unwrap_or_default();
                format!("{geraet} · {block:03}{blockname} · {}{feld}{art}", tr!("Feld "))
            }
        }
    }

    /// Automatisch vergebene Kurvennamen der Messwertblöcke auffrischen: neue
    /// eigene Namen (Seite „Eigene Namen“ oder ✏) bzw. Datenbank-Namen kommen
    /// dazu; fällt ein Name weg (Quelle entfernt, anderes Gerät), gilt wieder die
    /// Standardbeschriftung „Feld n ~Art“. Vom Nutzer benannte Kurven und Kurven
    /// aus gespeicherten Ansichten oder CSV-Dateien bleiben, wie sie sind.
    pub(super) fn scope_namen_auffrischen(&mut self) {
        let kanaele: Vec<Option<(u8, u8, usize, Option<&'static str>)>> = self
            .scope_series
            .iter()
            .map(|s| match (&s.kind, s.name_auto) {
                (ChanKind::Kwp { addr, block, field }, Some(art)) => Some((*addr, *block, *field, art)),
                _ => None,
            })
            .collect();
        let neu: Vec<Option<String>> = kanaele.into_iter().map(|k| k.map(|(addr, block, field, art)| self.kwp_kanal_name(addr, block, field, art))).collect();
        for (s, n) in self.scope_series.iter_mut().zip(neu) {
            if let Some(n) = n {
                if s.name != n {
                    s.name = n;
                }
            }
        }
    }

    /// Eine UDS-Kennung (DID) als Kurve hinzufügen — übersprungen, wenn sie
    /// schon in der Grafik ist.
    pub(super) fn scope_add_did_series(&mut self, tx: u16, rx: u16, did: u16) {
        if self.scope_series.iter().any(|s| matches!(s.kind, ChanKind::Did { tx: t, did: d, .. } if t == tx && d == did)) {
            self.status = tr!("Kennung {a} ist schon in der Grafik.", a = format!("{did:#06x}"));
            return;
        }
        let eigen = ecu_werkbank::kennungstexte::alle().get(&ecu_werkbank::kennungstexte::schluessel(tx, did)).cloned();
        let (n, u) = self
            .db
            .measuring_fuer(None, Some(tx), did)
            .map(|m| (eigen.clone().unwrap_or_else(|| m.name.clone()), m.unit.clone()))
            .or_else(|| eigen.map(|n| (n, String::new())))
            .unwrap_or_else(|| (format!("DID {did:#06x}"), String::new()));
        self.scope_series.push(Series::new(&n, &u, ChanKind::Did { tx, rx, did }));
        self.status = tr!("{a} zur Live-Grafik hinzugefügt.", a = n);
    }

    /// Messwertblock als Kurven hinzufügen (Felder werden durch eine erste Abfrage erkannt).
    pub(super) fn scope_add_kwp_block_series(&mut self) {
        let pruefung = (|| -> anyhow::Result<(u8, u8)> {
            let addr = parse_hex(&self.scope_add_kwp_addr)
                .filter(|a| (1..=0x7F).contains(a))
                .ok_or_else(|| anyhow::anyhow!(tr!("Adresse ungültig")))? as u8;
            let block: u8 = self.scope_add_kwp_block.trim().parse().map_err(|_| anyhow::anyhow!(tr!("Block ungültig")))?;
            if self.scope_series.iter().any(|s| matches!(s.kind, ChanKind::Kwp { addr: a, block: b, .. } if a == addr && b == block)) {
                anyhow::bail!(tr!("Block {a} ist schon in der Grafik.", a = format!("{:03}", block)));
            }
            Ok((addr, block))
        })();
        let (addr, block) = match pruefung {
            Ok(x) => x,
            Err(e) => {
                self.status = tr!("Messwertblock: {e}", e = format!("{:#}", e));
                return;
            }
        };
        // offenen Kanal der laufenden Aufzeichnung nutzen; sonst neu öffnen
        // (wartet bis ~5 s, falls der Golf-6-Motor TP 2.0 nach OBD kurz sperrt)
        let kanal = self.scope_kwp_ch.remove(&addr);
        let teil_lesen = kanal.is_none() && !self.mw_teile.contains_key(&addr) && self.tp_teilenummer(addr).is_none();
        let be = self.backend();
        self.im_hintergrund(tr!("Messwertblock {a} prüfen", a = format!("{block:03}")), move || {
            // Teilenummer für Feldnamen aus der Fahrzeug-Datenbank (einmal, vor dem Block-Kanal)
            let teil = if teil_lesen { kwp::teilenummer_lesen(&be, addr) } else { None };
            let r = (|| -> anyhow::Result<(Channel, Vec<kwp::BlockValue>)> {
                if let Some(mut ch) = kanal {
                    if let Ok(v) = Kwp::new(&mut ch).read_block(block) {
                        return Ok((ch, v));
                    }
                }
                let mut ch = kwp::open_session(&be, addr)?;
                let v = Kwp::new(&mut ch).read_block(block)?;
                Ok((ch, v))
            })();
            Box::new(move |app: &mut App| match r {
                Ok((ch, values)) => {
                    if app.scope_running {
                        app.scope_kwp_ch.entry(addr).or_insert(ch);
                    }
                    if let Some(t) = teil {
                        app.mw_texte.teilenummer_setzen(addr, &t);
                        app.mw_teile.insert(addr, t);
                    }
                    app.mw_wissen_fuer(addr);
                    let v: Vec<Series> = values
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| !v.is_leer())
                        .map(|(i, v)| {
                            let unit = v.decode().map(|(_, u)| u).unwrap_or("");
                            let art = ecu_werkbank::messwerttexte::art(v.formula);
                            let name = app.kwp_kanal_name(addr, block, i, art);
                            let mut s = Series::new(&name, unit, ChanKind::Kwp { addr, block, field: i });
                            s.name_auto = Some(art);
                            s
                        })
                        .collect();
                    app.status = tr!("{a} Kurve(n) hinzugefügt.", a = v.len());
                    app.scope_series.extend(v);
                }
                Err(e) => app.status = tr!("Messwertblock: {e}", e = format!("{:#}", e)),
            })
        });
    }

    /// Teilenummer eines TP-2.0-Steuergeräts lesen (nur lesen) und damit die
    /// Feldnamen der Fahrzeug-Datenbank holen — für die Blockauswahl.
    fn scope_teilenummer_lesen(&mut self, addr: u8) {
        if self.scope_running {
            self.status = tr!("Erst die laufende Messung stoppen.");
            return;
        }
        let be = self.backend();
        self.im_hintergrund(tr!("Teilenummer {a} lesen", a = format!("{addr:02X}")), move || {
            let teil = kwp::teilenummer_lesen(&be, addr);
            Box::new(move |app: &mut App| match teil {
                Some(t) => {
                    app.mw_texte.teilenummer_setzen(addr, &t);
                    app.mw_teile.insert(addr, t.clone());
                    let n = app.mw_texte.bekannte_bloecke(addr).len();
                    app.status = tr!("Teilenummer {a}: {n} Blöcke mit Namen.", a = t, n = n);
                }
                None => app.status = tr!("Teilenummer von {a} nicht lesbar (Zündung an? TP 2.0?).", a = format!("{addr:02X}")),
            })
        });
    }

    /// Aufzeichnung (CSV) als Kurven laden (nicht während einer Messung).
    pub(super) fn scope_csv_laden(&mut self, p: &std::path::Path) {
        if self.scope_running {
            self.status = tr!("Erst die laufende Messung stoppen.");
            return;
        }
        match read_csv_series(p) {
            Ok(v) => {
                self.scope_ereignisse = ecu_werkbank::csvlog::read_ereignisse(p).unwrap_or_default();
                self.status = tr!("{a} Kurve(n) aus {b} geladen.", a = v.len(), b = p.display());
                if !self.scope_ereignisse.is_empty() {
                    self.status.push_str(&tr!(" {a} Ereignis(se) markiert.", a = self.scope_ereignisse.len()));
                }
                self.scope_series = v;
                self.scope_file = Some(p.display().to_string());
                self.scope_vergleich = None;
                self.scope_window = 0.0;
            }
            Err(e) => self.status = tr!("CSV laden: {e}", e = format!("{:#}", e)),
        }
    }

    /// Ereignis bei laufender Messung markieren (kommt in die nächste CSV-Zeile).
    pub(super) fn scope_ereignis(&mut self, text: &str) {
        let text = text.trim();
        if !self.scope_running || text.is_empty() {
            return;
        }
        let t = self.scope_start.elapsed().as_secs_f64();
        self.scope_ereignisse.push(ecu_werkbank::csvlog::Ereignis { t, text: text.to_string() });
        self.scope_ereignis_offen.push(text.to_string());
        self.status = tr!("Markiert: {a} bei {b} s", a = text, b = ecu_werkbank::csvlog::num(t));
        if self.scope_csv.is_none() {
            self.status.push_str(&tr!(" (nur in der Grafik — für die Datei „⏺ CSV aufzeichnen“ einschalten)"));
        }
    }

    /// Fahrtvergleich beginnen: angezeigte Aufzeichnung (A) und eine zweite Datei (B).
    pub(super) fn scope_vergleich_start(&mut self, b: &std::path::Path) {
        use ecu_werkbank::{csvlog, fahrtvergleich};
        let Some(a) = self.scope_file.clone().map(PathBuf::from).filter(|p| p.is_file()) else {
            self.status = tr!("Erst eine Aufzeichnung laden („📂 CSV laden…“).");
            return;
        };
        let lesen = |p: &std::path::Path| -> anyhow::Result<_> { Ok((p.to_path_buf(), csvlog::read(p)?, csvlog::read_ereignisse(p)?)) };
        match (lesen(&a), lesen(b)) {
            (Ok(a), Ok(b)) => {
                // gleich benanntes Ereignis vorschlagen, sonst die ersten beiden
                let a_wahl = (!a.2.is_empty()).then_some(0);
                let b_wahl = a_wahl
                    .and_then(|i| fahrtvergleich::finden(&b.2, &a.2[i].text))
                    .and_then(|e| b.2.iter().position(|x| x == e))
                    .or((!b.2.is_empty()).then_some(0));
                self.scope_vergleich = Some(FahrtVergleich { a, b, a_wahl, b_wahl });
                self.scope_vergleich_anwenden();
            }
            (Err(e), _) | (_, Err(e)) => self.status = tr!("CSV laden: {e}", e = format!("{e:#}")),
        }
    }

    /// Beide Fahrten am gewählten Ereignis ausrichten und als Kurven zeigen.
    pub(super) fn scope_vergleich_anwenden(&mut self) {
        use ecu_werkbank::fahrtvergleich;
        let Some(v) = &self.scope_vergleich else { return };
        let ta = v.a_wahl.and_then(|i| v.a.2.get(i)).map_or(0.0, |e| e.t);
        let tb = v.b_wahl.and_then(|i| v.b.2.get(i)).map_or(0.0, |e| e.t);
        let cols = fahrtvergleich::ueberlagern(&v.a.1, ta, &v.b.1, tb);
        if cols.is_empty() {
            self.status = tr!("Die beiden Aufzeichnungen haben keine gemeinsamen Messwerte (gleicher Name und Einheit).");
            return;
        }
        let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        self.scope_ereignisse = fahrtvergleich::ereignisse_ueberlagern(&v.a.2, ta, &v.b.2, tb);
        self.status = tr!("Vergleich: {a} gemeinsame Messwerte, ausgerichtet bei t = 0.", a = cols.len() / 2);
        self.scope_file = Some(tr!("Vergleich A: {a}, B: {b}", a = name(&v.a.0), b = name(&v.b.0)));
        self.scope_series = series_aus(cols);
        self.scope_window = 0.0;
    }

    /// Bedienung des Fahrtvergleichs (Ereignis je Fahrt wählen).
    fn ui_vergleich(&mut self, ui: &mut egui::Ui) {
        let Some(v) = &mut self.scope_vergleich else { return };
        let mut neu = false;
        let mut ende = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(tr!("Fahrtvergleich — ausrichten an:"));
            let text = |ev: &[ecu_werkbank::csvlog::Ereignis], w: Option<usize>| match w.and_then(|i| ev.get(i)) {
                Some(e) => format!("{} ({} s)", e.text, ecu_werkbank::csvlog::num(e.t)),
                None => tr!("Beginn"),
            };
            for (kennung, (pfad, _, ev), wahl) in [("A", &v.a, &mut v.a_wahl), ("B", &v.b, &mut v.b_wahl)] {
                let datei = pfad.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                ui.label(format!("{kennung}:")).on_hover_text(datei);
                egui::ComboBox::from_id_source(("vergleich", kennung)).selected_text(text(ev, *wahl)).width(180.0).show_ui(ui, |ui| {
                    neu |= ui.selectable_value(wahl, None, tr!("Beginn")).clicked();
                    for (i, e) in ev.iter().enumerate() {
                        neu |= ui.selectable_value(wahl, Some(i), format!("{} ({} s)", e.text, ecu_werkbank::csvlog::num(e.t))).clicked();
                    }
                });
            }
            ende = ui.button(tr!("✖ Vergleich beenden")).clicked();
        });
        if neu {
            self.scope_vergleich_anwenden();
        }
        if ende {
            if let Some(v) = self.scope_vergleich.take() {
                self.scope_csv_laden(&v.a.0);
            }
        }
    }

    pub(super) fn poll_scope(&mut self, ctx: &egui::Context) {
        self.trip_check(ctx);
        if !self.scope_running {
            return;
        }
        // Sollwerte einmalig zuordnen
        for s in self.scope_series.iter_mut().filter(|s| !s.soll_checked) {
            s.soll_checked = true;
            let einheit = s.unit.clone();
            s.soll = match s.kind {
                ChanKind::Obd(pid) => self.db.sollwert("obd", None, u16::from(pid), None),
                ChanKind::Kwp { addr, block, field } => self
                    .db
                    .sollwert("kwp", Some(u16::from(addr)), u16::from(block), Some(field as u8 + 1))
                    .or_else(|| self.mw_texte.db_soll(addr, block, field as u8 + 1, &einheit).and_then(|s| s.immer())),
                ChanKind::Did { did, .. } => self.db.sollwert("uds", None, did, None),
                ChanKind::Can { .. } | ChanKind::File => None,
            };
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
        if self.scope_last.elapsed() < std::time::Duration::from_millis(self.scope_interval_ms) {
            return;
        }
        let text = tr!("Scope messen");
        if self.bus.wartend.contains(&text) {
            return; // letzter Takt noch unterwegs (langsames Steuergerät)
        }
        self.scope_last = std::time::Instant::now();
        let t = self.scope_start.elapsed().as_secs_f64();
        let be = self.backend();
        self.scope_can_signale(t);

        // Was gelesen werden soll — die Bus-Arbeit läuft danach im Hintergrund.
        let mut blocks: Vec<(u8, u8)> = self
            .scope_series
            .iter()
            .filter_map(|s| match s.kind {
                ChanKind::Kwp { addr, block, .. } => Some((addr, block)),
                _ => None,
            })
            .collect();
        blocks.sort();
        blocks.dedup();
        let pids: Vec<u8> = self.scope_series.iter().filter_map(|s| if let ChanKind::Obd(p) = s.kind { Some(p) } else { None }).collect();
        // UDS-DIDs mit Label-Skalierung (Faktor, Versatz)
        let dids: Vec<(u16, u16, u16, f64, f64)> = self
            .scope_series
            .iter()
            .filter_map(|s| match s.kind {
                ChanKind::Did { tx, rx, did } => {
                    let (f, o) = self.db.measuring_fuer(None, Some(tx), did).map(|m| (m.factor, m.offset)).unwrap_or((1.0, 0.0));
                    Some((tx, rx, did, f, o))
                }
                _ => None,
            })
            .collect();
        let mut kanaele = std::mem::take(&mut self.scope_kwp_ch);
        self.im_hintergrund_still(text, move || {
            // KWP: je (Adresse, Block) eine Abfrage; Kanäle bleiben offen
            let mut kwp_werte = Vec::new();
            for (addr, block) in blocks {
                // wiederverwendeter Kanal kaputt (z. B. nach einer Pause geschlossen): einmal frisch
                let read = kwp::block_lesen_offen(&mut kanaele, addr, block, || kwp::open_session(&be, addr), |ch, b| Kwp::new(ch).read_block(b));
                kwp_werte.push(((addr, block), read.map_err(|e| format!("{e:#}"))));
            }
            // OBD: eine Verbindung für alle PIDs — erst nach den Messwertblöcken, weil der
            // Golf-6-Motor nach einer OBD-Abfrage ~3 s keinen neuen TP-2.0-Kanal annimmt
            let obd_werte: Result<Vec<(u8, Result<f64, String>)>, String> = if pids.is_empty() {
                Ok(Vec::new())
            } else {
                be.open(obd::DEFAULT_TX, obd::DEFAULT_RX).map_err(|e| format!("{e:#}")).map(|tp| {
                    let o = Obd::new(&*tp);
                    pids.iter().map(|&p| (p, o.read_value(p).map_err(|e| format!("{e:#}")))).collect()
                })
            };
            let did_werte: Vec<((u16, u16, u16), Result<f64, String>)> = dids
                .into_iter()
                .map(|(tx, rx, did, f, o)| {
                    let r = (|| -> anyhow::Result<f64> {
                        let tp = be.open(tx, rx)?;
                        let uds = Uds::new(&*tp);
                        uds.diagnostic_session(0x01)?;
                        Ok(ecu_werkbank::raw_to_f64(&uds.read_data_by_id(did)?) * f + o)
                    })();
                    ((tx, rx, did), r.map_err(|e| format!("{e:#}")))
                })
                .collect();
            Box::new(move |app: &mut App| app.scope_uebernehmen(t, kanaele, kwp_werte, obd_werte, did_werte))
        });
    }

    /// DBC-Signale aus dem laufenden CAN-Monitor eintragen (kein Bus-Zugriff:
    /// der Monitor hört ohnehin mit).
    fn scope_can_signale(&mut self, t: f64) {
        if !self.scope_series.iter().any(|s| matches!(s.kind, ChanKind::Can { .. })) {
            return;
        }
        let monitor = self.cm_momentaufnahme();
        let dbc = self.cm_dbc();
        // erst alle Werte bestimmen, dann eintragen (getrennte Ausleihe)
        let werte: Vec<(usize, Result<f64, String>)> = self
            .scope_series
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let ChanKind::Can { id, signal } = &s.kind else { return None };
                let r = match (&monitor, dbc) {
                    (None, _) => Err(tr!("CAN-Monitor läuft nicht")),
                    (_, None) => Err(tr!("keine DBC geladen")),
                    (Some(m), Some(d)) => match m.eintraege().find(|e| e.id == *id) {
                        Some(e) if m.zuletzt - e.letzte <= 2.0 => d.entschluesseln(*id, &e.daten).into_iter().find(|w| &w.signal == signal).map(|w| w.wert).ok_or_else(|| tr!("Signal nicht in der DBC")),
                        _ => Err(tr!("Botschaft {a} kommt nicht", a = format!("{id:03X}"))),
                    },
                };
                Some((i, r))
            })
            .collect();
        for (i, r) in werte {
            let s = &mut self.scope_series[i];
            match r {
                Ok(v) => {
                    s.push(t, v);
                    s.error = None;
                }
                Err(e) => s.error = Some(e),
            }
        }
    }

    /// Ergebnisse eines Scope-Takts in die Kurven eintragen, dann CSV, Warnungen, Handy.
    fn scope_uebernehmen(
        &mut self,
        t: f64,
        kanaele: HashMap<u8, Channel>,
        kwp_werte: Vec<((u8, u8), Result<Vec<kwp::BlockValue>, String>)>,
        obd_werte: Result<Vec<(u8, Result<f64, String>)>, String>,
        did_werte: Vec<((u16, u16, u16), Result<f64, String>)>,
    ) {
        if !self.scope_running {
            return; // inzwischen gestoppt: Kanäle werden hier geschlossen
        }
        self.scope_kwp_ch.extend(kanaele);
        let eintragen = |s: &mut Series, r: Result<f64, String>| match r {
            Ok(v) => {
                s.push(t, v);
                s.error = None;
            }
            Err(e) => s.error = Some(e),
        };
        for s in self.scope_series.iter_mut() {
            match s.kind {
                ChanKind::Kwp { addr, block, field } => {
                    if let Some((_, read)) = kwp_werte.iter().find(|(k, _)| *k == (addr, block)) {
                        let r = match read {
                            Ok(vals) => vals.get(field).and_then(|v| v.decode()).map(|(v, _)| v).ok_or_else(|| tr!("Feld nicht dekodierbar")),
                            Err(e) => Err(e.clone()),
                        };
                        eintragen(s, r);
                    }
                }
                ChanKind::Obd(pid) => {
                    let r = match &obd_werte {
                        Ok(l) => l.iter().find(|(p, _)| *p == pid).map(|(_, r)| r.clone()),
                        Err(e) => Some(Err(e.clone())),
                    };
                    if let Some(r) = r {
                        eintragen(s, r);
                    }
                }
                ChanKind::Did { tx, rx, did } => {
                    if let Some((_, r)) = did_werte.iter().find(|(k, _)| *k == (tx, rx, did)) {
                        eintragen(s, r.clone());
                    }
                }
                ChanKind::Can { .. } | ChanKind::File => {}
            }
        }

        if let Some(log) = self.scope_csv.as_mut() {
            let mut cols: Vec<(String, String)> = self
                .scope_series
                .iter()
                .map(|s| {
                    let v = s.points.back().filter(|p| (p[0] - t).abs() < 1e-9).map(|p| ecu_werkbank::csvlog::num(p[1]));
                    (s.label(), v.unwrap_or_default())
                })
                .collect();
            cols.push((ecu_werkbank::csvlog::EREIGNIS.into(), self.scope_ereignis_offen.join(ecu_werkbank::csvlog::EREIGNIS_TRENNER)));
            match log.write_at(t, &cols) {
                Ok(()) => self.scope_ereignis_offen.clear(),
                Err(e) => self.status = tr!("CSV-Fehler: {e}", e = format!("{:#}", e)),
            }
        }
        self.scope_alarms(t);
        self.trip_running_check();
        self.web_update();
    }

    /// Grenzwert-Warnungen: Ton, Meldung, Aufzeichnung inkl. der 30 s davor.
    pub(super) fn scope_alarms(&mut self, t: f64) {
        if !self.scope_alarm_on {
            return;
        }
        let mut hits = Vec::new();
        for s in self.scope_series.iter_mut() {
            let (Some(range), Some(p)) = (s.soll, s.points.back()) else { continue };
            if (p[0] - t).abs() > 1e-9 {
                continue;
            }
            match range.check(p[1]) {
                Stufe::Warnung if !s.alarmed => {
                    s.alarmed = true;
                    hits.push(tr!("{a} {b} {c} (Soll {d})", a = s.name, b = ecu_werkbank::csvlog::num(p[1]), c = s.unit, d = range.text()));
                }
                Stufe::Gut => s.alarmed = false,
                _ => {}
            }
        }
        if !hits.is_empty() {
            let status = self.status.clone();
            self.scope_ereignis(&tr!("⚠ Grenzwert: {a}", a = hits.join(", ")));
            self.status = status;
            self.scope_alarm_text = format!("⚠ {}  —  {}", hits.join(";  "), ecu_werkbank::report::now_local());
            notify("ECUWerkbank: Grenzwert", &hits.join("\n"));
            if self.scope_csv.is_none() {
                if let Some(mut log) = auto_csv(self.vehicle_sub("aufzeichnungen"), "alarm", &mut self.status) {
                    // Vorlauf: die letzten 30 s aus dem Puffer
                    let mut times: Vec<f64> = self
                        .scope_series
                        .iter()
                        .flat_map(|s| s.points.iter().map(|p| p[0]))
                        .filter(|x| *x >= t - 30.0 && *x < t)
                        .collect();
                    times.sort_by(f64::total_cmp);
                    times.dedup();
                    for ts in times {
                        let mut cols: Vec<(String, String)> = self
                            .scope_series
                            .iter()
                            .map(|s| {
                                let v = s.points.iter().rev().find(|p| (p[0] - ts).abs() < 1e-9).map(|p| ecu_werkbank::csvlog::num(p[1]));
                                (s.label(), v.unwrap_or_default())
                            })
                            .collect();
                        // frühere Marker im Vorlauf mitschreiben
                        let ev: Vec<&str> = self.scope_ereignisse.iter().filter(|e| e.t <= ts && e.t > ts - self.scope_interval_ms as f64 / 1000.0).map(|e| e.text.as_str()).collect();
                        cols.push((ecu_werkbank::csvlog::EREIGNIS.into(), ev.join(ecu_werkbank::csvlog::EREIGNIS_TRENNER)));
                        let _ = log.write_at(ts, &cols);
                    }
                    self.scope_csv = Some(log);
                    self.scope_alarm_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(30));
                }
            } else if self.scope_alarm_until.is_some() {
                self.scope_alarm_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(30));
            }
        }
        if let Some(until) = self.scope_alarm_until {
            if std::time::Instant::now() > until && !self.trip_active {
                self.scope_alarm_until = None;
                if let Some(l) = self.scope_csv.take() {
                    self.status = tr!("Warn-Aufzeichnung gespeichert: {a} ({b} Zeilen)", a = l.path().display(), b = l.rows());
                }
            }
        }
    }

    /// Fahrtenschreiber: Start bei laufendem Motor.
    pub(super) fn trip_check(&mut self, ctx: &egui::Context) {
        if !self.trip_on || self.scope_running {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        if self.trip_last_check.elapsed() < std::time::Duration::from_secs(2) {
            return;
        }
        let text = tr!("Fahrtenschreiber: Motor prüfen");
        if self.bus.wartend.contains(&text) {
            return;
        }
        self.trip_last_check = std::time::Instant::now();
        let be = self.backend();
        self.im_hintergrund_still(text, move || {
            let rpm = be.open(obd::DEFAULT_TX, obd::DEFAULT_RX).and_then(|tp| Obd::new(&*tp).read_value(0x0C)).unwrap_or(0.0);
            Box::new(move |app: &mut App| app.trip_drehzahl(rpm))
        });
    }

    /// Fahrtenschreiber: Aufzeichnung starten, sobald der Motor läuft.
    fn trip_drehzahl(&mut self, rpm: f64) {
        if rpm < 300.0 || !self.trip_on || self.scope_running {
            return;
        }
        if self.scope_series.iter().all(|s| s.kind == ChanKind::File) {
            self.scope_series.clear();
            for pid in [0x0C, 0x0D, 0x05, 0x04, 0x42] {
                if let Some((n, u)) = obd::pid_info(pid) {
                    self.scope_series.push(Series::new(n, u, ChanKind::Obd(pid)));
                }
            }
        }
        self.scope_start_stop();
        self.scope_csv = auto_csv(self.vehicle_sub("aufzeichnungen"), "fahrt", &mut self.status);
        self.trip_active = true;
        self.trip_low_since = None;
        self.status = tr!("Fahrtenschreiber: Motor läuft — Aufzeichnung gestartet.");
    }

    /// Fahrtenschreiber: Ende, wenn der Motor > 10 s aus ist.
    pub(super) fn trip_running_check(&mut self) {
        if !self.trip_active {
            return;
        }
        let rpm = self
            .scope_series
            .iter()
            .find(|s| s.kind == ChanKind::Obd(0x0C) || s.unit == "1/min")
            .and_then(|s| if s.error.is_some() { Some(0.0) } else { s.points.back().map(|p| p[1]) })
            .unwrap_or(0.0);
        if rpm >= 100.0 {
            self.trip_low_since = None;
            return;
        }
        let since = *self.trip_low_since.get_or_insert_with(std::time::Instant::now);
        if since.elapsed() < std::time::Duration::from_secs(10) {
            return;
        }
        self.trip_active = false;
        self.scope_pdf();
        let pdf = self.status.clone();
        self.scope_start_stop(); // stoppt + speichert CSV
        self.status = tr!("Fahrt beendet. {pdf} · {a}", pdf = pdf, a = self.status);
    }

    /// Werte für die Handy-Anzeige bereitstellen.
    pub(super) fn web_update(&mut self) {
        if self.web_server.is_none() {
            return;
        }
        let title = ecu_werkbank::web::titel(self.active_vehicle.as_deref().and_then(ecu_werkbank::vehicle::load).as_ref(), self.web_fahrzeug_zeigen);
        let tiles = self
            .scope_series
            .iter()
            .filter(|s| s.visible)
            .map(|s| ecu_werkbank::web::Tile {
                name: ecu_werkbank::i18n::t(&s.name),
                unit: s.unit.clone(),
                value: s.points.back().map(|p| p[1]),
                state: match s.state() {
                    Some(Stufe::Gut) => "gut",
                    Some(Stufe::Hinweis) => "hinweis",
                    Some(Stufe::Warnung) => "warnung",
                    None => "",
                }
                .into(),
            })
            .collect();
        let vom_handy = {
            let mut d = self.web_data.lock().unwrap();
            d.title = title;
            d.tiles = tiles;
            d.alarm = self.scope_alarm_text.clone();
            // Marker-Knöpfe nur bei laufender Messung
            d.marker = if self.scope_running { vec![tr!("Ruckeln"), tr!("Warnlampe"), tr!("Lastwechsel"), tr!("Markierung")] } else { Vec::new() };
            std::mem::take(&mut d.markiert)
        };
        for m in vom_handy {
            self.scope_ereignis(&tr!("{a} (Handy)", a = m));
        }
    }

    /// Gespeicherte Ansichten: Messwerte + Darstellung laden, speichern, löschen.
    fn ui_ansichten(&mut self, ui: &mut egui::Ui) {
        use ecu_werkbank::ansichten::{self, Ansicht, Instrument};
        let alle = ansichten::laden();
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("Ansicht:"));
            let mut laden = None;
            egui::ComboBox::from_id_source("ansicht_laden")
                .selected_text(if alle.is_empty() { tr!("— noch keine —") } else { tr!("laden…") })
                .show_ui(ui, |ui| {
                    for a in &alle {
                        if ui.selectable_label(false, format!("{}  ({})", a.name, a.instrumente.len())).clicked() {
                            laden = Some(a.clone());
                        }
                    }
                });
            if let Some(a) = laden {
                if self.scope_running {
                    self.status = tr!("Erst die laufende Messung stoppen.");
                } else {
                    self.scope_series = a.instrumente.iter().map(Series::aus_instrument).collect();
                    self.scope_file = None;
                    self.ansicht_name = a.name.clone();
                    self.status = tr!("Ansicht „{a}“ geladen — „Start“ drücken.", a = a.name);
                }
            }
            ui.add(egui::TextEdit::singleline(&mut self.ansicht_name).desired_width(150.0).hint_text(tr!("Name, z. B. Warmfahren")));
            let instrumente: Vec<Instrument> = self
                .scope_series
                .iter()
                .filter_map(|s| s.quelle().map(|q| Instrument { name: s.name.clone(), einheit: s.unit.clone(), quelle: q, anzeige: s.anzeige }))
                .collect();
            let name = self.ansicht_name.trim().to_string();
            if ui.add_enabled(!name.is_empty() && !instrumente.is_empty(), egui::Button::new(tr!("💾 Speichern"))).on_hover_text(tr!("Aktuelle Messwerte und ihre Darstellung unter diesem Namen speichern")).clicked() {
                let n = instrumente.len();
                self.status = match ansichten::speichern(Ansicht { name: name.clone(), instrumente }) {
                    Ok(()) => tr!("Ansicht „{a}“ gespeichert ({n} Instrumente).", a = name, n = n),
                    Err(e) => tr!("Ansicht: {e}", e = format!("{e:#}")),
                };
            }
            if alle.iter().any(|a| a.name == name) && ui.small_button("🗑").on_hover_text(tr!("Diese Ansicht löschen")).clicked() {
                self.status = match ansichten::entfernen(&name) {
                    Ok(()) => tr!("Ansicht „{a}“ gelöscht.", a = name),
                    Err(e) => tr!("Ansicht: {e}", e = format!("{e:#}")),
                };
            }
        });
    }

    pub(super) fn ui_scope(&mut self, ui: &mut egui::Ui) {
        self.scope_namen_auffrischen();
        ui.heading(tr!("Live-Grafik"));
        ui.horizontal_wrapped(|ui| {
            let btn = if self.scope_running { tr!("⏹ Stopp") } else { tr!("▶ Start") };
            if ui.add_enabled(!self.scope_series.is_empty(), egui::Button::new(btn)).clicked() {
                self.scope_start_stop();
            }
            let mut rec = self.scope_csv.is_some();
            if ui.add_enabled(self.scope_running, egui::Checkbox::new(&mut rec, tr!("⏺ CSV aufzeichnen"))).changed() {
                self.scope_csv = if rec { auto_csv(self.vehicle_sub("aufzeichnungen"), "scope", &mut self.status) } else { None };
            }
            self.ui_scope_dateien(ui);
            ui.separator();
            ui.label(tr!("Fenster:"));
            egui::ComboBox::from_id_source("scopewin")
                .selected_text(if self.scope_window == 0.0 { tr!("Alles") } else { format!("{} s", self.scope_window) })
                .width(70.0)
                .show_ui(ui, |ui| {
                    for w in [30.0, 60.0, 300.0, 0.0] {
                        let txt = if w == 0.0 { tr!("Alles") } else { format!("{w} s") };
                        ui.selectable_value(&mut self.scope_window, w, txt);
                    }
                });
        });
        if self.trip_on {
            ui.weak(if self.trip_active { tr!("Fahrtenschreiber: Aufzeichnung läuft.") } else { tr!("Fahrtenschreiber: wartet auf laufenden Motor…") });
        }
        if !self.scope_alarm_text.is_empty() {
            ui.horizontal(|ui| {
                ui.colored_label(stufe_color(Stufe::Warnung), egui::RichText::new(&self.scope_alarm_text).strong());
                if ui.small_button("✖").clicked() {
                    self.scope_alarm_text.clear();
                }
            });
        }
        if let Some(datei) = &self.scope_file {
            let name = std::path::Path::new(datei).file_name().and_then(|n| n.to_str()).unwrap_or(datei);
            ui.add(egui::Label::new(tr!("Datei: {f}", f = name)).truncate()).on_hover_text(datei);
        }

        if self.scope_running {
            let mut merken = None;
            ui.horizontal_wrapped(|ui| {
                ui.label(tr!("Ereignis markieren:"));
                for t in [tr!("Ruckeln"), tr!("Warnlampe"), tr!("Lastwechsel")] {
                    if ui.button(format!("📍 {t}")).clicked() {
                        merken = Some(t);
                    }
                }
                let feld = ui.add(egui::TextEdit::singleline(&mut self.scope_ereignis_text).desired_width(140.0).hint_text(tr!("eigener Text")));
                let enter = feld.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (ui.button(tr!("📍 Merken")).clicked() || enter) && !self.scope_ereignis_text.trim().is_empty() {
                    merken = Some(std::mem::take(&mut self.scope_ereignis_text));
                }
            });
            if let Some(t) = merken {
                self.scope_ereignis(&t);
            }
        }
        self.ui_vergleich(ui);
        ui.separator();

        if self.scope_series.is_empty() {
            ui.weak(tr!("Messwerte hinzufügen oder eine Aufzeichnung laden."));
            self.ui_scope_hinzufuegen(ui);
        } else {
            egui::CollapsingHeader::new(tr!("Messwerte hinzufügen"))
                .show(ui, |ui| self.ui_scope_hinzufuegen(ui));
            self.ui_scope_kurven(ui);
            if self.scope_gauges {
                egui::ScrollArea::vertical().id_source("gauges").show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for s in self.scope_series.iter_mut().filter(|s| s.visible) {
                            draw_instrument(ui, s);
                        }
                    });
                });
            } else {
                self.ui_scope_grafik(ui);
            }
        }

        if !self.scope_series.is_empty() {
            egui::CollapsingHeader::new(tr!("Messwertdetails")).show(ui, |ui| self.ui_scope_details(ui));
        }
        egui::CollapsingHeader::new(tr!("Darstellung und Optionen")).show(ui, |ui| self.ui_scope_optionen(ui));
        self.ui_scope_qr(ui);
    }

    fn ui_scope_dateien(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(tr!("Aufzeichnungen"), |ui| {
            if ui.add_enabled(!self.scope_running, egui::Button::new(tr!("📂 CSV laden…"))).clicked() {
                ui.close_menu();
                if let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).pick_file() {
                    self.scope_csv_laden(&p);
                }
            }
            let has_data = self.scope_series.iter().any(|s| !s.points.is_empty());
            if ui.add_enabled(has_data, egui::Button::new(tr!("📄 Als PDF"))).on_hover_text(tr!("Alle sichtbaren Kurven als PDF in den Fahrzeugordner (scope/)")).clicked() {
                ui.close_menu();
                self.scope_pdf();
            }
            if ui.add_enabled(has_data, egui::Button::new(tr!("💾 Als MDF4"))).on_hover_text(tr!("Alle sichtbaren Kurven als MDF4-Datei (.mf4) für Mess- und Auswerteprogramme in den Fahrzeugordner (scope/)")).clicked() {
                ui.close_menu();
                self.scope_mdf();
            }
            if ui.add_enabled(!self.scope_running, egui::Button::new(tr!("📂 CSV dazuladen…"))).on_hover_text(tr!("Zweite Aufzeichnung zum Vergleich darüberlegen")).clicked() {
                ui.close_menu();
                if let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).pick_file() {
                    match read_csv_series(&p) {
                        Ok(v) => {
                            let tag = p.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            let n = v.len();
                            for mut s in v {
                                s.name = format!("{tag}: {}", s.name);
                                self.scope_series.push(s);
                            }
                            self.scope_file = Some(tr!("mehrere Dateien"));
                            self.scope_window = 0.0;
                            self.status = tr!("{n} Kurve(n) aus {a} dazugeladen.", n = n, a = p.display());
                        }
                        Err(e) => self.status = tr!("CSV laden: {e}", e = format!("{:#}", e)),
                    }
                }
            }
            let geladen = !self.scope_running && self.scope_vergleich.is_none() && self.scope_file.as_deref().is_some_and(|f| std::path::Path::new(f).is_file());
            if ui
                .add_enabled(geladen, egui::Button::new(tr!("🔀 Mit zweiter Fahrt vergleichen…")))
                .on_hover_text(tr!("Zweite Aufzeichnung laden und beide am selben markierten Ereignis (z. B. „Ruckeln“) übereinanderlegen"))
                .clicked()
            {
                ui.close_menu();
                if let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).pick_file() {
                    self.scope_vergleich_start(&p);
                }
            }
        });
    }

    fn ui_scope_optionen(&mut self, ui: &mut egui::Ui) {
        self.ui_ansichten(ui);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.scope_normalize, tr!("normiert (0–100 %)"))
                .on_hover_text(tr!("Jede Kurve auf ihren eigenen Bereich skalieren — so lassen sich Werte mit verschiedenen Einheiten vergleichen."));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("Takt:"));
            egui::ComboBox::from_id_source("scopeint")
                .selected_text(format!("{} ms", self.scope_interval_ms))
                .width(70.0)
                .show_ui(ui, |ui| {
                    for ms in [100u64, 250, 500, 1000] {
                        ui.selectable_value(&mut self.scope_interval_ms, ms, format!("{ms} ms"));
                    }
                });
            ui.separator();
            ui.toggle_value(&mut self.scope_gauges, tr!("🕓 Armaturen")).on_hover_text(tr!("Instrumente statt Grafik — Rechtsklick auf ein Instrument wählt Rundinstrument, große Zahl oder Balken"));
            ui.checkbox(&mut self.scope_alarm_on, tr!("⚠ Warnen bei Grenzwert"))
                .on_hover_text(tr!("Ton + Meldung bei Überschreitung des Sollwerts; zeichnet automatisch die 30 s davor und danach auf."));
            let was = self.trip_on;
            ui.checkbox(&mut self.trip_on, tr!("🚗 Fahrtenschreiber"))
                .on_hover_text(tr!("Startet die Aufzeichnung von selbst, sobald der Motor läuft, und speichert beim Abstellen CSV + PDF."));
            if was && !self.trip_on && self.trip_active {
                self.trip_active = false;
            }
            let mut web = self.web_server.is_some();
            if ui.checkbox(&mut web, tr!("📱 Handy-Anzeige")).on_hover_text(tr!("Live-Werte im Browser des Handys (gleiches WLAN)")).changed() {
                if web {
                    match ecu_werkbank::web::serve(8088, self.web_data.clone()).or_else(|_| ecu_werkbank::web::serve(0, self.web_data.clone())) {
                        Ok(srv) => {
                            self.status = tr!("Handy-Anzeige: QR-Code mit der Handy-Kamera scannen oder im Browser {a} öffnen", a = srv.url);
                            self.web_server = Some(srv);
                            self.web_qr = true;
                            self.web_update();
                        }
                        Err(e) => self.status = tr!("Handy-Anzeige: {e}", e = format!("{:#}", e)),
                    }
                } else {
                    self.web_server = None;
                    self.web_qr = false;
                }
            }
            if let Some(srv) = &self.web_server {
                ui.label(egui::RichText::new(&srv.url).monospace().strong());
                if ui.small_button(tr!("▦ QR-Code")).on_hover_text(tr!("Adresse als QR-Code zum Scannen mit dem Handy")).clicked() {
                    self.web_qr = !self.web_qr;
                }
                if ui
                    .checkbox(&mut self.web_fahrzeug_zeigen, tr!("Kennzeichen/VIN zeigen"))
                    .on_hover_text(tr!("Zeigt Kennzeichen bzw. VIN im Titel der Handy-Seite. Aus: neutraler Titel „ECUWerkbank“ — die Seite ist im ganzen WLAN erreichbar (mit Schlüssel in der Adresse)."))
                    .changed()
                {
                    self.web_update();
                }
            }
        });
    }

    fn ui_scope_qr(&mut self, ui: &mut egui::Ui) {
        if let (true, Some(srv)) = (self.web_qr, &self.web_server) {
            let url = srv.url.clone();
            let mut offen = true;
            egui::Window::new(tr!("📱 Handy-Anzeige"))
                .id(egui::Id::new("handy_qr"))
                .collapsible(false)
                .resizable(false)
                .open(&mut offen)
                .show(ui.ctx(), |ui| {
                    ui.label(tr!("Mit der Handy-Kamera scannen — das Handy muss im selben WLAN sein."));
                    qr_zeichnen(ui, &url, 240.0);
                    ui.label(egui::RichText::new(&url).monospace());
                    ui.weak(tr!("Nur lesen: das Handy zeigt die Live-Werte, steuern kann es nichts. Die Adresse enthält einen geheimen Schlüssel — nicht weitergeben."));
                });
            self.web_qr = offen;
        }
    }

    fn ui_scope_hinzufuegen(&mut self, ui: &mut egui::Ui) {
        ui.scope(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr!("+ OBD-II:"));
                egui::ComboBox::from_id_source("scopeobd")
                    .selected_text(obd::pid_info(self.scope_add_obd).map(|(n, _)| n).unwrap_or("PID"))
                    .width(170.0)
                    .show_ui(ui, |ui| {
                        for pid in [0x0C, 0x0D, 0x05, 0x04, 0x11, 0x10, 0x0B, 0x0F, 0x42, 0x2F, 0x06, 0x07, 0x0E, 0x46] {
                            if let Some((n, _)) = obd::pid_info(pid) {
                                ui.selectable_value(&mut self.scope_add_obd, pid, n);
                            }
                        }
                    });
                if ui.button(tr!("hinzufügen")).clicked() {
                    let pid = self.scope_add_obd;
                    if !self.scope_series.iter().any(|s| s.kind == ChanKind::Obd(pid)) {
                        let (n, u) = obd::pid_info(pid).unwrap_or(("PID", ""));
                        self.scope_series.push(Series::new(n, u, ChanKind::Obd(pid)));
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(tr!("+ Messwertblock:"));
                let bekannte = self.tp20_bekannte();
                let akt = parse_hex(&self.scope_add_kwp_addr).and_then(|a| u8::try_from(a).ok());
                let text = bekannte.iter().find(|(a, _)| Some(*a) == akt).map(|(a, n)| format!("{a:02X} {n}")).unwrap_or_else(|| tr!("Steuergerät wählen"));
                egui::ComboBox::from_id_source("scope_kwp_geraet").selected_text(text).width(190.0).show_ui(ui, |ui| {
                    if bekannte.is_empty() {
                        ui.weak(tr!("Erst scannen oder unter „Ältere Steuergeräte“ suchen."));
                    }
                    for (a, n) in &bekannte {
                        if ui.selectable_label(Some(*a) == akt, format!("{a:02X}  {n}")).clicked() {
                            self.scope_add_kwp_addr = format!("{a:#04x}");
                        }
                    }
                });
                ui.add_sized([46.0, 20.0], egui::TextEdit::singleline(&mut self.scope_add_kwp_addr)).on_hover_text(tr!("Adresse von Hand (hex), falls das Steuergerät nicht in der Liste steht"));
                ui.label(tr!("Block"));
                ui.add_sized([34.0, 20.0], egui::TextEdit::singleline(&mut self.scope_add_kwp_block));
                // bekannte Blöcke dieses Steuergeräts (eigene Texte, Fahrzeug-Datenbank über die Teilenummer)
                // eigene Aufklappliste statt ComboBox: die schließt bei jedem Klick, auch ins Suchfeld
                let knopf = ui.button("▾").on_hover_text(tr!("Bekannte Messwertblöcke mit Namen"));
                let popup_id = ui.make_persistent_id("scope_kwp_block");
                if knopf.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(popup_id));
                }
                let frisch = knopf.clicked();
                egui::popup::popup_below_widget(ui, popup_id, &knopf, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                    ui.set_min_width(320.0);
                    let Some(a) = akt else {
                        ui.weak(tr!("Erst ein Steuergerät wählen."));
                        return;
                    };
                    self.mw_wissen_fuer(a);
                    let teil = self.mw_teile.get(&a).cloned().or_else(|| self.tp_teilenummer(a));
                    match &teil {
                        Some(t) => {
                            ui.weak(tr!("Teilenummer {a}", a = t));
                        }
                        None => {
                            ui.horizontal(|ui| {
                                ui.weak(tr!("Teilenummer noch unbekannt."));
                                if ui.small_button(tr!("Teilenummer lesen")).on_hover_text(tr!("Kennung des Steuergeräts lesen (nur lesen), damit die Namen aus der Fahrzeug-Datenbank gefunden werden")).clicked() {
                                    self.scope_teilenummer_lesen(a);
                                }
                            });
                        }
                    }
                    let liste = self.mw_texte.bekannte_bloecke(a);
                    if liste.is_empty() {
                        ui.weak(tr!("Zu diesem Steuergerät sind keine Blocktexte bekannt — Block von Hand eintragen. Eigene Texte: im TP-2.0-Reiter mit ✏."));
                    } else {
                        let feld = ui.add(egui::TextEdit::singleline(&mut self.scope_block_suche).hint_text(tr!("🔍 suchen …")).desired_width(f32::INFINITY));
                        if frisch {
                            feld.request_focus();
                        }
                    }
                    let suche = self.scope_block_suche.trim().to_lowercase();
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for (b, n) in liste {
                            let zeile = format!("{b:03}  {n}");
                            if !suche.is_empty() && !zeile.to_lowercase().contains(&suche) {
                                continue;
                            }
                            if ui.selectable_label(self.scope_add_kwp_block.trim() == b.to_string(), zeile).clicked() {
                                self.scope_add_kwp_block = b.to_string();
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                    });
                });
                if ui.button(tr!("hinzufügen")).clicked() {
                    self.scope_add_kwp_block_series();
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(tr!("+ UDS-DID:"));
                let bekannte = self.uds_bekannte();
                let akt_tx = parse_hex(&self.scope_tx);
                let text = bekannte.iter().find(|(tx, _, _)| Some(*tx) == akt_tx).map(|(tx, _, n)| if n.is_empty() { format!("{tx:#06x}") } else { format!("{tx:#06x}  {n}") }).unwrap_or_else(|| tr!("Steuergerät wählen"));
                egui::ComboBox::from_id_source("scope_uds_geraet").selected_text(text).width(190.0).show_ui(ui, |ui| {
                    if bekannte.is_empty() {
                        ui.weak(tr!("Erst scannen."));
                    }
                    for (tx, rx, n) in &bekannte {
                        let zeile = if n.is_empty() { format!("{tx:#06x}") } else { format!("{tx:#06x}  {n}") };
                        if ui.selectable_label(Some(*tx) == akt_tx, zeile).clicked() {
                            self.scope_tx = format!("{tx:#x}");
                            self.scope_rx = format!("{rx:#x}");
                        }
                    }
                });
                // Parameter (DID) im Klartext wählen: eigene Aufklappliste statt ComboBox
                // (die schließt bei jedem Klick, auch ins Suchfeld) — Namen kommen aus der
                // Fahrzeug-Datenbank zum gerade gewählten Steuergerät (akt_tx), aktualisieren
                // sich also von selbst, sobald oben ein anderes Steuergerät gewählt wird.
                let akt_did = parse_hex(&self.scope_did);
                let dids = akt_tx.map(|tx| did_auswahl(&self.db, tx)).unwrap_or_default();
                let did_text = dids.iter().find(|(d, _)| Some(*d) == akt_did).map(|(d, n)| format!("{d:#06x}  {n}")).unwrap_or_else(|| tr!("Parameter wählen"));
                let knopf = ui.add_enabled(akt_tx.is_some(), egui::Button::new(did_text)).on_hover_text(tr!("Bekannte Messwerte (DIDs) dieses Steuergeräts, aus der Fahrzeug-Datenbank"));
                let popup_id = ui.make_persistent_id("scope_did_liste");
                if knopf.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(popup_id));
                }
                let frisch = knopf.clicked();
                egui::popup::popup_below_widget(ui, popup_id, &knopf, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                    ui.set_min_width(320.0);
                    let Some(tx) = akt_tx else {
                        return;
                    };
                    if dids.is_empty() {
                        ui.weak(tr!("Zu {a} sind keine Kennungen mit Namen bekannt — DID unten von Hand eintragen. Eigene Namen: Fahrzeug-Datenbank → Eigene Texte → Kennungs-Namen.", a = format!("{tx:#05x}")));
                    } else {
                        let feld = ui.add(egui::TextEdit::singleline(&mut self.scope_did_suche).hint_text(tr!("🔍 suchen …")).desired_width(f32::INFINITY));
                        if frisch {
                            feld.request_focus();
                        }
                    }
                    let suche = self.scope_did_suche.trim().to_lowercase();
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for (did, n) in &dids {
                            let zeile = format!("{did:04X}  {n}");
                            if !suche.is_empty() && !zeile.to_lowercase().contains(&suche) {
                                continue;
                            }
                            if ui.selectable_label(Some(*did) == akt_did, zeile).clicked() {
                                self.scope_did = format!("{did:#06x}");
                                ui.memory_mut(|m| m.close_popup());
                                if parse_hex(&self.scope_rx).is_none() {
                                    self.scope_rx = format!("{:#05x}", ecu_werkbank::uds::antwort_id(tx));
                                }
                            }
                        }
                    });
                });
                ui.label(tr!("hex:"));
                ui.add_sized([56.0, 20.0], egui::TextEdit::singleline(&mut self.scope_did)).on_hover_text(tr!("DID von Hand (hex), falls nicht in der Liste"));
                ui.label("TX");
                ui.add_sized([52.0, 20.0], egui::TextEdit::singleline(&mut self.scope_tx));
                ui.label("RX");
                ui.add_sized([52.0, 20.0], egui::TextEdit::singleline(&mut self.scope_rx));
                if ui.button(tr!("hinzufügen")).clicked() {
                    match (parse_hex(&self.scope_did), parse_hex(&self.scope_tx), parse_hex(&self.scope_rx)) {
                        (Some(did), Some(tx), Some(rx)) => self.scope_add_did_series(tx, rx, did),
                        _ => self.status = tr!("DID/TX/RX ungültig (hex, z. B. 0xF40C 0x7E0 0x7E8)."),
                    }
                }
            });
        });
    }

    fn ui_scope_details(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!self.scope_running, egui::Button::new(tr!("Alle entfernen"))).clicked() {
                self.scope_series.clear();
                self.scope_file = None;
                self.scope_ereignisse.clear();
                self.scope_vergleich = None;
            }
        });
        // Tabelle: aktuell / min / max
        let mut remove = None;
        egui::Grid::new("scopetab").striped(true).spacing([14.0, 2.0]).show(ui, |ui| {
            ui.weak(tr!("Kurve"));
            ui.weak(tr!("aktuell"));
            ui.weak("min");
            ui.weak("max");
            ui.weak(tr!("Soll"));
            ui.end_row();
            for (i, s) in self.scope_series.iter_mut().enumerate() {
                ui.label(s.label());
                let (cur, min, max) = if s.points.is_empty() {
                    (None, None, None)
                } else {
                    let min = s.points.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
                    let max = s.points.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
                    (s.points.back().map(|p| p[1]), Some(min), Some(max))
                };
                let f = |v: Option<f64>| v.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into());
                match s.state() {
                    Some(st) => ui.label(egui::RichText::new(f(cur)).strong().color(stufe_color(st))),
                    None => ui.strong(f(cur)),
                };
                ui.label(f(min));
                ui.label(f(max));
                ui.weak(s.soll.map(|r| r.text()).unwrap_or_default());
                if let Some(e) = &s.error {
                    ui.colored_label(egui::Color32::from_rgb(220, 160, 40), "⚠").on_hover_text(e);
                } else {
                    ui.label("");
                }
                if !self.scope_running && ui.small_button("🗑").on_hover_text(tr!("Kurve entfernen")).clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            self.scope_series.remove(i);
        }

    }

    fn ui_scope_kurven(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (i, serie) in self.scope_series.iter_mut().enumerate() {
                let wert = serie.points.back().map(|p| format!("{:.1}", p[1])).unwrap_or_else(|| "—".into());
                let warnung = serie.error.is_some() || serie.state().is_some_and(|stufe| stufe != Stufe::Gut);
                let symbol = if warnung { "⚠ " } else { "" };
                let label = format!("{symbol}{} · {wert}", serie.label());
                let text = egui::RichText::new(label);
                let text = if serie.visible { text.color(scope_farbe(i, ui.visuals().dark_mode)) } else { text.weak() };
                let mut hinweis = tr!("Kurve ein- oder ausblenden");
                if let Some(fehler) = &serie.error {
                    hinweis.push('\n');
                    hinweis.push_str(fehler);
                }
                if ui.selectable_label(serie.visible, text).on_hover_text(hinweis).clicked() {
                    serie.visible = !serie.visible;
                }
            }
        });
    }

    fn ui_scope_grafik(&self, ui: &mut egui::Ui) {
        let t_ende = self.scope_series.iter().filter_map(|s| s.points.back().map(|p| p[0])).reduce(f64::max).unwrap_or(0.0);
        let t_start = if self.scope_window > 0.0 { t_ende - self.scope_window } else { f64::NEG_INFINITY };
        let normiert = self.scope_normalize;
        let gruppen = scope_skalen(&self.scope_series, normiert, t_start);
        if gruppen.is_empty() {
            ui.weak(if self.scope_series.iter().any(|serie| serie.visible) {
                tr!("Noch keine sichtbaren Messwerte. Starte die Messung oder lade eine Aufzeichnung.")
            } else {
                tr!("Wähle mindestens eine Kurve aus.")
            });
            return;
        }

        let hoehe = (ui.ctx().screen_rect().height() * 0.55).clamp(245.0, 490.0);
        let panelhoehe = (hoehe / gruppen.len() as f32).max(155.0);
        let ereignisse = ereignis_gruppen(&self.scope_ereignisse, t_start);
        let erster_punkt = gruppen.iter().flat_map(|(_, kurven)| kurven.iter())
            .filter_map(|&i| self.scope_series[i].points.iter().find(|p| p[0] >= t_start).map(|p| p[0]))
            .reduce(f64::min);
        let dunkel = ui.visuals().dark_mode;
        for (nummer, (einheit, kurven)) in gruppen.iter().enumerate() {
            let titel = if normiert {
                tr!("% des Bereichs")
            } else if einheit.is_empty() {
                tr!("Ohne Einheit")
            } else {
                einheit.to_string()
            };
            let letzte = nummer + 1 == gruppen.len();
            let mut plot = egui_plot::Plot::new(("scope", normiert, einheit))
                .height(panelhoehe)
                .y_axis_min_width(64.0)
                .include_x(t_ende)
                .link_axis("scope_zeit", true, false)
                .link_cursor("scope_zeit", true, false)
                .auto_bounds([true, true].into())
                .show_axes([letzte, true])
                .y_axis_label(titel);
            if let Some(t) = erster_punkt {
                plot = plot.include_x(t);
            }
            if letzte {
                plot = plot.x_axis_label("t [s]");
            }
            plot.show(ui, |pui| {
                let mut y_oben = f64::NEG_INFINITY;
                for &i in kurven {
                    let serie = &self.scope_series[i];
                    let umrechnung = normiert.then(|| {
                        let (min, max) = serie.points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p[1]), b.max(p[1])));
                        let span = if (max - min).abs() < 1e-9 { 1.0 } else { max - min };
                        (min, span)
                    });
                    let punkte = serie.points.iter().filter(|p| p[0] >= t_start).map(|p| {
                        let y = umrechnung.map_or(p[1], |(min, span)| (p[1] - min) / span * 100.0);
                        y_oben = y_oben.max(y);
                        [p[0], y]
                    }).collect::<Vec<_>>();
                    pui.line(egui_plot::Line::new(egui_plot::PlotPoints::from(punkte))
                        .name(serie.label()).color(scope_farbe(i, dunkel)).width(2.0_f32));
                }
                let farbe = egui::Color32::from_rgb(170, 90, 200);
                for (t, text) in &ereignisse {
                    pui.vline(egui_plot::VLine::new(*t).color(farbe).width(1.5_f32));
                    if nummer == 0 && y_oben.is_finite() {
                        pui.text(egui_plot::Text::new(egui_plot::PlotPoint::new(*t, y_oben), format!(" {text}"))
                            .color(farbe).anchor(egui::Align2::LEFT_BOTTOM));
                    }
                }
            });
        }
    }

}


/// TX/RX aus dem `can`-Feld eines UDS-[`ecu_werkbank::report::ModuleReport`]
/// (Format `"0x7e0/0x7e8"`, siehe `report.rs`) lesen.
fn uds_tx_rx(can: &str) -> Option<(u16, u16)> {
    let (t, r) = can.split_once('/')?;
    Some((parse_hex(t)?, parse_hex(r)?))
}

fn scope_skalen(series: &[Series], normiert: bool, t_start: f64) -> Vec<(&str, Vec<usize>)> {
    let mut gruppen: Vec<(&str, Vec<usize>)> = Vec::new();
    for (i, serie) in series.iter().enumerate() {
        if !serie.visible || serie.points.back().is_none_or(|p| p[0] < t_start) {
            continue;
        }
        let einheit = if normiert { "" } else { serie.unit.trim() };
        if let Some((_, kurven)) = gruppen.iter_mut().find(|(u, _)| *u == einheit) {
            kurven.push(i);
        } else {
            gruppen.push((einheit, vec![i]));
        }
    }
    gruppen
}

fn scope_farbe(i: usize, dunkel: bool) -> egui::Color32 {
    let hue = (i as f32 * 0.618_034).fract();
    let helligkeit = if dunkel { 0.95 } else { 0.62 };
    egui::ecolor::Hsva::new(hue, 0.68, helligkeit, 1.0).into()
}

/// Ereignisse zur selben Zeit (z. B. „A: Ruckeln“ und „B: Ruckeln“ nach dem Ausrichten)
/// zu einer Beschriftung zusammenfassen; nur ab `t_start`.
fn ereignis_gruppen(ev: &[ecu_werkbank::csvlog::Ereignis], t_start: f64) -> Vec<(f64, String)> {
    let mut out: Vec<(f64, String)> = Vec::new();
    for e in ev.iter().filter(|e| e.t >= t_start) {
        match out.iter_mut().find(|(t, _)| (*t - e.t).abs() < 1e-6) {
            Some((_, text)) => {
                text.push_str(" / ");
                text.push_str(&e.text);
            }
            None => out.push((e.t, e.text.clone())),
        }
    }
    out
}

/// Text als QR-Code zeichnen (schwarz auf weiß, mit Ruhezone), Kantenlänge `groesse`.
fn qr_zeichnen(ui: &mut egui::Ui, text: &str, groesse: f32) {
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else {
        ui.colored_label(egui::Color32::RED, tr!("QR-Code nicht möglich"));
        return;
    };
    let n = code.width();
    let farben = code.to_colors();
    let rand = 4; // Ruhezone in Modulen, damit Handys den Code sicher erkennen
    let modul = groesse / (n + 2 * rand) as f32;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(groesse, groesse), egui::Sense::hover());
    let maler = ui.painter_at(rect);
    maler.rect_filled(rect, 0.0, egui::Color32::WHITE);
    for (i, f) in farben.iter().enumerate() {
        if *f == qrcode::Color::Dark {
            let (x, y) = ((i % n + rand) as f32, (i / n + rand) as f32);
            let r = egui::Rect::from_min_size(rect.min + egui::vec2(x * modul, y * modul), egui::vec2(modul.ceil(), modul.ceil()));
            maler.rect_filled(r, 0.0, egui::Color32::BLACK);
        }
    }
}

/// Kennungen mit Namen für ein UDS-Steuergerät: eigene Namen (Kennungstexte)
/// vor Labels und Fahrzeug-Datenbank.
pub(super) fn did_auswahl(db: &LabelDb, tx: u16) -> Vec<(u16, String)> {
    let mut v: std::collections::BTreeMap<u16, String> = db.bekannte_dids(tx).into_iter().map(|(d, n, u)| (d, if u.is_empty() { n } else { format!("{n} [{u}]") })).collect();
    let praefix = format!("{tx:03X}-");
    for (k, n) in ecu_werkbank::kennungstexte::alle() {
        if let Some(d) = k.strip_prefix(&praefix).and_then(|d| u16::from_str_radix(d, 16).ok()) {
            v.insert(d, n);
        }
    }
    v.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hintergrund::tests::testumgebung;

    /// Wie beim TP-2.0-Pendant (`tp20_bekannte`): laufender Scan dieser Sitzung
    /// (ohne Namen) und letzter vollständiger Scan (liefert die Namen, auch für
    /// ein Gerät, das diese Sitzung noch nicht gefunden hat) ergänzen sich.
    #[test]
    fn uds_bekannte_kombiniert_laufenden_scan_mit_dem_letzten_scan_des_fahrzeugs() {
        let _g = testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-uds-bekannte-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let v = ecu_werkbank::vehicle::create("T-UDS 1", "", "Demo").unwrap();
        let m = ecu_werkbank::report::ModuleReport { protocol: "UDS".into(), address: Some(0x09), name: "Bordnetz".into(), can: "0x709/0x711".into(), ident: vec![], vin: None, dtcs: Some(Vec::new()) };
        let mut r = ecu_werkbank::report::ScanReport { created: "10.12.2026 12:00".into(), timestamp: 1, modules: vec![m], ..Default::default() };
        r.vehicle = v.key.clone();
        ecu_werkbank::history::save(&r).unwrap();

        let mut app = App::new();
        app.set_active_vehicle(Some(v.key.clone()));
        // in dieser Sitzung gefunden, aber noch nicht im letzten Scan (daher ohne Namen)
        app.scan_results = vec![(0x715, 0x71d)];

        let bekannte = app.uds_bekannte();
        assert_eq!(bekannte, vec![(0x709, 0x711, "Bordnetz".to_string()), (0x715, 0x71d, String::new())]);

        let _ = std::fs::remove_dir_all(&wurzel);
    }

    #[test]
    fn scope_skalen_trennen_einheiten_und_beachten_das_zeitfenster() {
        let mut kurven = vec![
            Series::new("Drehzahl", "/min", ChanKind::File),
            Series::new("Temperatur", "°C", ChanKind::File),
            Series::new("Öltemperatur", " °C ", ChanKind::File),
            Series::new("Spannung", "V", ChanKind::File),
            Series::new("Geschwindigkeit", "km/h", ChanKind::File),
            Series::new("Ohne Einheit", "", ChanKind::File),
        ];
        for kurve in &mut kurven {
            kurve.push(10.0, 1.0);
        }
        kurven[3].visible = false;
        kurven[4].points[0][0] = 4.0;
        assert_eq!(scope_skalen(&kurven, false, 5.0), vec![("/min", vec![0]), ("°C", vec![1, 2]), ("", vec![5])]);
        assert_eq!(scope_skalen(&kurven, true, 5.0), vec![("", vec![0, 1, 2, 5])]);
    }

    #[test]
    fn scope_ansicht_rendert_mehrere_skalen_auch_im_schmalen_fenster() {
        let _g = crate::hintergrund::tests::testumgebung();
        let mut app = App::new();
        app.scope_series = vec![
            Series::new("Drehzahl", "/min", ChanKind::File),
            Series::new("Kühlmitteltemperatur", "°C", ChanKind::File),
            Series::new("Bordspannung", "V", ChanKind::File),
        ];
        for (i, serie) in app.scope_series.iter_mut().enumerate() {
            serie.push(1.0, 12.0 + i as f64 * 24.0);
            serie.push(2.0, 13.0 + i as f64 * 25.0);
        }
        let ctx = egui::Context::default();
        for (groesse, hell) in [(egui::vec2(760.0, 600.0), false), (egui::vec2(1100.0, 720.0), true)] {
            ctx.set_visuals(if hell { egui::Visuals::light() } else { egui::Visuals::dark() });
            let eingabe = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, groesse)), ..Default::default() };
            let ausgabe = ctx.run(eingabe, |ctx| {
                egui::SidePanel::left("test_sidebar").resizable(false).exact_width(220.0).show(ctx, |_| {});
                egui::CentralPanel::default().show(ctx, |ui| {
                    let ansicht = egui::ScrollArea::both().show(ui, |ui| app.ui_scope(ui));
                    assert!(ansicht.content_size.x <= ansicht.inner_rect.width() + 2.0, "Ansicht braucht bei {:.0} px einen horizontalen Scrollbalken", groesse.x);
                });
            });
            assert!(!ausgabe.shapes.is_empty());
            assert_eq!(scope_skalen(&app.scope_series, false, f64::NEG_INFINITY).len(), 3);
            assert!(app.scope_series.iter().all(|serie| serie.points.len() == 2));
        }
    }

    /// CSV laden (z. B. über „Aufzeichnungen → CSV laden…“): die Kurven aus
    /// der Datei ersetzen die bisherige Auswahl und lassen sich danach bei
    /// beiden Fenstergrößen auf mehreren Skalen darstellen.
    #[test]
    fn scope_csv_laden_ersetzt_kurven_und_rendert_auf_mehreren_skalen() {
        let _g = crate::hintergrund::tests::testumgebung();
        let wurzel = std::env::temp_dir().join(format!("vag-gui-scope-csv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::fs::create_dir_all(&wurzel).unwrap();
        let csv_pfad = wurzel.join("scope.csv");
        std::fs::write(
            &csv_pfad,
            "Zeit [s];Drehzahl [1/min];Kühlmitteltemperatur [°C];Steuergerätespannung [V];Ereignis\n\
             0,5;3406,75;74;14,11;\n\
             1,0;3300,5;74;14,14;\n\
             1,5;3204,75;75;14,16;\n",
        )
        .unwrap();

        let mut app = App::new();
        app.scope_series = vec![Series::new("Alt", "V", ChanKind::File)];
        app.scope_csv_laden(&csv_pfad);

        assert_eq!(app.scope_series.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["Drehzahl", "Kühlmitteltemperatur", "Steuergerätespannung"], "CSV-Kurven ersetzen die bisherige Auswahl");
        assert!(app.scope_series.iter().all(|s| s.points.len() == 3));
        assert_eq!(app.scope_file.as_deref(), Some(csv_pfad.display().to_string().as_str()));

        let ctx = egui::Context::default();
        for groesse in [egui::vec2(760.0, 600.0), egui::vec2(1100.0, 720.0)] {
            let eingabe = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, groesse)), ..Default::default() };
            let ausgabe = ctx.run(eingabe, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.ui_scope(ui));
            });
            assert!(!ausgabe.shapes.is_empty());
        }
        assert_eq!(scope_skalen(&app.scope_series, false, f64::NEG_INFINITY).len(), 3, "drei eigene Skalen (1/min, °C, V)");

        drop(app);
        let _ = std::fs::remove_dir_all(&wurzel);
    }
}
