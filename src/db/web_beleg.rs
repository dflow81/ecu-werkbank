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
///
/// Eine zweite Bedingung schützt zusätzlich vor einem im Freitext *zitierten*
/// Label: Steht vom Wertbeginn des laufenden Felds bis zur Fundstelle eine
/// ungerade Anzahl `"`-Zeichen, steckt die Fundstelle noch in einem offenen
/// Anführungszeichen (z. B. ein wörtlich zitierter Forenbeitrag, der selbst
/// `" | ROD im Webbeleg: …"` enthält) und zählt nicht als Feldgrenze. Über
/// den gesamten echten Datensatz (35.110 Zeilen) ändert diese Zusatzregel
/// kein einziges Ergebnis — reale Feldwerte mit `"` (z. B. `Format (JSON)`)
/// haben dort stets eine gerade Anzahl, da JSON-Anführungszeichen paarig
/// auftreten.
fn felder_parsen(rest: &str) -> Vec<(&str, &str)> {
    if rest.is_empty() {
        return Vec::new();
    }
    fn passendes_label<'a>(s: &str, labels: &'a [&'a str]) -> Option<&'a str> {
        labels.iter().copied().find(|&l| s.starts_with(l) && s[l.len()..].starts_with(": "))
    }
    fn in_offenem_zitat(wert_bisher: &str) -> bool {
        wert_bisher.matches('"').count() % 2 == 1
    }
    let Some(erstes) = passendes_label(rest, LABELS) else {
        return vec![("", rest)];
    };
    let mut felder = Vec::new();
    let mut label = erstes;
    let mut wert_start = label.len() + 2;
    let mut suchab = wert_start;
    loop {
        let grenze = rest[suchab..]
            .match_indices(" | ")
            .map(|(i, _)| suchab + i)
            .find(|&pos| passendes_label(&rest[pos + 3..], LABELS).is_some() && !in_offenem_zitat(&rest[wert_start..pos]));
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

// ---------------------------------------------------------------- Resolver

use super::asam_katalog::AsamPruefstand;
use super::diagnosedaten::AsamZuordnung;
use super::teile::norm;
use super::Db;
use rusqlite::OptionalExtension;

/// Basisname eines Dateipfads (ohne Pfadanteil) — wie
/// `asam_katalog::basisname` (dort privat), hier eigenständig, da beide
/// Module unabhängig denselben einfachen Vergleich brauchen.
fn basisname(pfad: &str) -> &str {
    pfad.rsplit(['/', '\\']).next().unwrap_or(pfad)
}

/// Eine für eine Teilenummer belegte Variante (Dateiname + ASAM-Kennung/
/// -Version), mit der Gesamtzahl aller Web-Belege (alle Belegarten) für
/// genau diese Variante.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebVariante {
    pub rod: String,
    pub asam_kennung: String,
    pub asam_version: String,
    pub belege: usize,
}

/// Ergebnis der Zuordnung einer Teilenummer zu den importierten
/// Web-Diagnosenachweisen — wie [`super::asam_katalog::AsamErgebnis`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebErgebnis {
    Keine,
    Eindeutig(WebVariante),
    Mehrdeutig(Vec<WebVariante>),
}

/// Wie [`super::asam_katalog::AsamZuordnungsErgebnis`]: Resolver-Ergebnis,
/// ergänzt um eine ggf. gültige gespeicherte Bestätigung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebZuordnungsErgebnis {
    pub ergebnis: WebErgebnis,
    pub bestaetigung: Option<AsamPruefstand>,
}

