//! Reparatur-Modus: vorher sichern → reparieren → Fehler löschen → Probefahrt →
//! nachher prüfen → Reparaturbericht (PDF) mit Vorher/Nachher-Vergleich.

use crate::tr;
use crate::history::{diff, Diff};
use crate::limits::Stufe;
use crate::pdf::{self, Font};
use crate::report::{clip, group_thousands, Layout, ScanReport, MARGIN};
use crate::transport::Backend;
use anyhow::{Context, Result};

/// Fehlerspeicher aller Steuergeräte eines Scans löschen (+ OBD-II).
/// Liefert je Steuergerät (Name, Ergebnis).
pub fn clear_all(be: &Backend, r: &ScanReport) -> Vec<(String, Result<(), String>)> {
    use crate::rechte::{mit_freigabe, Aktion, Ziel};
    let sim = be.ist_simulation();
    let mut out = Vec::new();
    for m in r.modules.iter().filter(|m| m.dtc_count() > 0) {
        let res = if m.protocol == "UDS" {
            let ids: Vec<u16> = m.can.split('/').filter_map(|x| u16::from_str_radix(x.trim().trim_start_matches("0x"), 16).ok()).collect();
            match ids.as_slice() {
                [tx, rx] => mit_freigabe(Aktion::FehlerLoeschen, Ziel::uds(*tx).im_fahrzeug(&r.vehicle), sim, false, |_| {
                    let tp = be.open(*tx, *rx)?;
                    let uds = crate::uds::Uds::new(&*tp);
                    uds.diagnostic_session(crate::uds::SESSION_DEFAULT)?;
                    uds.clear_dtcs()
                })
                .map_err(|e| format!("{e:#}")),
                _ => Err("CAN-IDs unbekannt".into()),
            }
        } else {
            match m.address {
                Some(a) => mit_freigabe(Aktion::FehlerLoeschen, Ziel::tp20(a as u8).im_fahrzeug(&r.vehicle), sim, false, |_| {
                    crate::kwp::open_session(be, a as u8).and_then(|mut ch| crate::kwp::Kwp::new(&mut ch).clear_dtcs())
                })
                .map_err(|e| format!("{e:#}")),
                None => Err("Adresse unbekannt".into()),
            }
        };
        out.push((m.title(), res));
    }
    // OBD-II zusätzlich (setzt auch Readiness zurück)
    let _ = mit_freigabe(Aktion::FehlerLoeschen, Ziel::uds(crate::obd::DEFAULT_TX).im_fahrzeug(&r.vehicle), sim, false, |_| {
        let tp = be.open(crate::obd::DEFAULT_TX, crate::obd::DEFAULT_RX)?;
        crate::obd::Obd::new(&*tp).clear()
    });
    out
}

/// Vorher-Stand festhalten: als „vor Reparatur“ markieren und in der Historie
/// speichern. Erst nach erfolgreicher Speicherung gilt der Scan als Grundlage
/// (Pfad zurück); ein Fehler nennt Pfad und Ursache.
pub fn vorher_festhalten(r: &mut ScanReport) -> Result<std::path::PathBuf> {
    r.note = crate::trs!("vor Reparatur").to_string();
    crate::history::save(r).context(crate::trs!("Vorher-Stand konnte nicht gesichert werden"))
}

/// Wie sicher gehören Vorher- und Nachher-Scan zum selben Auto?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zuordnung {
    /// gleicher Fahrzeugordner und gleiche, gültige VIN in beiden Scans
    Bestaetigt,
    /// gleicher Fahrzeugordner, aber mindestens eine VIN fehlt — nur auf
    /// ausdrückliche Freigabe; im Bericht als „nicht bestätigt“ gekennzeichnet
    OhneVin,
}

/// Gehört der Nachher-Scan zum selben Fahrzeug wie der Vorher-Scan?
/// Der Fahrzeugordner muss passen und beide Scans brauchen eine passende VIN.
pub fn gehoert_zusammen(before: &ScanReport, after: &ScanReport) -> Result<()> {
    zuordnen(before, after, false).map(|_| ())
}

