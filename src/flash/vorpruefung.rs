//! Vorprüfung vor dem Flashen: Rechte, Datei, Steuergerät, Spannung, Sicherung.

use super::plan::FlashPlan;
use crate::rechte::{self, Aktion};
use crate::tr;
use crate::transport::Backend;
use crate::uds::Uds;
use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Mindestspannung zum Flashen in Volt.
pub const MIN_SPANNUNG: f64 = 12.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Punkt {
    Rechte,
    Datei,
    Steuergeraet,
    Spannung,
    Sicherung,
}

#[derive(Debug, Clone)]
pub struct Befund {
    pub punkt: Punkt,
    pub ok: bool,
    pub text: String,
    /// Der Nutzer darf den Befund bewusst bestätigen (die GUI setzt dann `ok`).
    pub uebergehbar: bool,
}

fn befund(punkt: Punkt, ok: bool, text: String, uebergehbar: bool) -> Befund {
    Befund { punkt, ok, text, uebergehbar }
}

/// Alle Befunde stehen auf `ok`.
pub fn bereit(b: &[Befund]) -> bool {
    b.iter().all(|x| x.ok)
}

/// Aktuelle Spannung in Volt: Adapter, sonst Steuergerät (OBD PID 0x42).
pub fn spannung(be: &Backend) -> Option<f64> {
    if let Some(v) = be.adapter_spannung() {
        return Some(v);
    }
    let tp = be.open(0x7E0, 0x7E8).ok()?;
    crate::battery::sample(&crate::obd::Obd::new(&*tp)).ok()
}

fn lesen(uds: &Uds, did: u16) -> Option<String> {
    let d = uds.read_data_by_id(did).ok()?;
    Some(String::from_utf8_lossy(&d).trim_matches(|c: char| c.is_whitespace() || c == '\0').to_string())
}

/// Identität (Teilenummer F187, Hardware F191, Software F189) über eine offene Verbindung
/// lesen und mit dem Plan vergleichen. Auch der Ablauf selbst nutzt das, unmittelbar vor der
/// Programmiersitzung — so hängt „kein Byte an ein falsches Gerät“ nicht an der Oberfläche.
pub fn identitaet(uds: &Uds, plan: &FlashPlan) -> Befund {
    identitaet_vergleichen(plan, lesen(uds, 0xF187), lesen(uds, 0xF191), lesen(uds, 0xF189))
}

fn steuergeraet(be: &Backend, plan: &FlashPlan) -> Befund {
    let z = &plan.ziel;
    if z.tx == 0 || z.rx == 0 {
        return befund(Punkt::Steuergeraet, false, tr!("Kein Steuergerät festgelegt (Anfrage-/Antwort-ID fehlen)."), false);
    }
    // Abgebrochener Lauf mit genau diesem Plan: das Gerät steckt im Bootloader, die Anwendung
    // (und mit ihr die Kennung) fehlt. Die Identitätsprüfung entfällt — ausdrücklich bestätigen.
    let fz = rechte::sitzung::fahrzeug().unwrap_or_default();
    if super::ablauf::wiederaufnahme_stand(&fz, z.tx).is_some_and(|p| p == *plan) {
        return befund(
            Punkt::Steuergeraet,
            false,
            tr!("Wiederaufnahme: das Steuergerät steckt nach einem Abbruch im Bootloader — die Identitätsprüfung entfällt (der Plan ist derselbe wie beim Abbruch)."),
            true,
        );
    }
    let tp = match be.open(z.tx, z.rx) {
        Ok(t) => t,
        Err(e) => return befund(Punkt::Steuergeraet, false, tr!("Steuergerät nicht erreichbar: {e}", e = e), false),
    };
    let uds = Uds::new(&*tp).mit_tx(z.tx);
    identitaet(&uds, plan)
}

