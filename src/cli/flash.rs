//! CLI: Flashen. `flash plan` zeigt Plan und Vorprüfung (nur lesen); `flash` selbst
//! läuft ausschließlich gegen die Simulation — am echten Auto nur über die Oberfläche.
//! Aus main.rs ausgelagert; Aufruf über `enum Command` in main.rs.

use super::*;
use ecu_werkbank::flash::{self, vorpruefung, FlashPlan};
use std::path::Path;

/// Plan aus der Datei: freie Formate mit Beschreibung, ODX/PDX als Sitzungsliste.
fn plaene_laden(datei: &Path) -> Result<Vec<(String, FlashPlan, Vec<String>)>> {
    let ext = datei.extension().and_then(|e| e.to_str()).map(str::to_lowercase).unwrap_or_default();
    if matches!(ext.as_str(), "odx" | "pdx") {
        return Ok(flash::sessions(datei)?.into_iter().map(|s| (s.name, s.plan, s.hinweise)).collect());
    }
    Ok(vec![(String::new(), flash::laden(datei)?, Vec::new())])
}

fn plan_zeigen(plan: &FlashPlan) {
    println!("{}", tr!("Ziel: {a} → {b}", a = format!("{:#05x}", plan.ziel.tx), b = format!("{:#05x}", plan.ziel.rx)));
    println!("{}", tr!("Blöcke: {n}", n = plan.bloecke.len()));
    for (i, b) in plan.bloecke.iter().enumerate() {
        println!("{}", tr!("  Block {i}: {a}–{b} ({n} Byte)", i = i + 1, a = format!("{:#010x}", b.adresse), b = format!("{:#010x}", b.ende().saturating_sub(1)), n = b.daten.len()));
    }
    println!("{}", tr!("Gesamt: {n} Byte", n = plan.gesamt_bytes()));
}

/// Fahrzeug für Sicherung und Abbruchstand: über die VIN bzw. das aktive Fahrzeug. Nur mit
/// `anlegen` wird ein neues Fahrzeug angelegt (dann soll ja eine Sicherung hinein).
fn fahrzeug_waehlen(be: &Backend, anlegen: bool) -> Result<Option<String>> {
    if anlegen {
        return Ok(Some(fahrzeug_fuer(be, None)?.key));
    }
    let per_vin = ecu_werkbank::profil::quick_vin(be).and_then(|v| ecu_werkbank::vehicle::find_by_vin(&v)).map(|v| v.key);
    Ok(per_vin.or_else(load_active))
}

/// Fahrzeug setzen und — mit `--sicherung` — die Sicherung des Steuergeräts anlegen, falls
/// im Fahrzeugordner noch keine liegt (nur lesen am Steuergerät).
fn sicherung_vorbereiten(be: &Backend, plan: &FlashPlan, sicherung: bool) -> Result<()> {
    let fz = fahrzeug_waehlen(be, sicherung)?;
    ecu_werkbank::rechte::fahrzeug_setzen(fz.clone());
    if let (true, Some(fz)) = (sicherung, fz) {
        if plan.ziel.tx != 0 && vorpruefung::sicherung_finden(&fz, plan.ziel.tx).is_none() {
            let p = vorpruefung::sicherung_anlegen(be, &fz, plan.ziel.tx, plan.ziel.rx)?;
            println!("{}", tr!("Sicherung angelegt: {a}", a = p.display()));
        }
    }
    Ok(())
}

fn befunde_zeigen(b: &[vorpruefung::Befund]) {
    println!("{}", tr!("Vorprüfung:"));
    for x in b {
        let (zeichen, farbe) = if x.ok { ("✔", "32") } else { ("✘", "31") };
        let zusatz = if !x.ok && x.uebergehbar { tr!(" (bestätigen mit --bestaetigen)") } else { String::new() };
        println!("  \x1b[{farbe}m{zeichen}\x1b[0m {}{zusatz}", x.text);
    }
}

/// `flash plan <datei>`: nur lesen. Die Vorprüfung fragt das Steuergerät (Kennung, Spannung)
/// über die gewählte Verbindung, schreibt aber nie. `geraet`/`rx`: Ziel für Pläne ohne
/// eigenes Steuergerät (ODX/PDX).
pub(super) fn flash_plan_cmd(be: &Backend, datei: &Path, geraet: Option<u16>, rx: Option<u16>, sicherung: bool) -> Result<()> {
    for (name, mut plan, hinweise) in plaene_laden(datei)? {
        if !name.is_empty() {
            println!("{}", tr!("Sitzung: {a}", a = name));
        }
        if let Some(g) = geraet {
            plan.ziel_festlegen(g, rx)?;
        }
        sicherung_vorbereiten(be, &plan, sicherung)?;
        plan_zeigen(&plan);
        for h in &hinweise {
            println!("  {h}");
        }
        befunde_zeigen(&vorpruefung::pruefen(be, &plan));
    }
    Ok(())
}

/// `flash <datei> --geraet <adr>`: nur Simulation. Die Prüfung steht vor jedem Buszugriff.
pub(super) fn flash_cmd(be: &Backend, datei: &Path, geraet: u16, rx: Option<u16>, sicherung: bool, bestaetigen: bool) -> Result<()> {
    if !be.ist_simulation() {
        anyhow::bail!(tr!("Flashen am echten Auto geht nur in der Oberfläche (Reiter Flashen, mit PIN-Bestätigung). Die Kommandozeile flasht nur die Simulation (-t demo)."));
    }
    let mut plaene = plaene_laden(datei)?;
    if plaene.len() != 1 {
        anyhow::bail!(tr!("Die Datei enthält mehrere Sitzungen — Auswahl in der Oberfläche."));
    }
    let (_, mut plan, _) = plaene.remove(0);
    // Pläne ohne eigenes Ziel (ODX/PDX) bekommen es hier; sonst muss es passen
    plan.ziel_festlegen(geraet, rx)?;
    plan_zeigen(&plan);
    sicherung_vorbereiten(be, &plan, sicherung)?;
    let mut befunde = vorpruefung::pruefen(be, &plan);
    befunde_zeigen(&befunde);
    if bestaetigen {
        for b in befunde.iter_mut().filter(|b| b.uebergehbar) {
            b.ok = true;
        }
    }
    if !vorpruefung::bereit(&befunde) {
        anyhow::bail!(tr!("Vorprüfung nicht bestanden — es wurde nichts geschrieben."));
    }
    let a = flash::flashen(be, &plan, None, |s| eprintln!("  {s:?}"))?;
    println!("{}", tr!("Fertig in {a} s. Software vorher: {b}, nachher: {c}, Fehler danach: {d}", a = a.dauer_s, b = a.software_vorher.join("/"), c = a.software_nachher.join("/"), d = a.fehler_danach));
    Ok(())
}
