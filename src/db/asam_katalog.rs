//! Parser für ASAM-Katalogeinträge aus dem Textkatalog-Import
//! (`[rod_textkatalog]`, Schlüssel `ASAM/<Sammlung>/<Dateiname>`) — erster
//! Schritt der Zuordnung „Diagnosekataloge Steuergeräten zuordnen".
//!
//! Der Textkatalog-Import legt für jede Kennung normal eine Kennung→Text-Zeile
//! an (Volltextsuche). Zusätzlich beschreibt eine Zeile mit dem Schlüssel
//! `ASAM/<Sammlung>/<Dateiname>` eine konkrete `.rod`-Katalogdatei: welche
//! ASAM-Kennung und welcher Datensatz vorliegen und welche Abschnitte lesbar
//! sind. [`asam_eintrag_parsen`] liest genau diese Zeilen strukturiert ein,
//! ohne die normale Kennung→Text-Zeile zu verändern. Unbekannte oder
//! unerwartete Formate ergeben `None` statt eines Absturzes — die Zeile bleibt
//! dann nur als gewöhnlicher Volltext erhalten.

/// Ein eingelesener ASAM-Katalogeintrag: welche `.rod`-Datei aus welcher
/// Sammlung mit welcher ASAM-Kennung und welchem Datensatz vorliegt, und
/// welche Abschnitte (z. B. `CMP`, `MWB`) schon bzw. noch nicht lesbar sind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsamEintrag {
    pub sammlung: String,
    pub dateiname: String,
    pub asam_kennung: String,
    pub datensatz_id: String,
    /// bereits lesbare Abschnitte
    pub vorhanden: Vec<String>,
    /// laut Katalog (noch) nicht lesbare Abschnitte
    pub offen: Vec<String>,
}

use super::Db;
use anyhow::Result;
use rusqlite::params;

/// Bekannte Label/Wert-Felder im Rest eines ASAM-Katalogwerts (nach dem Kopf).
/// Unbekannte Labels werden ignoriert (Vorwärtskompatibilität mit künftigen
/// Katalogfeldern), siehe [`asam_eintrag_parsen`].
const LABELS: &[&str] = &["ASAM-Kennung", "Datensatz-ID", "Lesbare Abschnitte", "Offene Abschnitte"];

/// Versucht, einen Textkatalog-Eintrag (Schlüssel/Wert aus `[rod_textkatalog]`)
/// als ASAM-Katalogeintrag zu lesen.
///
/// `None`, wenn
/// - der Schlüssel kein `ASAM/<Sammlung>/<Dateiname>`-Eintrag ist (z. B. ein
///   `ROD/…`-Abschnittstext oder eine normale Kennung),
/// - der Wert nicht dem erwarteten Format entspricht (Kopf mit `" · "`,
///   danach Felder mit `" | "` getrennt), oder
/// - die Datensatz-ID fehlt (Pflichtfeld für eine belastbare Zuordnung).
///
/// Die ASAM-Kennung ist dagegen kein Pflichtfeld: fehlt sie, bleibt sie leer
/// (manche Katalogeinträge sind unvollständig; ein Abgleich mit einer leeren
/// Kennung darf später nie als automatischer Treffer gelten).
pub(crate) fn asam_eintrag_parsen(schluessel: &str, wert: &str) -> Option<AsamEintrag> {
    let schluesselteile: Vec<&str> = schluessel.split('/').collect();
    if schluesselteile.len() != 3 || schluesselteile[0] != "ASAM" {
        return None;
    }
    let [_, sammlung, dateiname] = schluesselteile[..] else { unreachable!("Länge oben geprüft") };

    // Kopf des Werts dient nur der Formatprüfung (Muster „Dateiname · Sammlung ·
    // Lesbarkeit"); Sammlung/Dateiname kommen aus dem strukturell geprüften
    // Schlüssel, nicht aus diesem unstrukturierten Anzeigetext — der kann vom
    // Schlüssel abweichen (z. B. andere Normalisierung von Sonderzeichen).
    let (kopf, rest) = wert.split_once(" | ")?;
    let kopfteile: Vec<&str> = kopf.split(" · ").collect();
    let [_dateiname_kopf, _sammlung_kopf, _lesbarkeit] = kopfteile[..] else { return None };

    let mut asam_kennung = None;
    let mut datensatz_id = None;
    let mut vorhanden = Vec::new();
    let mut offen = Vec::new();
    for segment in rest.split(" | ") {
        let Some((label, wert)) = label_und_wert(segment) else { continue };
        match label {
            "ASAM-Kennung" => asam_kennung = Some(wert.to_string()),
            "Datensatz-ID" => datensatz_id = Some(wert.to_string()),
            "Lesbare Abschnitte" => vorhanden = liste(wert),
            "Offene Abschnitte" => offen = liste(wert),
            _ => unreachable!("LABELS enthält nur diese vier Werte"),
        }
    }

    Some(AsamEintrag {
        sammlung: sammlung.to_string(),
        dateiname: dateiname.to_string(),
        asam_kennung: asam_kennung.unwrap_or_default(),
        datensatz_id: datensatz_id?,
        vorhanden,
        offen,
    })
}

/// Zerlegt ein Segment wie `"Datensatz-ID 123456"` in Label und Wert, anhand
/// der bekannten [`LABELS`] — nicht am ersten Leerzeichen im Segment, da
/// mehrere Labels selbst ein Leerzeichen enthalten (z. B. `"Lesbare
/// Abschnitte"`). Unbekannte Labels liefern `None`.
fn label_und_wert(segment: &str) -> Option<(&'static str, &str)> {
    for &label in LABELS {
        if let Some(rest) = segment.strip_prefix(label) {
            if let Some(wert) = rest.strip_prefix(' ') {
                return Some((label, wert));
            }
        }
    }
    None
}