fn identitaet_vergleichen(plan: &FlashPlan, teil: Option<String>, hw: Option<String>, sw: Option<String>) -> Befund {
    let z = &plan.ziel;
    if teil.is_none() && hw.is_none() && sw.is_none() {
        return befund(Punkt::Steuergeraet, false, tr!("Steuergerät antwortet nicht."), false);
    }
    let mut hart = Vec::new();
    let mut weich = Vec::new();
    let mut pruefe = |name: &str, soll: Option<&str>, ist: &Option<String>| match soll.filter(|s| !s.is_empty()) {
        None => weich.push(tr!("{n}: im Plan nicht angegeben", n = name)),
        Some(s) if ist.as_deref() == Some(s) => {}
        Some(s) => hart.push(tr!("{n}: erwartet {s}, gelesen {i}", n = name, s = s, i = ist.as_deref().unwrap_or("-"))),
    };
    pruefe(&tr!("Teilenummer"), z.teilenummer.as_deref(), &teil);
    pruefe(&tr!("Hardware"), z.hardware.as_deref(), &hw);
    if z.software_vorher.is_empty() {
        weich.push(tr!("Software: im Plan nicht angegeben"));
    } else if !z.software_vorher.iter().any(|s| Some(s) == sw.as_ref()) {
        hart.push(tr!("Software: erwartet {s}, gelesen {i}", s = z.software_vorher.join("/"), i = sw.as_deref().unwrap_or("-")));
    }
    if !hart.is_empty() {
        return befund(Punkt::Steuergeraet, false, hart.join("; "), false);
    }
    if !weich.is_empty() {
        return befund(Punkt::Steuergeraet, false, weich.join("; "), true);
    }
    befund(Punkt::Steuergeraet, true, tr!("Steuergerät passt zum Plan."), false)
}

/// Notiz der Sicherung, die [`sicherung_anlegen`] vor dem Flashen anlegt (ein Steuergerät).
pub const NOTIZ_VOR_DEM_FLASHEN: &str = "vor dem Flashen";

/// Kennungen, die zur Identität gehören (Teilenummer, Software, Hardware, Codierung) —
/// sie werden immer mitgesichert, auch wenn die Anpassungsbereiche nichts hergeben.
const IDENT_DIDS: &[u16] = &[0xF187, 0xF189, 0xF191, 0xF18C, 0xF197, 0x0600];

/// Eine vorhandene Sicherung (Kennung/Codierung/Anpassungen) dieses Steuergeräts im
/// Fahrzeugordner: komplette Anpassungs-Sicherung, Sicherung vor dem Flashen oder
/// Codierungs-Sicherung mit diesem Gerät. Ohne Fahrzeug: keine (nicht zuordenbar).
pub fn sicherung_finden(fz: &str, tx: u16) -> Option<PathBuf> {
    if fz.trim().is_empty() {
        return None;
    }
    for (p, s) in crate::anpassung::liste(fz) {
        if (s.vollstaendig() || s.notiz == NOTIZ_VOR_DEM_FLASHEN) && crate::anpassung::geraet_finden(&s, tx).is_some_and(|g| !g.kennungen.is_empty()) {
            return Some(p);
        }
    }
    let mut codierung: Vec<(PathBuf, u64)> = crate::ablage::liste(&crate::backup::backup_dir(fz))
        .into_iter()
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .filter_map(|p| crate::backup::load(&p).ok().filter(|b| b.entries.iter().any(|e| e.tx == tx && e.did.is_some() && !e.data_hex.is_empty())).map(|b| (p, b.timestamp)))
        .collect();
    codierung.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
    codierung.into_iter().next().map(|(p, _)| p)
}