/// Wie [`gehoert_zusammen`]; mit `ohne_vin` darf eine **fehlende** VIN
/// ausdrücklich übergangen werden (Bericht nur lesend, Kennzeichnung im PDF).
/// Anderer Fahrzeugordner oder **abweichende** VIN: nie.
pub fn zuordnen(before: &ScanReport, after: &ScanReport, ohne_vin: bool) -> Result<Zuordnung> {
    if before.vehicle != after.vehicle {
        anyhow::bail!(tr!("Der Nachher-Scan gehört zu {a}, der Vorher-Stand zu {b} — kein Vergleich.", a = after.vehicle, b = before.vehicle));
    }
    use crate::bindung::gueltige_vin;
    match (before.vin.as_deref().and_then(gueltige_vin), after.vin.as_deref().and_then(gueltige_vin)) {
        (Some(vorher), Some(nachher)) if !vorher.eq_ignore_ascii_case(nachher) => {
            anyhow::bail!(tr!("Fahrgestellnummer nachher {a}, vorher {b} — kein Vergleich.", a = nachher, b = vorher))
        }
        (Some(_), Some(_)) => Ok(Zuordnung::Bestaetigt),
        _ if ohne_vin => Ok(Zuordnung::OhneVin),
        _ => anyhow::bail!(tr!("Fahrzeugidentität nicht bestätigt: Vorher- und Nachher-Scan brauchen eine lesbare Fahrgestellnummer — kein Vergleich. Nur bei sicher gleichem Auto: `--ohne-vin` bzw. Haken „ohne VIN“ (Bericht wird als nicht bestätigt gekennzeichnet).")),
    }
}

/// Fehlerspeicher löschen — aber nur, wenn das angeschlossene Auto nachweislich
/// das des Vorher-Scans ist (VIN gelesen und gleich). Abweichende oder nicht
/// prüfbare Identität: gesperrt, es wird **nichts** gesendet (keine Ausnahme).
pub fn loeschen_geprueft(be: &Backend, before: &ScanReport) -> Result<Vec<(String, Result<(), String>)>> {
    // dieselbe VIN-Regel wie beim Vergleich (`gehoert_zusammen`)
    let erwartet = before.vin.as_deref().and_then(crate::bindung::gueltige_vin);
    if erwartet.is_none() {
        anyhow::bail!(tr!("Der Vorher-Stand enthält keine Fahrgestellnummer — Löschen gesperrt (das Auto lässt sich nicht zuordnen). Bitte den Vorher-Stand mit lesbarer VIN neu sichern."));
    }
    crate::bindung::vin_pruefen(be, erwartet, false).map_err(|e| {
        if crate::bindung::ist_nicht_pruefbar(&e) {
            anyhow::anyhow!(tr!("Die VIN des angeschlossenen Autos ist nicht lesbar — Löschen gesperrt (Zündung an?)."))
        } else {
            e.context(crate::trs!("Löschen gesperrt: anderes Auto als beim Vorher-Stand"))
        }
    })?;
    Ok(clear_all(be, before))
}

/// Stand der Abgas-Tests (Readiness) nach der Reparatur.
#[derive(Debug, Clone, PartialEq)]
pub enum Readiness {
    /// erfolgreich gelesen; noch offene Tests (leer = alle abgeschlossen)
    Geprueft(Vec<String>),
    /// nicht lesbar (OBD antwortet nicht …) — mit Grund
    NichtPruefbar(String),
}

/// Readiness über OBD-II lesen (nur lesen).
pub fn readiness_lesen(be: &Backend) -> Readiness {
    match be.open(crate::obd::DEFAULT_TX, crate::obd::DEFAULT_RX).and_then(|tp| crate::obd::Obd::new(&*tp).readiness()) {
        Ok(rd) => Readiness::Geprueft(rd.monitors.iter().filter(|m| m.available && !m.complete).map(|m| m.name.to_string()).collect()),
        Err(e) => Readiness::NichtPruefbar(format!("{e:#}")),
    }
}