/// `", "`-getrennte Liste (z. B. Abschnittsnamen), getrimmt.
fn liste(s: &str) -> Vec<String> {
    s.split(", ").map(|t| t.trim().to_string()).collect()
}

/// `,`-getrennte Liste wie in der Datenbank abgelegt (siehe
/// [`Db::asam_eintraege_fuer`]), leere Einträge werden übersprungen — so
/// ergibt ein leerer Text eine leere Liste statt `[""]`.
fn liste_aus_spalte(s: &str) -> Vec<String> {
    s.split(',').map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).collect()
}

impl Db {
    /// Strukturierte ASAM-Katalogeinträge zu einer `.rod`-Datei (über alle
    /// Quellen, falls mehrere Kataloge dieselbe Datei beschreiben).
    /// `i64` ist die `source_id` der jeweiligen Katalogquelle.
    pub fn asam_eintraege_fuer(&self, dateiname: &str) -> Result<Vec<(i64, AsamEintrag)>> {
        let mut st = self.con.prepare(
            "SELECT source_id, sammlung, dateiname, asam_kennung, datensatz_id, vorhanden, offen
               FROM asam_katalog_eintrag WHERE dateiname = ?1 ORDER BY source_id",
        )?;
        let v = st
            .query_map(params![dateiname], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    AsamEintrag {
                        sammlung: r.get(1)?,
                        dateiname: r.get(2)?,
                        asam_kennung: r.get(3)?,
                        datensatz_id: r.get(4)?,
                        vorhanden: liste_aus_spalte(&r.get::<_, String>(5)?),
                        offen: liste_aus_spalte(&r.get::<_, String>(6)?),
                    },
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parst_vollstaendig_lesbaren_eintrag() {
        let e = asam_eintrag_parsen(
            "ASAM/30.0.0/DEMO_Motor.rod",
            "DEMO_Motor.rod · 30.0.0 · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 123456 | Lesbare Abschnitte CMP, MWB",
        );
        assert_eq!(
            e,
            Some(AsamEintrag {
                sammlung: "30.0.0".into(),
                dateiname: "DEMO_Motor.rod".into(),
                asam_kennung: "DEMO_Motor".into(),
                datensatz_id: "123456".into(),
                vorhanden: vec!["CMP".into(), "MWB".into()],
                offen: vec![],
            })
        );
    }

    #[test]
    fn parst_teilweise_lesbaren_eintrag_mit_offenen_abschnitten() {
        let e = asam_eintrag_parsen(
            "ASAM/Installation/DEMO_Motor.rod",
            "DEMO_Motor.rod · Installation · Teilweise lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 87654321 | Lesbare Abschnitte CMP | Offene Abschnitte MWB",
        )
        .unwrap();
        assert_eq!(e.vorhanden, vec!["CMP".to_string()]);
        assert_eq!(e.offen, vec!["MWB".to_string()]);
        assert_eq!(e.datensatz_id, "87654321");
    }

    #[test]
    fn parst_teilweise_lesbaren_eintrag_mit_fuehrender_null_in_datensatz_id() {
        let e = asam_eintrag_parsen(
            "ASAM/Installation/DEMO_Motor.rod",
            "DEMO_Motor.rod · Installation · Teilweise lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 0087654321 | Lesbare Abschnitte CMP | Offene Abschnitte MWB",
        )
        .unwrap();
        assert_eq!(e.datensatz_id, "0087654321", "führende Null bleibt erhalten");
    }

    #[test]
    fn ignoriert_rod_schluessel() {
        // Abschnittstext, kein Dateieintrag
        assert_eq!(asam_eintrag_parsen("ROD/30.0.0/DEMO_Motor.rod/MWB/000002", "irgendein Text"), None);
    }

    #[test]
    fn ignoriert_normale_kennung() {
        assert_eq!(asam_eintrag_parsen("000003", "100m - 125m,7,02562"), None);
    }

    #[test]
    fn ueberspringt_eintrag_mit_unerwartetem_format() {
        assert_eq!(asam_eintrag_parsen("ASAM/30.0.0/DEMO_Motor.rod", "irgendein Text"), None);
    }

    #[test]
    fn ueberspringt_eintrag_ohne_datensatz_id() {
        assert_eq!(
            asam_eintrag_parsen("ASAM/30.0.0/DEMO_Motor.rod", "DEMO_Motor.rod · 30.0.0 · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Lesbare Abschnitte CMP, MWB"),
            None
        );
    }

    #[test]
    fn sammlung_und_dateiname_stammen_aus_dem_schluessel_nicht_aus_dem_wert_kopf() {
        // Schlüssel und Wert-Kopf laufen absichtlich auseinander (z. B. durch
        // abweichende Normalisierung zwischen Schlüssel und Anzeigetext) —
        // sammlung/dateiname müssen trotzdem den strukturell geprüften
        // Schlüsselteilen entsprechen, nicht dem unstrukturierten Anzeigetext.
        let e = asam_eintrag_parsen(
            "ASAM/30.0.0/DEMO_Motor.rod",
            "ANDERER_NAME.rod · 99.9.9 · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 123456 | Lesbare Abschnitte CMP",
        )
        .unwrap();
        assert_eq!(e.dateiname, "DEMO_Motor.rod", "Dateiname kommt aus dem Schlüssel");
        assert_eq!(e.sammlung, "30.0.0", "Sammlung kommt aus dem Schlüssel");
    }
}
