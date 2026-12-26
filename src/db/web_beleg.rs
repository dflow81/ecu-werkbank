//! Parser für Web-Diagnosenachweise aus dem Textkatalog-Import
//! (`[rod_textkatalog]`, Schlüssel `Web/<Tabelle>.tsv/<Zeile>`) — analog zu
//! `asam_katalog.rs`, aber eigenes Format: der Wert ist
//! `Kategorie | Feld: Wert | Feld: Wert …`, wobei ein einzelnes Feld selbst
//! `" | "` enthalten kann (z. B. mehrere Quell-URLs). Ein Aufsplitten an
//! jedem `" | "` würde solche Felder falsch zerlegen — deshalb zählt nur eine
//! Fundstelle als Feldgrenze, der unmittelbar ein bekanntes Label mit `": "`
//! folgt (siehe [`felder_parsen`]).
//!
//! Wie beim ASAM-Katalog gilt: die normale Kennung→Text-Zeile im Textkatalog
//! bleibt für JEDEN Eintrag erhalten (Volltextsuche), unabhängig davon, ob
//! die strukturierte Zuordnung hier gelingt. Ein nicht erkennbares Format
//! überspringt nur die Struktur, nie den Import.

use anyhow::Result;
use rusqlite::params;

/// Bekannte Label der Web-Diagnosenachweise — alle Spaltennamen, die in den
/// Quelltabellen (`Nachweise/*.tsv`, siehe `logs/uds-ev-ergaenzung.zip`)
/// vorkommen. Unbekannte Labels werden nie erzeugt, aber ein zukünftiges
/// Label in neuen Tabellen darf den Import nicht brechen — es landet dann
/// einfach nicht einzeln aufgeschlüsselt (siehe [`felder_parsen`]).
const LABELS: &[&str] = &[
    "Adresse",
    "SW-Teilenummer",
    "ASAM-Kennung",
    "ASAM-Version",
    "Antwortdaten in Byte",
    "Antwortdatenlängen",
    "Antwortquelle",
    "Antwortquellen",
    "Anzeigeindex",
    "Basiskennung",
    "Bedeutung",
    "Begründung",
    "Belegart",
    "Belegstand",
    "Beobachteter Wert",
    "Beobachtung",
    "Beschreibung",
    "Bezeichnung",
    "Bezeichnung der Referenz",
    "CAN-Anfrage",
    "CAN-Antwortfilter",
    "CAN-RX",
    "CAN-TX",
    "CLB",
    "DID",
    "DID hex",
    "DTC",
    "Debug",
    "Debugfilter (JSON)",
    "Definitionsquellen",
    "Diagnoseadresse",
    "Diagnoseadresse hex",
    "Diagnoseebene laut Quelle",
    "Einheit",
    "Einheit der Referenz",
    "Ergänzende Quelle",
    "Erster Sollwert aus Testdatei",
    "Fahrzeug laut Scan",
    "Fahrzeugmodell",
    "Fehlerart hex",
    "Fehlernummer laut Scan",
    "Feld",
    "Filter (JSON)",
    "Format (JSON)",
    "Format der Referenz (JSON)",
    "Format oder Faktor",
    "Kennung",
    "Lizenz",
    "Lizenz der Referenz",
    "Loghinweise der Quelle",
    "Länge (Byte)",
    "Marke",
    "Modell",
    "Modelljahr",
    "Modelljahre der Referenz",
    "OBDb-Signal-ID",
    "Positive Antwortbeispiele",
    "Quelle",
    "Quelle am Commit",
    "Quellen-URL",
    "Quellenart",
    "ROD im Webbeleg",
    "Reihenfolge",
    "SAE-Code",
    "Signal im Scan",
    "Signal-ID",
    "Signal-ID der Referenz",
    "Signalprofil",
    "Status",
    "Status im Scan",
    "Testeradresse hex laut Quelle",
    "UDS-DID",
    "UDS-Dienst",
    "Unterkennung",
    "VAG-Fehlernummer",
    "VCDS-Datenstand",
    "VCDS-Kennung",
    "Zeile im Scan",
    "Ziel-ASAM",
    "Ziel-Fahrzeug",
    "Ziel-SW-Teilenummer",
];