/// Fingerabdruck einer Variante (Dateiname, ASAM-Kennung/-Version, Belegzahl)
/// — ändert sich, wenn sich der Bestand zu dieser Variante nach einem
/// Reimport ändert (wie `asam_katalog::asam_fingerabdruck`).
fn fingerabdruck(v: &WebVariante) -> String {
    let text = format!("{}\0{}\0{}\0{}", v.rod, v.asam_kennung, v.asam_version, v.belege);
    crate::update::sha256(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn pruefen(varianten: &[WebVariante], fp: &str) -> AsamPruefstand {
    if varianten.is_empty() {
        return AsamPruefstand::Fehlt;
    }
    if varianten.iter().any(|v| fingerabdruck(v) == fp) {
        AsamPruefstand::Gueltig
    } else {
        AsamPruefstand::Geaendert
    }
}

/// Rohes Ergebnis aus den belegten Varianten: ist die Teilenummer bereits
/// über eine andere Quelle bekannt (`z.rod` nicht leer) und passt eine der
/// Varianten dazu, entscheidet das direkt — sonst ist ein einziger Kandidat
/// automatisch eindeutig (anders als beim ASAM-Katalog gibt es hier keinen
/// separaten „Datenstand“, der zusätzlich bestätigt werden müsste: die
/// ASAM-Version ist bereits Teil der Variante selbst). Mehrere Kandidaten
/// ohne passenden `z`-Beleg bleiben mehrdeutig — keine stille Wahl.
fn web_ergebnis_roh(varianten: &[WebVariante], z: &AsamZuordnung) -> WebErgebnis {
    if varianten.is_empty() {
        return WebErgebnis::Keine;
    }
    if !z.rod.is_empty() {
        let basis = basisname(&z.rod);
        if let Some(v) = varianten.iter().find(|v| v.rod == basis) {
            return WebErgebnis::Eindeutig(v.clone());
        }
    }
    if varianten.len() == 1 {
        return WebErgebnis::Eindeutig(varianten[0].clone());
    }
    WebErgebnis::Mehrdeutig(varianten.to_vec())
}

fn row_zu_webbeleg(r: &rusqlite::Row) -> rusqlite::Result<WebBeleg> {
    let felder_json: String = r.get("felder_json")?;
    let felder: Vec<(String, String)> = serde_json::from_str(&felder_json).unwrap_or_default();
    Ok(WebBeleg {
        tabelle: r.get("tabelle")?,
        zeile: r.get("zeile")?,
        kategorie: r.get("kategorie")?,
        adresse: r.get("adresse")?,
        teilenummer: r.get("part_number")?,
        asam_kennung: r.get("asam_kennung")?,
        asam_version: r.get("asam_version")?,
        rod: r.get("rod")?,
        belegart: r.get("belegart")?,
        vag_fehlernummer: r.get("vag_fehlernummer")?,
        dtc: r.get("dtc")?,
        felder,
    })
}

impl Db {
    /// Alle für eine Teilenummer belegten Varianten (Dateiname + ASAM-Kennung/
    /// -Version), über alle Quellen und Belegarten hinweg (nur Zeilen mit
    /// bekanntem ROD-Dateinamen — Tabellen ohne ROD-Spalte, z. B. Passat/OBDb,
    /// zählen hier nicht als Variante).
    pub fn web_varianten(&self, teilenummer: &str) -> Result<Vec<WebVariante>> {
        let teil = norm(teilenummer);
        let mut st = self.con.prepare(
            "SELECT rod, asam_kennung, asam_version, COUNT(*) FROM web_beleg_eintrag
              WHERE part_number = ?1 AND rod <> ''
              GROUP BY rod, asam_kennung, asam_version
              ORDER BY rod, asam_kennung, asam_version",
        )?;
        let v = st
            .query_map(params![teil], |r| Ok(WebVariante { rod: r.get(0)?, asam_kennung: r.get(1)?, asam_version: r.get(2)?, belege: r.get::<_, i64>(3)? as usize }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    }

    /// Wie [`Db::web_varianten`], ergänzt um eine ggf. gespeicherte, erneut
    /// geprüfte Bestätigung (siehe [`WebZuordnungsErgebnis`]).
    pub fn web_zuordnung(&self, teilenummer: &str, adresse: u16, z: &AsamZuordnung) -> Result<WebZuordnungsErgebnis> {
        let teil = norm(teilenummer);
        let varianten = self.web_varianten(&teil)?;
        let ergebnis = web_ergebnis_roh(&varianten, z);
        let gespeichert: Option<String> =
            self.con.query_row("SELECT fingerprint FROM web_beleg_beleg WHERE part_number = ?1 AND diagnostic_address = ?2", params![teil, adresse], |r| r.get(0)).optional()?;
        let Some(fp) = gespeichert else {
            return Ok(WebZuordnungsErgebnis { ergebnis, bestaetigung: None });
        };
        Ok(match pruefen(&varianten, &fp) {
            AsamPruefstand::Gueltig => {
                let v = varianten.into_iter().find(|v| fingerabdruck(v) == fp).expect("gerade als vorhanden geprüft");
                WebZuordnungsErgebnis { ergebnis: WebErgebnis::Eindeutig(v), bestaetigung: Some(AsamPruefstand::Gueltig) }
            }
            stand => WebZuordnungsErgebnis { ergebnis, bestaetigung: Some(stand) },
        })
    }

    /// Eine Variante für Teilenummer und Diagnoseadresse ausdrücklich
    /// bestätigen (Mehrdeutigkeit manuell auflösen).
    pub fn web_bestaetigen(&self, teilenummer: &str, adresse: u16, v: &WebVariante) -> Result<()> {
        let teil = norm(teilenummer);
        let fp = fingerabdruck(v);
        self.con.execute(
            "INSERT INTO web_beleg_beleg (part_number, diagnostic_address, fingerprint, created_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (part_number, diagnostic_address) DO UPDATE SET fingerprint = excluded.fingerprint, created_at = excluded.created_at",
            params![teil, adresse, fp, crate::report::now_local()],
        )?;
        Ok(())
    }

    /// Bestätigung aufheben; `true` = es gab eine.
    pub fn web_bestaetigung_aufheben(&self, teilenummer: &str, adresse: u16) -> Result<bool> {
        let n = self.con.execute("DELETE FROM web_beleg_beleg WHERE part_number = ?1 AND diagnostic_address = ?2", params![norm(teilenummer), adresse])?;
        Ok(n > 0)
    }

    /// Alle Web-Diagnosenachweise (alle Belegarten) einer bestätigten/eindeutigen
    /// Variante für eine Teilenummer.
    pub fn web_belege(&self, teilenummer: &str, v: &WebVariante) -> Result<Vec<WebBeleg>> {
        let teil = norm(teilenummer);
        let mut st = self.con.prepare(
            "SELECT tabelle, zeile, kategorie, adresse, part_number, asam_kennung, asam_version, rod, belegart, vag_fehlernummer, dtc, felder_json
               FROM web_beleg_eintrag
              WHERE part_number = ?1 AND rod = ?2 AND asam_kennung = ?3 AND asam_version = ?4
              ORDER BY tabelle, zeile",
        )?;
        let v = st.query_map(params![teil, v.rod, v.asam_kennung, v.asam_version], row_zu_webbeleg)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }
}

/// Kurzer Anzeige-Zusatz zu einem Resolver-Ergebnis — wie
/// `asam_katalog::zusatztext`.
pub fn web_zusatztext(e: &WebZuordnungsErgebnis) -> Option<String> {
    match &e.ergebnis {
        WebErgebnis::Keine => (e.bestaetigung == Some(AsamPruefstand::Fehlt)).then(|| format!("⚠ {}", crate::tr!("Webbeleg seit Bestätigung entfernt"))),
        WebErgebnis::Eindeutig(v) => {
            let hinweis = match e.bestaetigung {
                Some(AsamPruefstand::Geaendert) => format!(" ({})", crate::tr!("Bestand seit Bestätigung geändert")),
                _ => String::new(),
            };
            Some(crate::tr!("→ {n} Diagnosenachweise ({r}){h}", n = v.belege, r = &v.rod, h = hinweis))
        }
        WebErgebnis::Mehrdeutig(liste) => Some(crate::tr!("→ {n} Varianten im Webbeleg", n = liste.len())),
    }
}

/// Belegarten, die inhaltlich zu einem Fehlercode gehören (siehe
/// [`fehler_treffer`]) — u. a. `Freeze Frame` (nur über `vag_fehlernummer`
/// auffindbar, hat kein eigenes `dtc`-Feld in den Quelltabellen).
pub const FEHLER_BELEGARTEN: &[&str] = &["Fehlerbeobachtung", "Fehlerbeobachtung Vergleichsstand", "Fehlerumgebungsdaten", "Freeze Frame"];

/// Ergebnis der Fehler-Zuordnung eines angezeigten Fehlercodes (siehe
/// [`fehler_treffer`]).
#[derive(Debug, Clone, PartialEq)]
pub enum FehlerTreffer<'a> {
    Keine,
    /// Internes VAG-Nummer passt exakt, oder es gibt ohnehin nur einen
    /// Kandidaten — sicher diesem Fehler zugeordnet.
    Sicher(Vec<&'a WebBeleg>),
    /// Nur der SAE-/DTC-Code passt, die interne VAG-Nummer ist nicht bekannt
    /// (Standard-UDS liefert sie nicht) und es gibt mehrere Belege mit
    /// unterschiedlicher interner Nummer zu diesem Code — keiner davon darf
    /// stillschweigend als DER passende gelten.
    Moeglich(Vec<&'a WebBeleg>),
}

/// Ordnet einen angezeigten Fehlercode (`code`: der exakte Code-String wie
/// ihn `uds::Dtc::code()` liefert — bei Herstellercodes die volle Dezimalzahl,
/// sonst der SAE-Code, z. B. „P0562“) den Web-Diagnosenachweisen einer bereits
/// bekannten Variante zu. Ist die interne VAG-Nummer bekannt (sie steckt im
/// `code`, wenn er rein numerisch ist) und passt exakt, entscheidet das direkt
/// — auch für `Freeze Frame`, die kein `dtc`-Feld haben und sonst nie
/// zuordenbar wären. Sonst zählt nur eine Übereinstimmung beim `dtc`-Feld
/// (SAE-Code); gibt es dabei mehrere Belege mit unterschiedlicher interner
/// Nummer, bleibt die Zuordnung unsicher (`Moeglich`) statt eine davon zu raten.
pub fn fehler_treffer<'a>(belege: &'a [WebBeleg], code: &str) -> FehlerTreffer<'a> {
    if code.is_empty() {
        return FehlerTreffer::Keine;
    }
    let relevant = |b: &&WebBeleg| FEHLER_BELEGARTEN.contains(&b.belegart.as_str());
    let exakt: Vec<&WebBeleg> = belege.iter().filter(relevant).filter(|b| !b.vag_fehlernummer.is_empty() && b.vag_fehlernummer == code).collect();
    if !exakt.is_empty() {
        return FehlerTreffer::Sicher(exakt);
    }
    let nach_dtc: Vec<&WebBeleg> = belege.iter().filter(relevant).filter(|b| !b.dtc.is_empty() && b.dtc == code).collect();
    if nach_dtc.is_empty() {
        return FehlerTreffer::Keine;
    }
    let verschiedene_nummern = nach_dtc.iter().map(|b| b.vag_fehlernummer.as_str()).filter(|v| !v.is_empty()).collect::<std::collections::BTreeSet<_>>().len();
    if verschiedene_nummern > 1 {
        FehlerTreffer::Moeglich(nach_dtc)
    } else {
        FehlerTreffer::Sicher(nach_dtc)
    }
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
    fn echte_obdb_zeile_mit_zwei_quellen_bleibt_vollstaendig_erhalten() {
        // Reale Zeile aus logs/uds-ev-ergaenzung.zip, Nachweise/obdb-uds-antwortbelege.tsv,
        // Zeile 647 (TOML-Schlüssel Web/obdb-uds-antwortbelege.tsv/000646) — unverändert
        // aus logs/uds-ev-webnachweise-ecuwerkbank.toml übernommen.
        let wert = "OBDb-Antwortbeispiele | Modell: Audi-A4 | Modelljahr: 2009 | CAN-TX: 0x7E1 | CAN-RX: 0x7E9 | DID: 0x0302 | Signal-ID: A4_DRIVE_TIME | Bezeichnung: Total drive time | Einheit: hours | Format (JSON): {\"div\":4,\"len\":16,\"max\":16383,\"unit\":\"hours\"} | Positive Antwortbeispiele: 1 | Antwortdatenlängen: 2 | Erster Sollwert aus Testdatei: 2939.75 | Antwortquelle: https://github.com/OBDb/Audi-A4/blob/b6d92921944feb8ed28b1cee67c38d158d48dae2/tests/test_cases/2009/commands/7E1.7E9.220302.yaml | Definitionsquellen: https://github.com/OBDb/Audi-A4/blob/b6d92921944feb8ed28b1cee67c38d158d48dae2/signalsets/v3/2017-2017.json | https://github.com/OBDb/Audi-A4/blob/b6d92921944feb8ed28b1cee67c38d158d48dae2/signalsets/v3/default.json | Lizenz: CC BY-SA 4.0";
        let b = web_beleg_parsen("Web/obdb-uds-antwortbelege.tsv/000646", wert).unwrap();
        assert_eq!(b.kategorie, "OBDb-Antwortbeispiele");
        assert_eq!(
            feld(&b.felder, "Definitionsquellen"),
            "https://github.com/OBDb/Audi-A4/blob/b6d92921944feb8ed28b1cee67c38d158d48dae2/signalsets/v3/2017-2017.json | https://github.com/OBDb/Audi-A4/blob/b6d92921944feb8ed28b1cee67c38d158d48dae2/signalsets/v3/default.json",
            "beide Quell-URLs bleiben in einem Feld, keine falsche Aufsplittung an den inneren \" | \""
        );
        assert_eq!(feld(&b.felder, "Antwortquelle"), "https://github.com/OBDb/Audi-A4/blob/b6d92921944feb8ed28b1cee67c38d158d48dae2/tests/test_cases/2009/commands/7E1.7E9.220302.yaml");
        assert_eq!(feld(&b.felder, "Lizenz"), "CC BY-SA 4.0");
        // keine SW-Teilenummer/ROD in dieser Tabelle — bleibt daher nur über
        // die Katalogsuche auffindbar, nie im gerätebezogenen Resolver (siehe
        // web_varianten: nur Zeilen mit rod <> '' zählen als Variante).
        assert_eq!(b.rod, "");
        assert_eq!(b.teilenummer, "");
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

    #[test]
    fn eingebettetes_label_im_freitext_erzeugt_keine_falsche_zuordnung() {
        // Ein Freitextfeld (hier: Beobachtung) zitiert wörtlich eine fremde
        // Zeile, die selbst " | ROD im Webbeleg: …" und " | ASAM-Version: …"
        // enthält. Das darf nie als echte Feldgrenze gelesen werden — sonst
        // entstünde aus reinem Freitext eine erfundene Steuergerätezuordnung.
        let wert = "Öffentliche Scans | Adresse: 13 | SW-Teilenummer: 5Q0907572R | Belegart: Steuergerätezuordnung | Beobachtung: Im Forum wortgleich zitiert: \"... | ROD im Webbeleg: FAKE999.rod | ASAM-Version: 000000 ...\" | Quelle: foo";
        let b = web_beleg_parsen("Web/x.tsv/1", wert).unwrap();
        assert_eq!(b.adresse, "13");
        assert_eq!(b.teilenummer, "5Q0907572R");
        assert_eq!(b.rod, "", "kein ROD aus einem Zitat im Freitext");
        assert_eq!(b.asam_version, "", "keine ASAM-Version aus einem Zitat im Freitext");
        // Bei unklarer Feldgrenze bleibt der Beleg weiterhin durchsuchbar: der
        // komplette Zitat-Text inkl. der eingebetteten Label-Namen bleibt im
        // Beobachtung-Feld erhalten statt verworfen zu werden.
        let beobachtung = feld(&b.felder, "Beobachtung");
        assert!(beobachtung.contains("ROD im Webbeleg: FAKE999.rod"), "Text bleibt für Anzeige/Volltextsuche erhalten: {beobachtung:?}");
        assert!(beobachtung.contains("ASAM-Version: 000000"));
        assert_eq!(feld(&b.felder, "Quelle"), "foo");
    }

    // ------------------------------------------------------------ Resolver

    use crate::db::QuellArt;

    fn zuordnung(name: &str, version: &str, rod: &str) -> AsamZuordnung {
        AsamZuordnung { name: name.into(), version: version.into(), rod: rod.into() }
    }

    /// Legt eine Quelle und einen Web-Beleg für Tests an; gibt die `source_id` zurück.
    #[allow(clippy::too_many_arguments)]
    fn beleg_anlegen(db: &Db, teilenummer: &str, rod: &str, asam_kennung: &str, asam_version: &str, belegart: &str, vag_fehlernummer: &str, dtc: &str) -> i64 {
        let source_id = db.quelle_anlegen(QuellArt::Community, "Testquelle", "1", "frei", "Test").unwrap();
        db.con
            .execute(
                "INSERT INTO web_beleg_eintrag (source_id, tabelle, zeile, kategorie, adresse, part_number, asam_kennung, asam_version, rod, belegart, vag_fehlernummer, dtc, felder_json)
                 VALUES (?1, 'test.tsv', 1, 'Öffentliche Scans', '', ?2, ?3, ?4, ?5, ?6, ?7, ?8, '[]')",
                params![source_id, norm(teilenummer), asam_kennung, asam_version, rod, belegart, vag_fehlernummer, dtc],
            )
            .unwrap();
        source_id
    }

    #[test]
    fn eindeutige_variante_nach_teilenummer() {
        let db = Db::im_speicher().unwrap();
        beleg_anlegen(&db, "1K0907530AA", "DEMO_Motor.rod", "DEMO_Motor", "30.0.0", "Steuergerätezuordnung", "", "");

        let z = zuordnung("", "", "");
        match db.web_zuordnung("1K0907530AA", 0x01, &z).unwrap().ergebnis {
            WebErgebnis::Eindeutig(v) => {
                assert_eq!(v.rod, "DEMO_Motor.rod");
                assert_eq!(v.asam_kennung, "DEMO_Motor");
                assert_eq!(v.belege, 1);
            }
            other => panic!("erwartet Eindeutig, war {other:?}"),
        }
    }

    #[test]
    fn widerspruechliche_variante_bleibt_mehrdeutig() {
        // echter Datenfall (5Q0907572S): dieselbe Teilenummer mit zwei
        // verschiedenen ROD-Dateien aus zwei Belegen.
        let db = Db::im_speicher().unwrap();
        beleg_anlegen(&db, "5Q0907572S", "EV_ACCBOSCHVW416_003_VW37.rod", "EV_ACCBOSCHVW416", "003015", "Steuergerätezuordnung", "", "");
        beleg_anlegen(&db, "5Q0907572S", "EV_ACCBOSCHVW416_003_VW41.rod", "EV_ACCBOSCHVW416", "003015", "Steuergerätezuordnung", "", "");

        let z = zuordnung("", "", "");
        match db.web_zuordnung("5Q0907572S", 0x13, &z).unwrap().ergebnis {
            WebErgebnis::Mehrdeutig(v) => {
                assert_eq!(v.len(), 2);
                assert_ne!(v[0].rod, v[1].rod, "keine stille Zusammenführung");
            }
            other => panic!("erwartet Mehrdeutig, war {other:?}"),
        }
    }

    #[test]
    fn bereits_bekannte_asam_zuordnung_entscheidet_direkt() {
        let db = Db::im_speicher().unwrap();
        beleg_anlegen(&db, "5Q0907572S", "EV_ACCBOSCHVW416_003_VW37.rod", "EV_ACCBOSCHVW416", "003015", "Steuergerätezuordnung", "", "");
        beleg_anlegen(&db, "5Q0907572S", "EV_ACCBOSCHVW416_003_VW41.rod", "EV_ACCBOSCHVW416", "003015", "Steuergerätezuordnung", "", "");

        // das Steuergerät meldet selbst bereits die VW41-Variante
        let z = zuordnung("EV_ACCBOSCHVW416", "003015", "EV_ACCBOSCHVW416_003_VW41.rod");
        match db.web_zuordnung("5Q0907572S", 0x13, &z).unwrap().ergebnis {
            WebErgebnis::Eindeutig(v) => assert_eq!(v.rod, "EV_ACCBOSCHVW416_003_VW41.rod"),
            other => panic!("erwartet Eindeutig (bereits bekannt), war {other:?}"),
        }
    }

    #[test]
    fn keine_variante_ohne_beleg() {
        let db = Db::im_speicher().unwrap();
        let z = zuordnung("", "", "");
        assert_eq!(db.web_zuordnung("UNBEKANNT", 0x01, &z).unwrap().ergebnis, WebErgebnis::Keine);
    }

    #[test]
    fn bestaetigung_wird_bei_naechstem_abruf_verwendet() {
        let db = Db::im_speicher().unwrap();
        beleg_anlegen(&db, "5Q0907572S", "EV_ACCBOSCHVW416_003_VW37.rod", "EV_ACCBOSCHVW416", "003015", "Steuergerätezuordnung", "", "");
        beleg_anlegen(&db, "5Q0907572S", "EV_ACCBOSCHVW416_003_VW41.rod", "EV_ACCBOSCHVW416", "003015", "Steuergerätezuordnung", "", "");
        let varianten = db.web_varianten("5Q0907572S").unwrap();
        assert_eq!(varianten.len(), 2);

        db.web_bestaetigen("5Q0907572S", 0x13, &varianten[1]).unwrap();

        let z = zuordnung("", "", "");
        let r = db.web_zuordnung("5Q0907572S", 0x13, &z).unwrap();
        assert_eq!(r.bestaetigung, Some(AsamPruefstand::Gueltig));
        match r.ergebnis {
            WebErgebnis::Eindeutig(v) => assert_eq!(v, varianten[1]),
            other => panic!("erwartet Eindeutig (bestätigt), war {other:?}"),
        }
    }

    #[test]
    fn bestaetigung_nach_geaendertem_bestand_erkannt() {
        let db = Db::im_speicher().unwrap();
        beleg_anlegen(&db, "5Q0907572S", "EV_ACCBOSCHVW416_003_VW37.rod", "EV_ACCBOSCHVW416", "003015", "Steuergerätezuordnung", "", "");
        beleg_anlegen(&db, "5Q0907572S", "EV_ACCBOSCHVW416_003_VW41.rod", "EV_ACCBOSCHVW416", "003015", "Steuergerätezuordnung", "", "");
        let varianten = db.web_varianten("5Q0907572S").unwrap();
        db.web_bestaetigen("5Q0907572S", 0x13, &varianten[1]).unwrap();

        // ein neuer Beleg zur selben Variante ändert ihre Belegzahl
        beleg_anlegen(&db, "5Q0907572S", "EV_ACCBOSCHVW416_003_VW41.rod", "EV_ACCBOSCHVW416", "003015", "Fehlerbeobachtung", "16401", "C102D");

        let z = zuordnung("", "", "");
        let r = db.web_zuordnung("5Q0907572S", 0x13, &z).unwrap();
        assert_eq!(r.bestaetigung, Some(AsamPruefstand::Geaendert));
        match r.ergebnis {
            WebErgebnis::Mehrdeutig(v) => assert_eq!(v.len(), 2, "weiterhin die rohe, aktuelle Liste"),
            other => panic!("erwartet weiterhin Mehrdeutig, war {other:?}"),
        }
    }

    #[test]
    fn bestaetigung_nach_entfernter_quelle_erkannt() {
        let db = Db::im_speicher().unwrap();
        let q1 = beleg_anlegen(&db, "1K0907530AA", "DEMO_Motor.rod", "DEMO_Motor", "30.0.0", "Steuergerätezuordnung", "", "");
        let v = db.web_varianten("1K0907530AA").unwrap();
        db.web_bestaetigen("1K0907530AA", 0x01, &v[0]).unwrap();

        assert!(db.quelle_entfernen(q1).unwrap());

        let z = zuordnung("", "", "");
        let r = db.web_zuordnung("1K0907530AA", 0x01, &z).unwrap();
        assert_eq!(r.bestaetigung, Some(AsamPruefstand::Fehlt));
        assert_eq!(r.ergebnis, WebErgebnis::Keine);
        assert_eq!(web_zusatztext(&r).as_deref(), Some("⚠ Webbeleg seit Bestätigung entfernt"));
    }

    #[test]
    fn bestaetigung_aufheben_entfernt_sie() {
        let db = Db::im_speicher().unwrap();
        beleg_anlegen(&db, "5Q0907572S", "EV_ACCBOSCHVW416_003_VW37.rod", "EV_ACCBOSCHVW416", "003015", "Steuergerätezuordnung", "", "");
        beleg_anlegen(&db, "5Q0907572S", "EV_ACCBOSCHVW416_003_VW41.rod", "EV_ACCBOSCHVW416", "003015", "Steuergerätezuordnung", "", "");
        let varianten = db.web_varianten("5Q0907572S").unwrap();
        db.web_bestaetigen("5Q0907572S", 0x13, &varianten[0]).unwrap();
        let z = zuordnung("", "", "");
        assert!(matches!(db.web_zuordnung("5Q0907572S", 0x13, &z).unwrap().ergebnis, WebErgebnis::Eindeutig(_)));

        assert!(db.web_bestaetigung_aufheben("5Q0907572S", 0x13).unwrap());
        assert!(!db.web_bestaetigung_aufheben("5Q0907572S", 0x13).unwrap(), "zweites Aufheben: keine mehr da");

        let r = db.web_zuordnung("5Q0907572S", 0x13, &z).unwrap();
        assert_eq!(r.bestaetigung, None);
        assert!(matches!(r.ergebnis, WebErgebnis::Mehrdeutig(_)));
    }

    #[test]
    fn web_belege_liefert_alle_belegarten_der_bestaetigten_variante() {
        let db = Db::im_speicher().unwrap();
        beleg_anlegen(&db, "3Q0909059AF", "EV_BrakeBoostG2BoschVW48X_015.rod", "EV_BrakeBoostG2BoschVW48X", "015024", "Steuergerätezuordnung", "", "");
        beleg_anlegen(&db, "3Q0909059AF", "EV_BrakeBoostG2BoschVW48X_015.rod", "EV_BrakeBoostG2BoschVW48X", "015024", "Fehlerbeobachtung", "172400", "P0562");
        beleg_anlegen(&db, "3Q0909059AF", "EV_BrakeBoostG2BoschVW48X_015.rod", "EV_BrakeBoostG2BoschVW48X", "015024", "Fehlerbeobachtung", "172416", "P0562");

        let varianten = db.web_varianten("3Q0909059AF").unwrap();
        assert_eq!(varianten.len(), 1);
        assert_eq!(varianten[0].belege, 3);

        let belege = db.web_belege("3Q0909059AF", &varianten[0]).unwrap();
        assert_eq!(belege.len(), 3);
        let fehlerbeobachtungen: Vec<&str> = belege.iter().filter(|b| b.belegart == "Fehlerbeobachtung").map(|b| b.vag_fehlernummer.as_str()).collect();
        assert_eq!(fehlerbeobachtungen, vec!["172400", "172416"], "mehrere interne Nummern bleiben einzeln sichtbar");
    }

    // ------------------------------------------------------- fehler_treffer

    fn beobachtung(vag: &str, dtc: &str) -> WebBeleg {
        WebBeleg {
            tabelle: "test.tsv".into(),
            zeile: 1,
            kategorie: "Öffentliche Scans".into(),
            adresse: String::new(),
            teilenummer: "3Q0909059AF".into(),
            asam_kennung: "EV_BrakeBoostG2BoschVW48X".into(),
            asam_version: "015024".into(),
            rod: "EV_BrakeBoostG2BoschVW48X_015.rod".into(),
            belegart: "Fehlerbeobachtung".into(),
            vag_fehlernummer: vag.into(),
            dtc: dtc.into(),
            felder: Vec::new(),
        }
    }

    fn freeze_frame(vag: &str) -> WebBeleg {
        WebBeleg { belegart: "Freeze Frame".into(), dtc: String::new(), ..beobachtung(vag, "") }
    }

    #[test]
    fn echtes_beispiel_bekannte_interne_nummer_entscheidet_direkt() {
        // Realer Fall: 24 verschiedene VAG-Fehlernummern zu P0562 00 (siehe
        // echtes_beispiel_fehlerbeobachtung_mit_mehreren_internen_nummern).
        // Meldet das Steuergerät eine davon als VAG-Hersteller-Code (so wie
        // `uds::Dtc::code()` sie liefert, ohne Umweg über den Anzeigetext),
        // entscheidet die exakt passende Nummer — auch bei vielen Kandidaten.
        let belege: Vec<WebBeleg> = (1..=24).map(|i| beobachtung(&format!("1724{i:02}"), "P0562")).collect();
        match fehler_treffer(&belege, "172405") {
            FehlerTreffer::Sicher(v) => {
                assert_eq!(v.len(), 1);
                assert_eq!(v[0].vag_fehlernummer, "172405");
            }
            other => panic!("erwartet Sicher, war {other:?}"),
        }
    }

    #[test]
    fn unbekannte_interne_nummer_bei_mehreren_treffern_bleibt_moeglich() {
        // Standard-UDS liefert bei genormten Codes keine interne VAG-Nummer —
        // `code` ist dann nur der SAE-Code "P0562". Mehrere Belege mit
        // unterschiedlicher interner Nummer zum selben Code dürfen dann nicht
        // zu einem geraten "dem" Treffer werden.
        let belege = vec![beobachtung("172400", "P0562"), beobachtung("172416", "P0562")];
        match fehler_treffer(&belege, "P0562") {
            FehlerTreffer::Moeglich(v) => assert_eq!(v.len(), 2),
            other => panic!("erwartet Moeglich, war {other:?}"),
        }
    }

    #[test]
    fn einziger_treffer_ohne_interne_nummer_bleibt_sicher() {
        let belege = vec![beobachtung("", "P0562")];
        match fehler_treffer(&belege, "P0562") {
            FehlerTreffer::Sicher(v) => assert_eq!(v.len(), 1),
            other => panic!("erwartet Sicher (einziger Kandidat), war {other:?}"),
        }
    }

    #[test]
    fn freeze_frame_haengt_nur_bei_exakter_interner_nummer() {
        let belege = vec![beobachtung("172400", "P0562"), beobachtung("172416", "P0562"), freeze_frame("172400"), freeze_frame("172416")];
        // Nur der SAE-Code bekannt (keine interne Nummer) → Freeze Frames
        // haben kein `dtc`-Feld und werden daher NIE spekulativ angehängt.
        match fehler_treffer(&belege, "P0562") {
            FehlerTreffer::Moeglich(v) => assert!(v.iter().all(|b| b.belegart == "Fehlerbeobachtung"), "kein Freeze Frame ohne bekannte interne Nummer"),
            other => panic!("erwartet Moeglich, war {other:?}"),
        }
        // Interne Nummer bekannt und passt → genau das zugehörige Freeze Frame, sonst nichts.
        match fehler_treffer(&belege, "172400") {
            FehlerTreffer::Sicher(v) => {
                assert_eq!(v.len(), 2, "Fehlerbeobachtung + Freeze Frame zur selben Nummer");
                assert!(v.iter().any(|b| b.belegart == "Freeze Frame"));
                assert!(v.iter().all(|b| b.vag_fehlernummer == "172400"));
            }
            other => panic!("erwartet Sicher, war {other:?}"),
        }
    }

    #[test]
    fn kein_treffer_ohne_passenden_code() {
        let belege = vec![beobachtung("172400", "P0562")];
        assert_eq!(fehler_treffer(&belege, "P0300"), FehlerTreffer::Keine);
        assert_eq!(fehler_treffer(&belege, ""), FehlerTreffer::Keine);
    }
}