/// Gesamturteil des Reparaturberichts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urteil {
    /// alle Steuergeräte nachgeprüft, kein Fehler mehr, Readiness komplett
    AllesBehoben,
    /// Fehler behoben, Readiness gelesen, aber Tests noch offen
    ReadinessOffen,
    /// Fehler behoben, Readiness nicht prüfbar
    ReadinessUnbekannt,
    /// nicht alle Steuergeräte von vorher waren nachher lesbar
    NichtVollstaendig,
    /// Fehler noch vorhanden oder neu aufgetreten
    NochFehler,
}

impl Urteil {
    pub fn text(self) -> &'static str {
        match self {
            Urteil::AllesBehoben => crate::trs!("Alle Fehler behoben."),
            Urteil::ReadinessOffen => crate::trs!("Fehler behoben — Abgas-Tests (Readiness) noch nicht alle abgeschlossen."),
            Urteil::ReadinessUnbekannt => crate::trs!("Fehler behoben — Abgas-Tests (Readiness) nicht prüfbar."),
            Urteil::NichtVollstaendig => crate::trs!("Nachprüfung unvollständig — nicht alle Steuergeräte waren lesbar."),
            Urteil::NochFehler => crate::trs!("Es sind noch Fehler vorhanden."),
        }
    }

    pub fn stufe(self) -> Stufe {
        match self {
            Urteil::AllesBehoben => Stufe::Gut,
            Urteil::ReadinessOffen | Urteil::ReadinessUnbekannt => Stufe::Hinweis,
            Urteil::NichtVollstaendig | Urteil::NochFehler => Stufe::Warnung,
        }
    }
}

/// Vorher/Nachher bewertet. Ein Fehler gilt nur als behoben, wenn der
/// Fehlerspeicher seines Steuergeräts nachher erfolgreich gelesen wurde und er
/// fehlt; sonst steht er unter `diff.ungeprueft`.
#[derive(Debug, Clone)]
pub struct Bewertung {
    pub diff: Diff,
    /// Steuergeräte, die vorher lesbar waren und nachher fehlen bzw. nicht lesbar sind
    pub nicht_lesbar: Vec<String>,
    pub readiness: Readiness,
    pub urteil: Urteil,
}

pub fn bewerten(before: &ScanReport, after: &ScanReport, readiness: &Readiness) -> Bewertung {
    let d: Diff = diff(before, after, &[]);
    let nicht_lesbar = crate::history::nicht_nachgeprueft(before, after);
    let nichts_gelesen = !after.modules.iter().any(|m| m.dtcs.is_some());
    let urteil = if !d.new.is_empty() || !d.still.is_empty() {
        Urteil::NochFehler
    } else if nichts_gelesen || !d.ungeprueft.is_empty() || !nicht_lesbar.is_empty() {
        Urteil::NichtVollstaendig
    } else {
        match readiness {
            Readiness::Geprueft(o) if o.is_empty() => Urteil::AllesBehoben,
            Readiness::Geprueft(_) => Urteil::ReadinessOffen,
            Readiness::NichtPruefbar(_) => Urteil::ReadinessUnbekannt,
        }
    };
    Bewertung { diff: d, nicht_lesbar, readiness: readiness.clone(), urteil }
}