/// Ein eingelesener Web-Diagnosenachweis: Herkunft (Quelltabelle/Zeile),
/// Kategorie (Tabellenname aus `Weihnachtsergaenzung.md`/`Abschnittsindex.md`,
/// z. B. „Öffentliche Scans“) und alle Label/Wert-Paare in Originalreihenfolge
/// für die Anzeige. Die für die Zuordnung genutzten Felder (Adresse,
/// Teilenummer, ASAM-Kennung/-Version, ROD, Belegart, Fehlernummer/DTC)
/// stehen zusätzlich benannt zur Verfügung — leer, wenn die Tabelle die
/// Spalte nicht hat.
#[derive(Debug, Clone, PartialEq)]
pub struct WebBeleg {
    pub tabelle: String,
    pub zeile: u32,
    pub kategorie: String,
    pub adresse: String,
    pub teilenummer: String,
    pub asam_kennung: String,
    pub asam_version: String,
    pub rod: String,
    pub belegart: String,
    pub vag_fehlernummer: String,
    pub dtc: String,
    pub felder: Vec<(String, String)>,
}

fn feld<'a>(felder: &'a [(String, String)], label: &str) -> &'a str {
    felder.iter().find(|(l, _)| l == label).map(|(_, v)| v.as_str()).unwrap_or("")
}

