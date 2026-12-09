//! Marke aus der Fahrgestellnummer (WMI = erste 3 Zeichen, ISO 3780, öffentlich
//! vergeben) — mit einem Hinweis, was ECUWerkbank bei dieser Marke kann.

use crate::tr;

/// Bekannte Herstellerkennungen (Auswahl häufiger Marken in Europa).
const WMI: &[(&str, &str)] = &[
    ("WVW", "Volkswagen"), ("WV1", "Volkswagen Nutzfahrzeuge"), ("WV2", "Volkswagen Nutzfahrzeuge"), ("WV3", "Volkswagen Nutzfahrzeuge"),
    ("WAU", "Audi"), ("WA1", "Audi"), ("TRU", "Audi"), ("WUA", "Audi Sport"),
    ("VSS", "Seat/Cupra"), ("TMB", "Škoda"), ("WP0", "Porsche"), ("WP1", "Porsche"),
    ("WBA", "BMW"), ("WBS", "BMW M"), ("WBY", "BMW i"), ("WMW", "Mini"),
    ("WDB", "Mercedes-Benz"), ("WDD", "Mercedes-Benz"), ("WDC", "Mercedes-Benz"), ("WDF", "Mercedes-Benz"), ("W1K", "Mercedes-Benz"), ("W1N", "Mercedes-Benz"), ("W1V", "Mercedes-Benz"),
    ("W0L", "Opel"), ("W0V", "Opel"), ("WF0", "Ford"), ("WF1", "Ford"),
    ("VF1", "Renault"), ("UU1", "Dacia"), ("VF3", "Peugeot"), ("VF7", "Citroën"), ("VR3", "Peugeot"),
    ("ZFA", "Fiat"), ("ZAR", "Alfa Romeo"), ("YV1", "Volvo"), ("YS3", "Saab"),
    ("JTD", "Toyota"), ("JT1", "Toyota"), ("SB1", "Toyota"), ("NMT", "Toyota"), ("JHM", "Honda"), ("JMZ", "Mazda"), ("JN1", "Nissan"), ("SJN", "Nissan"),
    ("KMH", "Hyundai"), ("TMA", "Hyundai"), ("KNA", "Kia"), ("U5Y", "Kia"),
    ("5YJ", "Tesla"), ("LRW", "Tesla"), ("XW8", "Volkswagen (Russland)"),
];

/// Marke zur Fahrgestellnummer, falls bekannt.
pub fn aus_vin(vin: &str) -> Option<&'static str> {
    let w = vin.get(..3)?.to_ascii_uppercase();
    WMI.iter().find(|(k, _)| *k == w).map(|(_, m)| *m)
}

/// Modelljahr aus der 10. Stelle (ISO 3779). Der Buchstabe wiederholt sich alle
/// 30 Jahre; genommen wird das jüngste Jahr, das nicht in der Zukunft liegt.
pub fn modelljahr(vin: &str, jetzt: u16) -> Option<u16> {
    if vin.len() != 17 {
        return None;
    }
    const CODES: &str = "ABCDEFGHJKLMNPRSTVWXY123456789";
    let c = vin.as_bytes()[9].to_ascii_uppercase() as char;
    let i = CODES.find(c)? as u16;
    let mut jahr = 1980 + i;
    while jahr + 30 <= jetzt + 1 {
        jahr += 30;
    }
    Some(jahr)
}

/// VW-Typ aus Stelle 7–8 (bei VW, nicht bei anderen Konzernmarken). Nur
/// verbreitete, eindeutige Typen; sonst `None`.
pub fn vw_modell(vin: &str) -> Option<&'static str> {
    if !matches!(vin.get(..3)?.to_ascii_uppercase().as_str(), "WVW" | "WV1" | "WV2") {
        return None;
    }
    let typ = vin.get(6..8)?.to_ascii_uppercase();
    Some(match typ.as_str() {
        "1H" => "Golf 3",
        "1J" => "Golf 4",
        "1K" => "Golf 5/6",
        "5K" => "Golf 6",
        "AU" | "5G" => "Golf 7",
        "CD" => "Golf 8",
        "6N" => "Polo (6N)",
        "9N" => "Polo (9N)",
        "6R" => "Polo (6R)",
        "6C" => "Polo (6C)",
        "AW" => "Polo (AW)",
        "3B" => "Passat (B5)",
        "3C" => "Passat (B6/B7)",
        "3G" => "Passat (B8)",
        "1T" | "5T" => "Touran",
        "5N" | "AD" => "Tiguan",
        "7N" => "Sharan",
        "7H" | "7E" => "Transporter (T5)",
        "7L" | "7P" => "Touareg",
        "13" => "Scirocco",
        "5C" => "Beetle",
        "AA" => "up!",
        _ => return None,
    })
}