/// Reparaturbericht als PDF.
pub fn bericht_pdf(before: &ScanReport, after: &ScanReport, arbeiten: &str, readiness: &Readiness, zuordnung: Zuordnung) -> Vec<u8> {
    let b = bewerten(before, after, readiness);
    let d = &b.diff;
    let mut l = Layout::new();
    let farben = pdf::farben();
    l.doc.titel_balken(&farben, crate::trs!("Reparaturbericht"), &tr!("{a} · erstellt mit ECUWerkbank", a = after.created));
    l.y = pdf::A4_H - 100.0;
    let km = |r: &ScanReport| r.km.map(|k| tr!(" bei {a} km", a = group_thousands(k))).unwrap_or_default();
    for (k, v) in [
        (crate::trs!("Kennzeichen"), after.kennzeichen.clone()),
        (crate::trs!("Fahrzeug"), after.fahrzeug.clone()),
        (crate::trs!("Fahrgestellnummer"), after.vin.clone().unwrap_or_default()),
        (crate::trs!("Vorher"), tr!("{a}{b}: {c} Fehler", a = before.created, b = km(before), c = before.total_dtcs())),
        (crate::trs!("Nachher"), tr!("{a}{b}: {c} Fehler", a = after.created, b = km(after), c = after.total_dtcs())),
    ] {
        if v.is_empty() {
            continue;
        }
        l.doc.text_rgb(MARGIN, l.y, 10.0, Font::Regular, k, (0.4, 0.4, 0.4));
        l.doc.text(MARGIN + 120.0, l.y, 10.0, Font::Bold, &v);
        l.y -= 15.0;
    }
    if zuordnung == Zuordnung::OhneVin {
        l.doc.text_rgb(MARGIN, l.y, 10.0, Font::Regular, crate::trs!("Zuordnung"), (0.4, 0.4, 0.4));
        l.doc.text_rgb(MARGIN + 120.0, l.y, 10.0, Font::Bold, crate::trs!("nicht über die Fahrgestellnummer bestätigt (vom Nutzer freigegeben)"), Stufe::Warnung.rgb());
        l.y -= 15.0;
    }
    l.y -= 6.0;
    let (txt, st) = (b.urteil.text(), b.urteil.stufe());
    l.doc.rect(MARGIN, l.y - 8.0, pdf::A4_W - 2.0 * MARGIN, 26.0, st.rgb());
    l.doc.text_rgb(MARGIN + 10.0, l.y, 12.0, Font::Bold, txt, (1.0, 1.0, 1.0));
    l.y -= 34.0;
    if !arbeiten.trim().is_empty() {
        l.heading(crate::trs!("Durchgeführte Arbeiten"));
        for line in arbeiten.lines().flat_map(|x| pdf::wrap(x, pdf::A4_W - 2.0 * MARGIN, 10.0, Font::Regular)) {
            l.ensure(14.0);
            l.doc.text(MARGIN + 6.0, l.y, 10.0, Font::Regular, &line);
            l.y -= 14.0;
        }
        l.y -= 8.0;
    }
    for (title, items, color) in [
        (crate::trs!("Behoben"), &d.gone, Stufe::Gut.rgb()),
        (crate::trs!("Noch vorhanden"), &d.still, Stufe::Warnung.rgb()),
        (crate::trs!("Neu aufgetreten"), &d.new, Stufe::Warnung.rgb()),
        (crate::trs!("Nicht nachgeprüft (Steuergerät nachher nicht lesbar)"), &d.ungeprueft, Stufe::Hinweis.rgb()),
    ] {
        if items.is_empty() {
            continue;
        }
        l.heading(&format!("{title} ({})", items.len()));
        for it in items {
            l.ensure(13.0);
            l.doc.text_rgb(MARGIN + 6.0, l.y, 9.5, Font::Bold, &it.code, color);
            let t = if it.text.is_empty() { crate::tr!("(kein Klartext)") } else { it.text.clone() };
            l.doc.text(MARGIN + 70.0, l.y, 9.0, Font::Regular, &clip(&format!("{t}  –  {}", it.module), 420.0, 9.0));
            l.y -= 13.0;
        }
        l.y -= 8.0;
    }
    if !b.nicht_lesbar.is_empty() {
        l.heading(&tr!("Nachher nicht lesbare oder fehlende Steuergeräte ({a})", a = b.nicht_lesbar.len()));
        for m in &b.nicht_lesbar {
            l.ensure(13.0);
            l.doc.text_rgb(MARGIN + 6.0, l.y, 9.5, Font::Regular, &clip(m, 480.0, 9.5), Stufe::Hinweis.rgb());
            l.y -= 13.0;
        }
        l.y -= 8.0;
    }
    match &b.readiness {
        Readiness::Geprueft(offen) if !offen.is_empty() => {
            l.heading(crate::trs!("Noch offene Abgas-Tests"));
            l.ensure(13.0);
            l.doc.text(MARGIN + 6.0, l.y, 9.5, Font::Regular, &clip(&offen.join(", "), 480.0, 9.5));
            l.y -= 13.0;
            l.doc.text_rgb(MARGIN + 6.0, l.y, 8.5, Font::Regular, crate::trs!("Diese schließen sich bei normaler Fahrt von selbst ab (für die AU nötig)."), (0.4, 0.4, 0.4));
            l.y -= 13.0;
        }
        Readiness::Geprueft(_) => {}
        Readiness::NichtPruefbar(grund) => {
            l.heading(crate::trs!("Abgas-Tests (Readiness) nicht prüfbar"));
            l.ensure(13.0);
            l.doc.text(MARGIN + 6.0, l.y, 9.0, Font::Regular, &clip(grund, 480.0, 9.0));
            l.y -= 13.0;
        }
    }
    // Eingriffe zwischen Vorher- und Nachher-Scan
    if !after.vehicle.is_empty() {
        use crate::rechte::protokoll;
        let e = protokoll::im_zeitraum(&protokoll::eingriffe(&after.vehicle), before.timestamp, after.timestamp);
        if !e.is_empty() {
            protokoll::pdf_abschnitt(&mut l, &tr!("Eingriffe zwischen den Scans ({a})", a = e.len()), &e);
        }
    }
    let n = l.doc.page_count();
    for p in 0..n {
        l.doc.text_on_page(p, MARGIN, 28.0, 8.0, Font::Regular, &tr!("ECUWerkbank · Reparaturbericht · {a} {b}", a = after.kennzeichen, b = after.vin.clone().unwrap_or_default()));
        l.doc.text_on_page(p, pdf::A4_W - MARGIN - 50.0, 28.0, 8.0, Font::Regular, &tr!("Seite {a} von {n}", a = p + 1, n = n));
    }
    l.doc.to_bytes(crate::trs!("Reparaturbericht"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_and_report_on_demo() {
        let _g = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let be = Backend::Demo;
        let db = crate::labels::LabelDb::default();
        crate::sim::reset();
        let before = crate::report::scan(&be, &db, true, |_| {}).unwrap();
        // Demo-Fehler sind evtl. schon von anderen Tests gelöscht — nur prüfen, dass Löschen klappt
        let res = clear_all(&be, &before);
        assert!(res.iter().all(|(_, r)| r.is_ok()), "{res:?}");
        let after = crate::report::scan(&be, &db, true, |_| {}).unwrap();
        assert_eq!(after.total_dtcs(), 0);
        assert!(bericht_pdf(&before, &after, "Zündspule Zyl. 3 getauscht", &Readiness::Geprueft(vec![]), Zuordnung::Bestaetigt).starts_with(b"%PDF"));
        crate::sim::reset();
    }

    fn modul(addr: u16, dtcs: Option<Vec<&str>>) -> crate::report::ModuleReport {
        crate::report::ModuleReport {
            protocol: "UDS".into(),
            address: Some(addr),
            name: format!("SG {addr:02X}"),
            dtcs: dtcs.map(|v| v.into_iter().map(|c| crate::report::DtcEntry { code: c.into(), alt: None, text: String::new(), status: String::new(), umgebung: vec![], frueher: vec![], zusatz: vec![] }).collect()),
            ..Default::default()
        }
    }

    #[test]
    fn bericht_nur_eingriffe_im_zeitraum() {
        use crate::rechte::protokoll::{self, Eintrag};
        // das PDF liest den Firmenkopf aus dem Datenordner
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _p = protokoll::test_ordner();
        let vorher = ScanReport { timestamp: 1000, ..scan(vec![]) };
        let nachher = ScanReport { timestamp: 2000, ..scan(vec![]) };
        for (id, zeit, name) in [(1, 500, "Frueher"), (2, 1500, "Waehrend"), (3, 2500, "Spaeter")] {
            protokoll::anhaengen(Some("TEST"), &Eintrag { id, zeit, name: name.into(), ..Eintrag::test() }).unwrap();
        }
        let pdf = bericht_pdf(&vorher, &nachher, "", &Readiness::Geprueft(vec![]), Zuordnung::Bestaetigt);
        let t = String::from_utf8_lossy(&pdf);
        assert!(t.contains("Waehrend"), "Eingriff im Zeitraum fehlt");
        assert!(!t.contains("Frueher") && !t.contains("Spaeter"), "nur Eingriffe zwischen den Scans");
    }

    fn scan(module: Vec<crate::report::ModuleReport>) -> ScanReport {
        ScanReport { vehicle: "TEST".into(), vin: Some("WVWZZZ1KZAW000001".into()), modules: module, ..Default::default() }
    }

    #[test]
    fn unvollstaendige_nachpruefung_ist_nicht_behoben() {
        let rd = Readiness::Geprueft(vec![]);
        let vorher = scan(vec![modul(0x01, Some(vec!["P0300"])), modul(0x17, Some(vec!["U1121"]))]);
        // leerer Nachher-Scan (z. B. Zündung aus): nichts ist nachgeprüft
        let b = bewerten(&vorher, &scan(vec![]), &rd);
        assert_eq!(b.urteil, Urteil::NichtVollstaendig);
        assert!(b.diff.gone.is_empty());
        assert_eq!(b.diff.ungeprueft.len(), 2);
        assert_eq!(b.nicht_lesbar.len(), 2);
        assert_ne!(b.urteil.text(), Urteil::AllesBehoben.text());
        // teilweise lesbar: Motor gelesen (Fehler weg), Kombi nicht lesbar
        let b = bewerten(&vorher, &scan(vec![modul(0x01, Some(vec![])), modul(0x17, None)]), &rd);
        assert_eq!(b.urteil, Urteil::NichtVollstaendig);
        assert_eq!(b.diff.gone.iter().map(|i| i.code.as_str()).collect::<Vec<_>>(), ["P0300"]);
        assert_eq!(b.diff.ungeprueft.iter().map(|i| i.code.as_str()).collect::<Vec<_>>(), ["U1121"]);
        assert_eq!(b.nicht_lesbar.len(), 1);
        // auch ohne Fehler vorher: ein fehlendes Steuergerät heißt „unvollständig“
        let ohne = scan(vec![modul(0x01, Some(vec![]))]);
        assert_eq!(bewerten(&ohne, &scan(vec![]), &rd).urteil, Urteil::NichtVollstaendig);
        // vollständig nachgeprüft
        let alle = scan(vec![modul(0x01, Some(vec![])), modul(0x17, Some(vec![]))]);
        assert_eq!(bewerten(&vorher, &alle, &rd).urteil, Urteil::AllesBehoben);
        assert_eq!(bewerten(&vorher, &alle, &Readiness::Geprueft(vec!["Katalysator".into()])).urteil, Urteil::ReadinessOffen);
        assert_eq!(bewerten(&vorher, &alle, &Readiness::NichtPruefbar("keine Antwort".into())).urteil, Urteil::ReadinessUnbekannt);
        // noch vorhanden hat Vorrang
        let noch = scan(vec![modul(0x01, Some(vec!["P0300"])), modul(0x17, None)]);
        assert_eq!(bewerten(&vorher, &noch, &rd).urteil, Urteil::NochFehler);
        assert!(bericht_pdf(&vorher, &scan(vec![]), "", &rd, Zuordnung::Bestaetigt).starts_with(b"%PDF"));
        assert!(bericht_pdf(&vorher, &scan(vec![]), "", &rd, Zuordnung::OhneVin).starts_with(b"%PDF"));
    }

    #[test]
    fn nachher_scan_muss_zum_vorher_stand_passen() {
        let a = scan(vec![]);
        assert!(gehoert_zusammen(&a, &a).is_ok());
        let anderer = ScanReport { vehicle: "ANDERS".into(), ..a.clone() };
        assert!(gehoert_zusammen(&a, &anderer).is_err());
        let andere_vin = ScanReport { vin: Some("WVWZZZ1KZAW000002".into()), ..a.clone() };
        assert!(gehoert_zusammen(&a, &andere_vin).is_err());
        let gleiche_vin = ScanReport { vin: Some(" wvwzzz1kzaw000001 ".into()), ..a.clone() };
        assert!(gehoert_zusammen(&a, &gleiche_vin).is_ok());
        for vin in [None, Some(" ".into()), Some("ungueltig".into())] {
            let ohne_gueltige_vin = ScanReport { vin, ..a.clone() };
            assert!(gehoert_zusammen(&a, &ohne_gueltige_vin).is_err());
            assert!(gehoert_zusammen(&ohne_gueltige_vin, &a).is_err());
            // fehlende VIN: nur mit ausdrücklicher Freigabe, dann „nicht bestätigt“
            assert_eq!(zuordnen(&a, &ohne_gueltige_vin, true).unwrap(), Zuordnung::OhneVin);
            assert_eq!(zuordnen(&ohne_gueltige_vin, &ohne_gueltige_vin, true).unwrap(), Zuordnung::OhneVin);
        }
        assert_eq!(zuordnen(&a, &a, true).unwrap(), Zuordnung::Bestaetigt);
        // abweichende VIN oder anderer Ordner: auch mit Freigabe nie
        assert!(zuordnen(&a, &andere_vin, true).is_err());
        assert!(zuordnen(&a, &anderer, true).is_err());
    }

    #[test]
    fn nach_fahrzeugwechsel_wird_nichts_geloescht() {
        let _g = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let be = Backend::Demo;
        let db = crate::labels::LabelDb::default();
        crate::sim::reset();
        let vorher = crate::report::scan(&be, &db, true, |_| {}).unwrap();
        assert_eq!(vorher.vin.as_deref(), Some(crate::sim::vin()));
        let n0 = crate::sim::loeschanfragen();
        // anderes Auto angeschlossen (Golf-6-Modell, andere VIN): gesperrt, nichts gesendet
        crate::sim::set_modell(crate::sim::Modell::Golf6);
        let r = loeschen_geprueft(&be, &vorher);
        let n1 = crate::sim::loeschanfragen();
        crate::sim::set_modell(crate::sim::Modell::Demo);
        assert!(format!("{:#}", r.unwrap_err()).contains("gesperrt"));
        assert_eq!(n1, n0, "keine Löschanfrage an das andere Auto");
        // Vorher-Stand ohne VIN: nicht zuzuordnen → gesperrt
        let ohne_vin = ScanReport { vin: None, ..vorher.clone() };
        assert!(loeschen_geprueft(&be, &ohne_vin).is_err());
        assert_eq!(crate::sim::loeschanfragen(), n0);
        // richtiges Auto: löscht
        let r = loeschen_geprueft(&be, &vorher).unwrap();
        assert!(r.iter().all(|(_, x)| x.is_ok()), "{r:?}");
        assert!(crate::sim::loeschanfragen() > n0);
        crate::sim::reset();
    }

    #[test]
    fn vorher_stand_gilt_erst_nach_erfolgreicher_speicherung() {
        let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let wurzel = std::env::temp_dir().join(format!("vag-rep-speichern-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wurzel);
        std::fs::create_dir_all(&wurzel).unwrap();
        // Datenordner ist eine Datei: Speichern muss scheitern (mit Pfad und Ursache)
        let kaputt = wurzel.join("keinordner");
        std::fs::write(&kaputt, b"x").unwrap();
        std::env::set_var("VAG_DATA_DIR", &kaputt);
        let mut r = scan(vec![modul(0x01, Some(vec!["P0300"]))]);
        let e = format!("{:#}", vorher_festhalten(&mut r).unwrap_err());
        assert!(e.contains("nicht gesichert") && e.contains("keinordner"), "{e}");
        // funktionierender Datenordner: Pfad zurück, Eintrag lesbar
        std::env::set_var("VAG_DATA_DIR", wurzel.join("daten"));
        let p = vorher_festhalten(&mut r).unwrap();
        assert!(crate::ablage::existiert(&p));
        std::env::remove_var("VAG_DATA_DIR");
        let _ = std::fs::remove_dir_all(&wurzel);
    }
}