/// Zerlegt den Teil eines Werts nach der Kategorie in Label/Wert-Paare.
/// Eine Fundstelle von `" | "` ist nur dann eine Feldgrenze, wenn der Text
/// unmittelbar danach `"<Label>: "` für ein bekanntes Label ist — sonst
/// gehört sie zum Wert des vorherigen Felds (siehe Moduldoku). Beginnt `rest`
/// nicht mit einem bekannten Label, wird der gesamte Rest als ein Feld ohne
/// Label (`""`) zurückgegeben, statt nichts zu liefern — der Text bleibt so
/// in der Anzeige erhalten.
fn felder_parsen(rest: &str) -> Vec<(&str, &str)> {
    if rest.is_empty() {
        return Vec::new();
    }
    fn passendes_label<'a>(s: &str, labels: &'a [&'a str]) -> Option<&'a str> {
        labels.iter().copied().find(|&l| s.starts_with(l) && s[l.len()..].starts_with(": "))
    }
    let Some(erstes) = passendes_label(rest, LABELS) else {
        return vec![("", rest)];
    };
    let mut felder = Vec::new();
    let mut label = erstes;
    let mut wert_start = label.len() + 2;
    let mut suchab = wert_start;
    loop {
        let grenze = rest[suchab..].match_indices(" | ").map(|(i, _)| suchab + i).find(|&pos| passendes_label(&rest[pos + 3..], LABELS).is_some());
        match grenze {
            Some(pos) => {
                felder.push((label, rest[wert_start..pos].trim_end()));
                let naechstes = passendes_label(&rest[pos + 3..], LABELS).expect("gerade gefunden");
                label = naechstes;
                wert_start = pos + 3 + naechstes.len() + 2;
                suchab = wert_start;
            }
            None => {
                felder.push((label, rest[wert_start..].trim_end()));
                break;
            }
        }
    }
    felder
}

/// Versucht, einen Textkatalog-Eintrag als Web-Diagnosenachweis zu lesen.
/// `None`, wenn der Schlüssel kein `Web/<Tabelle>/<Zeile>`-Eintrag ist oder
/// `Tabelle`/`Zeile` leer bzw. `Zeile` keine Zahl ist.
pub(crate) fn web_beleg_parsen(schluessel: &str, wert: &str) -> Option<WebBeleg> {
    let teile: Vec<&str> = schluessel.split('/').collect();
    if teile.len() != 3 || teile[0] != "Web" {
        return None;
    }
    let [_, tabelle, zeile_s] = teile[..] else { unreachable!("Länge oben geprüft") };
    if tabelle.is_empty() || zeile_s.is_empty() {
        return None;
    }
    let zeile: u32 = zeile_s.parse().ok()?;

    let (kategorie, rest) = match wert.split_once(" | ") {
        Some((k, r)) => (k, r),
        None => (wert, ""),
    };
    let rohfelder = felder_parsen(rest);
    let felder: Vec<(String, String)> = rohfelder.into_iter().map(|(l, w)| (l.to_string(), w.to_string())).collect();

    Some(WebBeleg {
        tabelle: tabelle.to_string(),
        zeile,
        kategorie: kategorie.to_string(),
        adresse: feld(&felder, "Adresse").to_string(),
        teilenummer: feld(&felder, "SW-Teilenummer").to_string(),
        asam_kennung: feld(&felder, "ASAM-Kennung").to_string(),
        asam_version: feld(&felder, "ASAM-Version").to_string(),
        rod: feld(&felder, "ROD im Webbeleg").to_string(),
        belegart: feld(&felder, "Belegart").to_string(),
        vag_fehlernummer: feld(&felder, "VAG-Fehlernummer").to_string(),
        dtc: feld(&felder, "DTC").to_string(),
        felder,
    })
}

/// Einen geparsten [`WebBeleg`] in `web_beleg_eintrag` einfügen — gemeinsam
/// genutzt vom Textkatalog-Import ([`super::textkatalog::Db::textkatalog_importieren`])
/// und vom rückwirkenden Nachtrag beim Schema-Upgrade
/// ([`super::Db::web_beleg_aus_textkatalog_nachtragen`]).
pub(crate) fn web_beleg_insert(tx: &rusqlite::Transaction, source_id: i64, b: &WebBeleg) -> Result<()> {
    let felder_json = serde_json::to_string(&b.felder)?;
    tx.execute(
        "INSERT INTO web_beleg_eintrag (source_id, tabelle, zeile, kategorie, adresse, part_number, asam_kennung, asam_version, rod, belegart, vag_fehlernummer, dtc, felder_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![source_id, b.tabelle, b.zeile, b.kategorie, b.adresse, b.teilenummer, b.asam_kennung, b.asam_version, b.rod, b.belegart, b.vag_fehlernummer, b.dtc, felder_json],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erhaelt_mehrere_quellen_mit_pipe_im_selben_feld() {
        let wert = "OBDb-Antwortbeispiele | Modell: Audi-A1 | Antwortquellen: https://a/1 | https://a/2 | Lizenz: CC BY-SA 4.0";
        let b = web_beleg_parsen("Web/obdb-uds-antwortbelege.tsv/000001", wert).unwrap();
        assert_eq!(b.kategorie, "OBDb-Antwortbeispiele");
        let antwortquellen = b.felder.iter().find(|(l, _)| l == "Antwortquellen").unwrap();
        assert_eq!(antwortquellen.1, "https://a/1 | https://a/2");
        assert_eq!(feld(&b.felder, "Lizenz"), "CC BY-SA 4.0");
    }

    #[test]
    fn troc_vw26_und_vw27_bleiben_getrennt() {
        let a = web_beleg_parsen(
            "Web/x.tsv/1",
            "T-Roc-Kanalexporte | Adresse: 09 | SW-Teilenummer: 5Q0937084EB | ASAM-Kennung: EV_BCMMQB | ASAM-Version: 022001 | ROD im Webbeleg: EV_BCMBOSCH_022_VW27.rod | Belegart: VCDS ADPMAP | Kennung: X | Quelle: y",
        )
        .unwrap();
        let b = web_beleg_parsen(
            "Web/x.tsv/2",
            "T-Roc-Kanalexporte | Adresse: 09 | SW-Teilenummer: 5Q0937084EA | ASAM-Kennung: EV_BCMMQB | ASAM-Version: 022001 | ROD im Webbeleg: EV_BCMBOSCH_022_VW26.rod | Belegart: VCDS ADPMAP | Kennung: Y | Quelle: y",
        )
        .unwrap();
        assert_ne!(a.rod, b.rod);
        assert_eq!(a.rod, "EV_BCMBOSCH_022_VW27.rod");
        assert_eq!(b.rod, "EV_BCMBOSCH_022_VW26.rod");
    }

    #[test]
    fn ignoriert_schluessel_ohne_web_praefix() {
        assert_eq!(web_beleg_parsen("ASAM/30.0.0/x.rod", "irgendwas"), None);
    }

    #[test]
    fn ignoriert_normale_kennung() {
        assert_eq!(web_beleg_parsen("000003", "100m,7,02562"), None);
    }

    #[test]
    fn ueberspringt_leeres_tabellen_oder_zeilensegment() {
        assert_eq!(web_beleg_parsen("Web//000001", "x | y: z"), None);
        assert_eq!(web_beleg_parsen("Web/tab.tsv/", "x | y: z"), None);
        assert_eq!(web_beleg_parsen("Web/tab.tsv/abc", "x | y: z"), None);
    }

    #[test]
    fn unerkanntes_format_liefert_pseudo_feld_statt_absturz() {
        let b = web_beleg_parsen("Web/tab.tsv/1", "nur ein Text ohne Label").unwrap();
        assert_eq!(b.kategorie, "nur ein Text ohne Label");
        assert!(b.felder.is_empty());
    }

    #[test]
    fn kategorie_mit_nicht_erkanntem_rest_bleibt_als_text_erhalten() {
        let b = web_beleg_parsen("Web/tab.tsv/1", "Kategorie | kein Label hier").unwrap();
        assert_eq!(b.kategorie, "Kategorie");
        assert_eq!(b.felder, vec![("".to_string(), "kein Label hier".to_string())]);
    }

    #[test]
    fn echtes_beispiel_steuergeraetezuordnung() {
        let b = web_beleg_parsen(
            "Web/uds-ev-gesamtlisten-nachweise.tsv/000001",
            "Öffentliche Scans | Adresse: 13 | SW-Teilenummer: 5Q0907572R | ASAM-Kennung: EV_ACCBOSCHVW416 | ASAM-Version: 003014 | ROD im Webbeleg: EV_ACCBOSCHVW416_003_VW37.rod | Belegart: Steuergerätezuordnung | Beobachtung: Teilenummer, ASAM-Version und ROD-Datei im selben Diagnoseblock. | Quelle: https://forums.ross-tech.com/index.php?threads%2F33976%2F= | Quellenart: Suchauszug",
        )
        .unwrap();
        assert_eq!(b.tabelle, "uds-ev-gesamtlisten-nachweise.tsv");
        assert_eq!(b.zeile, 1);
        assert_eq!(b.adresse, "13");
        assert_eq!(b.teilenummer, "5Q0907572R");
        assert_eq!(b.asam_kennung, "EV_ACCBOSCHVW416");
        assert_eq!(b.asam_version, "003014");
        assert_eq!(b.rod, "EV_ACCBOSCHVW416_003_VW37.rod");
        assert_eq!(b.belegart, "Steuergerätezuordnung");
        assert_eq!(feld(&b.felder, "Quellenart"), "Suchauszug");
    }

    #[test]
    fn echtes_beispiel_fehlerbeobachtung_mit_mehreren_internen_nummern() {
        let a = web_beleg_parsen(
            "Web/x.tsv/1",
            "Öffentliche Scans | Adresse: 23 | SW-Teilenummer: 3Q0909059AF | ASAM-Kennung: EV_BrakeBoostG2BoschVW48X | ASAM-Version: 015024 | ROD im Webbeleg: EV_BrakeBoostG2BoschVW48X_015.rod | Belegart: Fehlerbeobachtung | VAG-Fehlernummer: 172400 | DTC: P0562 | Fehlerart hex: 00 | Beobachtung: Unterspannung mit Zusatz PSCUnderVoltageLevel1. | Quelle: y",
        )
        .unwrap();
        let b = web_beleg_parsen(
            "Web/x.tsv/2",
            "Öffentliche Scans | Adresse: 23 | SW-Teilenummer: 3Q0909059AF | ASAM-Kennung: EV_BrakeBoostG2BoschVW48X | ASAM-Version: 015024 | ROD im Webbeleg: EV_BrakeBoostG2BoschVW48X_015.rod | Belegart: Fehlerbeobachtung | VAG-Fehlernummer: 172416 | DTC: P0562 | Fehlerart hex: 00 | Beobachtung: Unterspannung mit Zusatz PSCUnderVoltageLevel2. | Quelle: y",
        )
        .unwrap();
        assert_eq!(a.dtc, "P0562");
        assert_eq!(b.dtc, "P0562");
        assert_ne!(a.vag_fehlernummer, b.vag_fehlernummer, "verschiedene interne Nummern bleiben getrennt");
    }
}