/// Kurzname aus der Fahrgestellnummer, z. B. „VW Polo (6R) · 2013“ oder
/// „Ford · 2013“. `None`, wenn nicht einmal die Marke bekannt ist.
pub fn kurzname(vin: &str, jetzt: u16) -> Option<String> {
    let marke = aus_vin(vin)?;
    let name = match vw_modell(vin) {
        Some(m) => format!("VW {m}"),
        None => marke.to_string(),
    };
    Some(match modelljahr(vin, jetzt) {
        Some(j) => format!("{name} · {j}"),
        None => name,
    })
}

/// Gehört die Marke zum VW-Konzern (volle Diagnose mit TP 2.0/UDS)?
pub fn ist_vw_konzern(marke: &str) -> bool {
    ["Volkswagen", "Audi", "Seat", "Škoda", "Porsche"].iter().any(|m| marke.starts_with(m))
}

/// Was ECUWerkbank bei dieser Marke kann (für „Andere Marken“).
pub fn hinweis(marke: &str) -> String {
    match marke {
        m if ist_vw_konzern(m) => tr!("VW-Konzern: Für alle Steuergeräte mit Namen, Codierung und Anpassung besser Diagnose → Steuergeräte nutzen."),
        "BMW" | "BMW M" | "BMW i" | "Mini" => tr!("BMW/Mini nutzen eine eigene Adressierung (Tester 0x6F1 mit Zieladresse im ersten Byte). Mit einem CAN-Adapter fragt die Suche sie mit ab; über ELM327 wird meist nur das Motorsteuergerät über OBD gefunden."),
        "Mercedes-Benz" => tr!("Mercedes: UDS mit 11-Bit-Adressen wird gefunden; Texte zu Herstellerfehlern nur aus eigenen Datenpaketen."),
        "Opel" => tr!("Opel: neuere Modelle (UDS) werden gefunden; ältere mit GMLAN-Diagnose nur über OBD."),
        "Tesla" => tr!("Tesla: kaum OBD-Diagnose über die Buchse — wenig zu erwarten."),
        _ => tr!("Genormte Diagnose (OBD-II, UDS-Kennungen F1xx, Fehlerspeicher); Herstellertexte nur aus eigenen Datenpaketen."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marken() {
        assert_eq!(aus_vin("WVWZZZ1KZAM000017"), Some("Volkswagen"));
        assert_eq!(aus_vin("wdd2050421a000000"), Some("Mercedes-Benz"));
        assert_eq!(aus_vin("WBA8E1C50JA000000"), Some("BMW"));
        assert_eq!(aus_vin("XXX"), None);
        assert_eq!(aus_vin("W"), None);
        assert!(ist_vw_konzern("Škoda") && ist_vw_konzern("Seat/Cupra") && !ist_vw_konzern("BMW"));
        assert!(hinweis("BMW").contains("0x6F1"));
        assert_eq!(modelljahr("WVWZZZ6RZDY000000", 2026), Some(2013));
        assert_eq!(modelljahr("WVWZZZ1KZAW000001", 2026), Some(2010));
        assert_eq!(modelljahr("WVWZZZ1JZ1W000000", 2026), Some(2001));
        assert_eq!(modelljahr("WVWZZZAWZTY000000", 2026), Some(2026));
        assert_eq!(modelljahr("kurz", 2026), None);
        assert_eq!(kurzname("WVWZZZ6RZDY000000", 2026).as_deref(), Some("VW Polo (6R) · 2013"));
        assert_eq!(kurzname("WF0XXXGCDX0000000", 2026).as_deref(), Some("Ford · 1999"));
        assert_eq!(kurzname("WF0XXXGCD00000000", 2026).as_deref(), Some("Ford"), "0 ist kein Jahrescode");
        assert_eq!(kurzname("TMBZZZ1Z0D0000000", 2026).as_deref(), Some("Škoda · 2013"));
        assert_eq!(kurzname("XXXZZZ6RZDY000000", 2026), None);
    }
}