/// Sicherung dieses einen Steuergeräts anlegen (nur lesen): Identität und Codierung
/// ([`IDENT_DIDS`]) und die Anpassungsbereiche wie in [`crate::anpassung`]. Abgelegt als
/// Anpassungs-Sicherung im Fahrzeugordner (Notiz [`NOTIZ_VOR_DEM_FLASHEN`]).
pub fn sicherung_anlegen(be: &Backend, fz: &str, tx: u16, rx: u16) -> Result<PathBuf> {
    if fz.trim().is_empty() {
        bail!(tr!("Kein Fahrzeug gewählt — die Sicherung lässt sich keinem Fahrzeug zuordnen."));
    }
    let mut kennungen: BTreeMap<u16, Vec<u8>> = BTreeMap::new();
    // in Tests nur ein kleiner Bereich (alle Bereiche dauern auch simuliert lange)
    let bereiche: &[(u16, u16)] = if cfg!(test) { &[(0x0100, 0x0101)] } else { crate::anpassung::BEREICHE };
    for &(von, bis) in bereiche {
        match crate::service::schnappschuss(be, tx, rx, von, bis, |_, _| {}) {
            Ok(t) => kennungen.extend(t),
            Err(_) => break,
        }
    }
    let tp = be.open(tx, rx)?;
    let uds = Uds::new(&*tp).mit_tx(tx);
    for &did in IDENT_DIDS {
        if let Ok(d) = uds.read_data_by_id(did) {
            kennungen.insert(did, d);
        }
    }
    drop(tp);
    if kennungen.is_empty() {
        bail!(tr!("Das Steuergerät gibt nichts zum Sichern her (keine Kennung lesbar)."));
    }
    let teil = kennungen.get(&0xF187).map(|d| crate::backup::ascii(d)).unwrap_or_default();
    let g = crate::anpassung::Geraet {
        name: String::new(),
        tx,
        rx,
        kennungen: kennungen.iter().map(|(k, v)| (format!("{k:04X}"), crate::backup::hex(v))).collect(),
        tp20: None,
        teil,
    };
    let s = crate::anpassung::Sicherung {
        created: crate::report::now_local(),
        timestamp: crate::report::unix_now(),
        vehicle: fz.to_string(),
        geraete: vec![g],
        notiz: NOTIZ_VOR_DEM_FLASHEN.into(),
    };
    crate::anpassung::speichern(&s)
}

