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

use super::diagnosedaten::AsamZuordnung;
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

/// Basisname eines Dateipfads (ohne Pfadanteil), für den Vergleich eines ggf.
/// mit Pfad gemeldeten `.rod`-Namens (`AsamZuordnung::rod`) gegen den in der
/// Datenbank hinterlegten reinen Dateinamen — selbes Trennzeichen-Muster wie
/// der bestehende Labeldatei-Helfer [`super::rohlabels::dateiname`], aber ohne
/// Groß-/Kleinschreibung zu verändern: `asam_eintraege_fuer` vergleicht exakt
/// (ohne `NOCASE`), ein verändertes Schreibweise würde den Treffer verfehlen.
fn basisname(pfad: &str) -> &str {
    pfad.rsplit(['/', '\\']).next().unwrap_or(pfad)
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

    /// Name und Version der Quelle (`data_source`) zu einer `source_id` — nur
    /// für die Anzeige im Resolver, keine volle [`Db::quellen`] (die zählt
    /// zusätzlich Zeilen über alle Tabellen, hier unnötig).
    fn quelle_name_version(&self, source_id: i64) -> Result<(String, String)> {
        Ok(self.con.query_row("SELECT source_name, version FROM data_source WHERE id = ?1", params![source_id], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }

    /// Ordnet eine Steuergeräte-ASAM-Referenz (`AsamZuordnung`) den bereits
    /// importierten Katalogeinträgen zu (siehe [`AsamErgebnis`]).
    ///
    /// Kandidaten kommen über den Dateinamens-Index aus [`Db::asam_eintraege_fuer`]
    /// (Vergleich über den Basisnamen von `rod`, nicht über den vollen Pfad —
    /// Geräte melden den `.rod`-Namen teils mit Pfadanteil).
    ///
    /// Gibt es mehrere Kandidaten mit demselben Dateinamen, wird zuerst versucht,
    /// über `asam_kennung == name` einzuschränken, danach — auf dem dadurch schon
    /// eingeschränkten Rest, nicht erneut auf der vollen Liste — über
    /// `sammlung == version`. Die Verkettung ist wichtig: würde der
    /// Versionsfilter stattdessen unabhängig auf die volle Ausgangsliste
    /// angewendet, könnte er einen Kandidaten liefern, dessen `asam_kennung` dem
    /// gemeldeten `name` widerspricht.
    ///
    /// Eine leere `name`/`version` darf nie allein durch ein ebenso leeres/fehlendes
    /// Katalogfeld zu einer scheinbaren Eindeutigkeit führen — deshalb wird der
    /// jeweilige Filter nur angewendet, wenn das Zuordnungs-Feld selbst nicht leer
    /// ist. Dabei sind zwei leere Zwischenergebnisse zu unterscheiden: Ist `name`
    /// selbst leer, wird der Namensfilter komplett übersprungen (die bisherige
    /// Liste bleibt unverändert). Ist `name` dagegen NICHT leer, aber kein
    /// einziger Kandidat passt dazu, ist das ein echtes Nicht-Treffen (das Gerät
    /// meldet eine ASAM-Kennung, die zu keinem Katalogeintrag mit diesem
    /// Dateinamen gehört) — dann liefert die Funktion sofort [`AsamErgebnis::Keine`],
    /// statt mit der vollen (unbereinigten) Liste weiterzumachen; sonst könnte der
    /// nachfolgende Versionsfilter einen Kandidaten treffen, dessen `asam_kennung`
    /// dem gemeldeten `name` aktiv widerspricht.
    pub fn asam_katalog_kandidaten(&self, z: &AsamZuordnung) -> Result<AsamErgebnis> {
        let basisname = basisname(&z.rod);

        let mut kandidaten = Vec::new();
        for (source_id, eintrag) in self.asam_eintraege_fuer(basisname)? {
            let (quelle, quelle_version) = self.quelle_name_version(source_id)?;
            kandidaten.push(AsamKandidat {
                quelle_id: source_id,
                quelle,
                quelle_version,
                sammlung: eintrag.sammlung,
                asam_kennung: eintrag.asam_kennung,
                datensatz_id: eintrag.datensatz_id,
                vorhanden: eintrag.vorhanden,
                offen: eintrag.offen,
            });
        }

        if kandidaten.is_empty() {
            return Ok(AsamErgebnis::Keine);
        }

        // Verkettet: der Versionsfilter arbeitet auf `aktuelle`, also auf dem
        // Ergebnis des Namensfilters — nie wieder auf der vollen `kandidaten`-Liste.
        let mut aktuelle: Vec<&AsamKandidat> = kandidaten.iter().collect();

        if !z.name.is_empty() {
            let eingeschraenkt: Vec<&AsamKandidat> = aktuelle.iter().copied().filter(|k| k.asam_kennung == z.name).collect();
            if eingeschraenkt.is_empty() {
                // `name` ist nicht leer, aber kein Kandidat passt dazu — echtes
                // Nicht-Treffen, nicht nur ein übersprungener Filter. Mit der
                // vollen Liste weiterzumachen würde dem Versionsfilter erlauben,
                // einen zum `name` widersprüchlichen Kandidaten zu treffen.
                return Ok(AsamErgebnis::Keine);
            }
            aktuelle = eingeschraenkt;
        }

        if !z.version.is_empty() {
            let eingeschraenkt: Vec<&AsamKandidat> = aktuelle.iter().copied().filter(|k| k.sammlung == z.version).collect();
            if !eingeschraenkt.is_empty() {
                aktuelle = eingeschraenkt;
            }
        }

        if aktuelle.len() == 1 {
            return Ok(AsamErgebnis::Eindeutig(aktuelle[0].clone()));
        }

        Ok(AsamErgebnis::Mehrdeutig(aktuelle.into_iter().cloned().collect()))
    }
}

/// Ein Katalogeintrag, der laut Dateinamen zu einer `AsamZuordnung` passen
/// könnte — mit Angabe der Quelle (Katalog), aus der er stammt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsamKandidat {
    pub quelle_id: i64,
    pub quelle: String,
    pub quelle_version: String,
    pub sammlung: String,
    pub asam_kennung: String,
    pub datensatz_id: String,
    pub vorhanden: Vec<String>,
    pub offen: Vec<String>,
}

/// Ergebnis der Zuordnung einer `AsamZuordnung` zu den importierten
/// Katalogeinträgen: kein, genau ein oder mehrere mögliche Kandidaten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AsamErgebnis {
    Keine,
    Eindeutig(AsamKandidat),
    Mehrdeutig(Vec<AsamKandidat>),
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

    // ------------------------------------------------------------ Resolver

    use crate::db::diagnosedaten::AsamZuordnung;
    use crate::db::QuellArt;

    fn zuordnung(name: &str, version: &str, rod: &str) -> AsamZuordnung {
        AsamZuordnung { name: name.into(), version: version.into(), rod: rod.into() }
    }

    /// Legt eine Quelle und einen ASAM-Katalogeintrag für Tests an; gibt die
    /// `source_id` zurück.
    fn eintrag_anlegen(db: &Db, quelle_name: &str, quelle_version: &str, sammlung: &str, dateiname: &str, asam_kennung: &str, datensatz_id: &str) -> i64 {
        let source_id = db.quelle_anlegen(QuellArt::Community, quelle_name, quelle_version, "frei", "Test").unwrap();
        db.con
            .execute(
                "INSERT INTO asam_katalog_eintrag (source_id, sammlung, dateiname, asam_kennung, datensatz_id, vorhanden, offen)
                 VALUES (?1, ?2, ?3, ?4, ?5, '', '')",
                params![source_id, sammlung, dateiname, asam_kennung, datensatz_id],
            )
            .unwrap();
        source_id
    }

    #[test]
    fn eindeutiger_treffer_nach_dateiname() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Testkatalog", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");

        let z = zuordnung("DEMO_Motor", "30.0.0", "DEMO_Motor.rod");
        match db.asam_katalog_kandidaten(&z).unwrap() {
            AsamErgebnis::Eindeutig(k) => {
                assert_eq!(k.sammlung, "30.0.0");
                assert_eq!(k.asam_kennung, "DEMO_Motor");
                assert_eq!(k.datensatz_id, "123456");
            }
            other => panic!("erwartet Eindeutig, war {other:?}"),
        }
    }

    #[test]
    fn mehrdeutig_bei_gleichem_dateinamen_verschiedener_sammlung() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Installer-Stand", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");
        eintrag_anlegen(&db, "Lokale Prüfung", "1", "Installation", "DEMO_Motor.rod", "DEMO_Motor", "999999");

        // Version passt zu keiner der beiden Sammlungen exakt
        let z = zuordnung("DEMO_Motor", "40.0.0", "DEMO_Motor.rod");
        match db.asam_katalog_kandidaten(&z).unwrap() {
            AsamErgebnis::Mehrdeutig(k) => {
                assert_eq!(k.len(), 2);
                assert_eq!(k[0].sammlung, "30.0.0", "stabile Reihenfolge nach source_id");
                assert_eq!(k[1].sammlung, "Installation");
            }
            other => panic!("erwartet Mehrdeutig, war {other:?}"),
        }
    }

    #[test]
    fn eindeutig_durch_version_als_tie_breaker() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Installer-Stand", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");
        eintrag_anlegen(&db, "Lokale Prüfung", "1", "Installation", "DEMO_Motor.rod", "DEMO_Motor", "999999");

        let z = zuordnung("DEMO_Motor", "30.0.0", "DEMO_Motor.rod");
        match db.asam_katalog_kandidaten(&z).unwrap() {
            AsamErgebnis::Eindeutig(k) => assert_eq!(k.sammlung, "30.0.0"),
            other => panic!("erwartet Eindeutig, war {other:?}"),
        }
    }

    /// Review-Fund: der Versionsfilter darf nicht unabhängig auf der vollen
    /// Kandidatenliste suchen, sondern nur auf dem Rest, den der Namensfilter
    /// schon übrig gelassen hat — sonst könnte er einen Kandidaten liefern,
    /// dessen `asam_kennung` dem gemeldeten `name` widerspricht.
    #[test]
    fn versionsfilter_wirkt_nur_auf_die_bereits_namensgefilterten_kandidaten() {
        let db = Db::im_speicher().unwrap();
        // K1 passt nur über die Sammlung/Version ("X"), nicht über den Namen.
        eintrag_anlegen(&db, "Katalog K1", "1", "X", "DEMO_Motor.rod", "FREMD", "111111");
        // K2, K3 passen über den Namen ("A"), aber keiner von beiden über die
        // Sammlung/Version ("X").
        eintrag_anlegen(&db, "Katalog K2", "1", "Y", "DEMO_Motor.rod", "A", "222222");
        eintrag_anlegen(&db, "Katalog K3", "1", "Z", "DEMO_Motor.rod", "A", "333333");

        let z = zuordnung("A", "X", "DEMO_Motor.rod");
        match db.asam_katalog_kandidaten(&z).unwrap() {
            // Namensfilter schränkt zuerst auf {K2, K3} ein. Würde der
            // Versionsfilter danach unabhängig auf der vollen Liste {K1,K2,K3}
            // nach sammlung == "X" suchen, träfe er K1 (asam_kennung "FREMD")
            // und würde fälschlich Eindeutig(K1) liefern. Verkettet bleibt es
            // bei {K2, K3} (keiner passt zur Version) — also weiterhin
            // Mehrdeutig, ohne K1.
            AsamErgebnis::Mehrdeutig(k) => {
                assert_eq!(k.len(), 2);
                assert!(k.iter().all(|c| c.asam_kennung == "A"), "K1 (FREMD) darf nicht im Ergebnis auftauchen");
                assert_eq!(k[0].sammlung, "Y");
                assert_eq!(k[1].sammlung, "Z");
            }
            other => panic!("erwartet Mehrdeutig mit {{K2, K3}}, war {other:?}"),
        }
    }

    /// Re-Review-Fund zu `versionsfilter_wirkt_nur_auf_die_bereits_namensgefilterten_kandidaten`:
    /// passt der Namensfilter auf KEINEN einzigen Kandidaten (nicht weil `name`
    /// leer ist, sondern weil keiner zur gemeldeten Kennung passt), darf das
    /// nicht wie ein übersprungener Filter behandelt werden — sonst sucht der
    /// Versionsfilter wieder auf der vollen, unbereinigten Liste und kann einen
    /// Kandidaten liefern, dessen `asam_kennung` dem gemeldeten `name` aktiv
    /// widerspricht.
    #[test]
    fn kein_falscher_treffer_wenn_name_zu_keinem_kandidaten_passt() {
        let db = Db::im_speicher().unwrap();
        // Keiner der beiden Kandidaten hat die gemeldete Kennung "A".
        eintrag_anlegen(&db, "Katalog K1", "1", "X", "DEMO_Motor.rod", "FREMD", "111111");
        eintrag_anlegen(&db, "Katalog K2", "1", "Y", "DEMO_Motor.rod", "FREMD2", "222222");

        let z = zuordnung("A", "X", "DEMO_Motor.rod");
        let ergebnis = db.asam_katalog_kandidaten(&z).unwrap();
        // K1 passt zufällig über die Sammlung ("X") — darf aber NICHT als
        // Eindeutig zurückkommen, da seine asam_kennung ("FREMD") dem
        // gemeldeten name ("A") widerspricht.
        assert_ne!(
            ergebnis,
            AsamErgebnis::Eindeutig(AsamKandidat {
                quelle_id: 1,
                quelle: "Katalog K1".into(),
                quelle_version: "1".into(),
                sammlung: "X".into(),
                asam_kennung: "FREMD".into(),
                datensatz_id: "111111".into(),
                vorhanden: vec![],
                offen: vec![],
            }),
            "K1 (FREMD) widerspricht dem gemeldeten name und darf nicht als Treffer zurückkommen"
        );
        assert_eq!(ergebnis, AsamErgebnis::Keine, "kein Kandidat passt zur gemeldeten ASAM-Kennung");
    }

    #[test]
    fn eindeutig_durch_asam_kennung_als_tie_breaker() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Katalog A", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");
        eintrag_anlegen(&db, "Katalog B", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Getriebe", "654321");

        let z = zuordnung("DEMO_Getriebe", "", "DEMO_Motor.rod");
        match db.asam_katalog_kandidaten(&z).unwrap() {
            AsamErgebnis::Eindeutig(k) => assert_eq!(k.asam_kennung, "DEMO_Getriebe"),
            other => panic!("erwartet Eindeutig, war {other:?}"),
        }
    }

    #[test]
    fn keine_kandidaten_ohne_passenden_dateinamen() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Testkatalog", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");

        let z = zuordnung("DEMO_Unbekannt", "30.0.0", "DEMO_Unbekannt.rod");
        assert_eq!(db.asam_katalog_kandidaten(&z).unwrap(), AsamErgebnis::Keine);
    }

    #[test]
    fn leere_asam_kennung_erzwingt_keine_falsche_eindeutigkeit() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Katalog A", "1", "30.0.0", "DEMO_Motor.rod", "", "123456");
        eintrag_anlegen(&db, "Katalog B", "1", "Installation", "DEMO_Motor.rod", "DEMO_Motor", "654321");

        // leere name/version dürfen nicht zufällig zu einem Kandidaten "passen"
        let z = zuordnung("", "", "DEMO_Motor.rod");
        match db.asam_katalog_kandidaten(&z).unwrap() {
            AsamErgebnis::Mehrdeutig(k) => assert_eq!(k.len(), 2),
            other => panic!("erwartet Mehrdeutig, war {other:?}"),
        }
    }

    #[test]
    fn dateiname_vergleich_ignoriert_pfadanteil() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Testkatalog", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");

        let z = zuordnung("DEMO_Motor", "30.0.0", "C:\\Diag\\Kataloge\\DEMO_Motor.rod");
        match db.asam_katalog_kandidaten(&z).unwrap() {
            AsamErgebnis::Eindeutig(k) => assert_eq!(k.sammlung, "30.0.0"),
            other => panic!("erwartet Eindeutig, war {other:?}"),
        }
    }
}
