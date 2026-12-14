//! Vorprüfung vor dem Flashen: Rechte, Datei, Steuergerät, Spannung, Sicherung.

use super::plan::FlashPlan;
use crate::rechte::{self, Aktion};
use crate::tr;
use crate::transport::Backend;
use crate::uds::Uds;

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

/// Führt alle Prüfungen aus. `geladen_ok`: die Sicherung des Steuergeräts liegt vor.
pub fn pruefen(be: &Backend, plan: &FlashPlan, geladen_ok: bool) -> Vec<Befund> {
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
    v.push(befund(
        Punkt::Sicherung,
        geladen_ok,
        if geladen_ok { tr!("Sicherung liegt vor.") } else { tr!("Es liegt keine Sicherung des Steuergeräts vor.") },
        false,
    ));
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

    fn sperren() -> (std::sync::MutexGuard<'static, ()>, std::sync::MutexGuard<'static, ()>) {
        let a = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let b = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::sim_flash::zuruecksetzen();
        (a, b)
    }

    #[test]
    fn pruefung_demo_bereit() {
        let _g = sperren();
        let b = pruefen(&Backend::Demo, &plan("5Q0000000T", Freischaltung::Keine), true);
        assert!(bereit(&b), "{b:?}");
    }

    #[test]
    fn falsche_teilenummer_nicht_bereit() {
        let _g = sperren();
        let b = pruefen(&Backend::Demo, &plan("1K0000000X", Freischaltung::Keine), true);
        let s = b.iter().find(|x| x.punkt == Punkt::Steuergeraet).unwrap();
        assert!(!s.ok && !s.uebergehbar, "{s:?}");
        assert!(!bereit(&b));
    }

    #[test]
    fn ohne_verfahren_nicht_bereit() {
        let _g = sperren();
        let b = pruefen(&Backend::Demo, &plan("5Q0000000T", Freischaltung::Unbekannt), true);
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
