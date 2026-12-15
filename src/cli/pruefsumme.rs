//! CLI: Prüfsumme einer lokalen Datei nach einem Plugin-Profil prüfen oder
//! korrigieren. Anders als die meisten anderen Befehle fasst dieser Befehl
//! nie das Fahrzeug an — er liest/schreibt ausschließlich die angegebene
//! Datei auf der Festplatte. Aus main.rs ausgelagert (siehe andere
//! `src/cli/*.rs`-Module).

use super::*;
use ecu_werkbank::plugins;
use ecu_werkbank::pruefsumme;

/// Sucht ein Prüfsummen-Profil mit diesem Namen (ohne Rücksicht auf
/// Groß-/Kleinschreibung, wie [`plugins::Plugin::funktion`]) über alle
/// erfolgreich geladenen Plugins hinweg. Definieren zwei Plugins ein Profil
/// mit demselben Namen, gilt das zuerst gefundene (Ordner-Reihenfolge) —
/// ein bewusst einfach gehaltener Sonderfall, keine Fehlermeldung.
fn profil_finden(name: &str) -> Result<pruefsumme::Profil> {
    let (gut, _) = plugins::alle();
    let treffer = gut.iter().find_map(|p| p.pruefsummen.iter().find(|pr| pr.name.eq_ignore_ascii_case(name)).cloned());
    treffer.ok_or_else(|| {
        let namen: Vec<String> = gut.iter().flat_map(|p| p.pruefsummen.iter().map(|pr| pr.name.clone())).collect();
        if namen.is_empty() {
            anyhow::anyhow!(tr!("Prüfsummen-Profil „{a}“ nicht gefunden — keine Plugins mit Prüfsummen-Profilen geladen (Plugin-Ordner: {b}).", a = name, b = plugins::ordner().display()))
        } else {
            anyhow::anyhow!(tr!("Prüfsummen-Profil „{a}“ nicht gefunden. Vorhandene Profile: {b}", a = name, b = namen.join(", ")))
        }
    })
}

pub(super) fn pruefsumme_cmd(aktion: PruefsummeAktion) -> Result<()> {
    match aktion {
        PruefsummeAktion::Pruefen { datei, profil } => {
            let bild = std::fs::read(&datei).with_context(|| tr!("{a} lesen", a = datei.display()))?;
            let p = profil_finden(&profil)?;
            let befund = pruefsumme::pruefen(&bild, &p)?;
            if befund.ok {
                println!("{}", tr!("{a}: Prüfsumme „{b}“ ist richtig ({c}).", a = datei.display(), b = profil, c = format!("{:#X}", befund.gefunden)));
            } else {
                println!(
                    "{}",
                    tr!(
                        "{a}: Prüfsumme „{b}“ ist falsch — gefunden {c}, erwartet {d}.",
                        a = datei.display(),
                        b = profil,
                        c = format!("{:#X}", befund.gefunden),
                        d = format!("{:#X}", befund.erwartet)
                    )
                );
            }
            Ok(())
        }
        PruefsummeAktion::Korrigieren { datei, profil } => {
            let mut bild = std::fs::read(&datei).with_context(|| tr!("{a} lesen", a = datei.display()))?;
            let p = profil_finden(&profil)?;
            let geaendert = pruefsumme::korrigieren(&mut bild, &p)?;
            if geaendert {
                std::fs::write(&datei, &bild).with_context(|| tr!("{a} schreiben", a = datei.display()))?;
                println!("{}", tr!("{a}: Prüfsumme „{b}“ korrigiert.", a = datei.display(), b = profil));
            } else {
                println!("{}", tr!("{a}: Prüfsumme „{b}“ war bereits korrekt — nichts geschrieben.", a = datei.display(), b = profil));
            }
            Ok(())
        }
    }
}