/// Führt alle Prüfungen aus. Die Sicherung wird im Ordner des aktuellen Fahrzeugs gesucht
/// ([`sicherung_finden`]), nicht behauptet.
pub fn pruefen(be: &Backend, plan: &FlashPlan) -> Vec<Befund> {
    let mut v = Vec::new();
    let darf = rechte::darf(Aktion::Flashen, be.ist_simulation());
    v.push(befund(
        Punkt::Rechte,
        darf,
        if darf { tr!("Flashen ist freigeschaltet.") } else { tr!("Für das Flashen fehlt die Freigabe.") },
        false,
    ));
    let mut mangel = plan.pruefen_datei();
    if let Err(e) = plan.ausfuehrbar() {
        let t = e.to_string();
        if !mangel.contains(&t) {
            mangel.push(t);
        }
    }
    v.push(if mangel.is_empty() {
        befund(Punkt::Datei, true, tr!("Datei und Freischaltverfahren in Ordnung."), false)
    } else {
        befund(Punkt::Datei, false, mangel.join(" "), false)
    });
    v.push(steuergeraet(be, plan));
    v.push(match spannung(be) {
        Some(u) if u >= MIN_SPANNUNG => befund(Punkt::Spannung, true, tr!("Spannung {u} V.", u = format!("{u:.1}")), false),
        Some(u) => befund(
            Punkt::Spannung,
            false,
            tr!("Spannung {u} V ist zu niedrig (mindestens 12,5 V) — Ladegerät anschließen.", u = format!("{u:.1}")),
            false,
        ),
        None => befund(Punkt::Spannung, false, tr!("Ladegerät bestätigen"), true),
    });
    let fz = rechte::sitzung::fahrzeug().unwrap_or_default();
    v.push(match sicherung_finden(&fz, plan.ziel.tx) {
        Some(p) => befund(
            Punkt::Sicherung,
            true,
            tr!("Sicherung liegt vor: {a}", a = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            false,
        ),
        None if fz.trim().is_empty() => befund(Punkt::Sicherung, false, tr!("Kein Fahrzeug gewählt — eine Sicherung lässt sich nicht zuordnen."), false),
        None => befund(Punkt::Sicherung, false, tr!("Keine Sicherung dieses Steuergeräts im Fahrzeugordner — bitte zuerst sichern."), false),
    });
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flash::plan::*;
    use std::path::PathBuf;

    fn plan(teil: &str, frei: Freischaltung) -> FlashPlan {
        FlashPlan {
            ziel: Ziel {
                tx: crate::sim_flash::TX,
                rx: crate::sim_flash::RX,
                teilenummer: Some(teil.into()),
                hardware: Some("H01".into()),
                software_vorher: vec!["0001".into()],
                software_neu: Some("0002".into()),
            },
            bloecke: vec![Block { adresse: 0x1000, daten: vec![1, 2, 3, 4], format: 0, loeschen: None, pruefsumme: None }],
            freischaltung: frei,
            routinen: Routinen::default(),
            herkunft: Herkunft { datei: PathBuf::new(), format: DateiFormat::Bin, sha256: String::new(), quelle: Quelle::Frei },
        }
    }

    struct Wache {
        _a: std::sync::MutexGuard<'static, ()>,
        _b: std::sync::MutexGuard<'static, ()>,
        _w: crate::rechte::sitzung::TestWache,
    }

    /// Eigener Datenordner, Testsitzung mit Fahrzeug „VPFZ“, Simulation frisch.
    fn sperren() -> Wache {
        let a = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let b = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("vag-vorpr-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("VAG_DATA_DIR", &dir);
        crate::sim_flash::zuruecksetzen();
        let w = crate::rechte::sitzung::test_sitzung("F", crate::rechte::Stufe::Flashen);
        crate::rechte::fahrzeug_setzen(Some("VPFZ".into()));
        Wache { _a: a, _b: b, _w: w }
    }

    fn sicherung(b: &[Befund]) -> &Befund {
        b.iter().find(|x| x.punkt == Punkt::Sicherung).unwrap()
    }

    #[test]
    fn pruefung_demo_bereit() {
        let _g = sperren();
        sicherung_anlegen(&Backend::Demo, "VPFZ", crate::sim_flash::TX, crate::sim_flash::RX).unwrap();
        let b = pruefen(&Backend::Demo, &plan("5Q0000000T", Freischaltung::Keine));
        assert!(bereit(&b), "{b:?}");
    }

    /// Die Sicherung wird im Fahrzeugordner gesucht, nicht behauptet; fehlt sie, legt
    /// `sicherung_anlegen` sie an (nur lesen am Steuergerät).
    #[test]
    fn sicherung_wird_gesucht_und_angelegt() {
        let _g = sperren();
        let p = plan("5Q0000000T", Freischaltung::Keine);
        let s = sicherung(&pruefen(&Backend::Demo, &p)).clone();
        assert!(!s.ok && !s.uebergehbar, "{s:?}");
        assert!(sicherung_finden("VPFZ", crate::sim_flash::TX).is_none());
        // Sicherung eines anderen Steuergeräts zählt nicht
        let anderes = crate::anpassung::Sicherung {
            created: String::new(),
            timestamp: 1,
            vehicle: "VPFZ".into(),
            geraete: vec![crate::anpassung::Geraet { name: String::new(), tx: 0x714, rx: 0x77E, kennungen: [("F187".to_string(), "41".to_string())].into(), tp20: None, teil: String::new() }],
            notiz: String::new(),
        };
        crate::anpassung::speichern(&anderes).unwrap();
        assert!(sicherung_finden("VPFZ", crate::sim_flash::TX).is_none());
        let pfad = sicherung_anlegen(&Backend::Demo, "VPFZ", crate::sim_flash::TX, crate::sim_flash::RX).unwrap();
        assert!(crate::ablage::existiert(&pfad));
        assert_eq!(sicherung_finden("VPFZ", crate::sim_flash::TX), Some(pfad));
        let s = sicherung(&pruefen(&Backend::Demo, &p)).clone();
        assert!(s.ok, "{s:?}");
        // ohne Fahrzeug lässt sich nichts zuordnen
        assert!(sicherung_finden("", crate::sim_flash::TX).is_none());
        assert!(sicherung_anlegen(&Backend::Demo, "", crate::sim_flash::TX, crate::sim_flash::RX).is_err());
    }

    #[test]
    fn falsche_teilenummer_nicht_bereit() {
        let _g = sperren();
        let b = pruefen(&Backend::Demo, &plan("1K0000000X", Freischaltung::Keine));
        let s = b.iter().find(|x| x.punkt == Punkt::Steuergeraet).unwrap();
        assert!(!s.ok && !s.uebergehbar, "{s:?}");
        assert!(!bereit(&b));
    }

    #[test]
    fn ohne_verfahren_nicht_bereit() {
        let _g = sperren();
        let b = pruefen(&Backend::Demo, &plan("5Q0000000T", Freischaltung::Unbekannt));
        let d = b.iter().find(|x| x.punkt == Punkt::Datei).unwrap();
        assert!(!d.ok, "{d:?}");
        assert!(!bereit(&b));
    }

    #[test]
    fn spannung_aus_simulation() {
        let _g = sperren();
        let v = spannung(&Backend::Demo).expect("Messwert");
        assert!(v >= 12.5, "{v}");
    }
}
