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
use super::katalog_extern;
use super::teile::norm;
use super::{Db, Importart};
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use std::path::Path;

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
    // Leeres Sammlung- oder Dateiname-Segment (z. B. Schlüssel „ASAM/x/“) ergäbe
    // sonst einen Eintrag mit leerem Feld — ein leerer String darf nie zu einem
    // Treffer passen (siehe Doc-Kommentar der Funktion und Resolver-Prüfung).
    if sammlung.is_empty() || dateiname.is_empty() {
        return None;
    }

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
            // Ein Label ohne tatsächlichen Wert (nur Leerzeichen) zählt als fehlend,
            // nicht als `Some("")` — die Datensatz-ID ist ein Pflichtfeld.
            "Datensatz-ID" => datensatz_id = (!wert.trim().is_empty()).then(|| wert.to_string()),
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

/// Dateiname (ohne Pfadanteil) einer [`AsamZuordnung`], wie ihn
/// [`Db::asam_katalog_zuordnung`] auch intern verwendet — für Aufrufer, die
/// anschließend mit demselben Schlüssel [`Db::asam_katalog_bestaetigen`] oder
/// [`Db::asam_katalog_bestaetigung_aufheben`] aufrufen wollen (z. B. die
/// GUI-Kandidatenliste).
pub fn dateiname(z: &AsamZuordnung) -> &str {
    basisname(&z.rod)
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
    /// einziger Kandidat passt dazu, greift zuerst ein Ersatz-Beleg: der
    /// Dateiname aus `rod` ohne `.rod`-Endung gilt ebenfalls als gemeldete
    /// Identität, da das Gerät ihn selbst ausdrücklich angibt (manche Geräte
    /// melden sonst nur einen generischen Plattform-Namen, der von der
    /// Katalog-Kennung abweicht). Passt auch dieser Ersatz-Beleg bei keinem
    /// Kandidaten, ist es ein echtes Nicht-Treffen — dann liefert die Funktion
    /// sofort [`AsamErgebnis::Keine`], statt mit der vollen (unbereinigten) Liste
    /// weiterzumachen; sonst könnte der nachfolgende Versionsfilter einen
    /// Kandidaten treffen, dessen `asam_kennung` dem gemeldeten `name` aktiv
    /// widerspricht.
    ///
    /// Die ASAM-Version (`version`) und der Katalog-Datenstand (`sammlung`)
    /// sind unterschiedliche Angaben ohne gemeinsames Format — ein Vergleich
    /// schlägt bei echten Daten oft fehl, obwohl der Dateiname/Name eindeutig
    /// passt. Der Datenstand gilt NUR dann als bestätigt, wenn `version`
    /// nicht leer ist UND mindestens ein Kandidat eine passende `sammlung`
    /// hat. Eine leere `version` bestätigt nichts — der Datenstand bleibt
    /// dann ebenfalls offen, selbst wenn nach dem Namensfilter nur ein
    /// einziger Kandidat übrig ist (z. B. weil der Katalog für diesen
    /// Dateinamen ohnehin nur einen Treffer enthält): ein nicht bestätigter
    /// Datenstand wird NIE automatisch als [`AsamErgebnis::Eindeutig`]
    /// zurückgegeben, sondern immer zur manuellen Auswahl als
    /// [`AsamErgebnis::Mehrdeutig`] angeboten. Eine spätere manuelle
    /// Bestätigung ([`Db::asam_katalog_zuordnung`]) zeigt den Kandidaten
    /// danach trotzdem direkt an.
    pub fn asam_katalog_kandidaten(&self, z: &AsamZuordnung) -> Result<AsamErgebnis> {
        let basisname = basisname(&z.rod);
        // Zusätzliche Verteidigungslinie (der Parser lässt so einen Kandidaten gar
        // nicht erst entstehen, siehe `asam_eintrag_parsen`): ein leerer Dateiname
        // darf nie als Suchschlüssel verwendet werden — sonst könnte ein Kandidat
        // mit ebenso leerem `dateiname` (z. B. auf anderem Weg in die Datenbank
        // gelangt) fälschlich als Treffer gelten.
        if basisname.is_empty() {
            return Ok(AsamErgebnis::Keine);
        }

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

        // Ergänzt um Kandidaten aus dem registrierten externen Katalog (Task 2),
        // direkt nach der lokalen Schleife und VOR dem Leer-Check sowie dem
        // Namens-/Versionsfilter — damit lokale und externe Kandidaten densel-
        // ben, einzigen Filter-/Mehrdeutigkeits-Durchlauf durchlaufen. Das wirkt
        // auch, wenn `basisname` gar keinen lokalen Textkatalog-Eintrag hat
        // (leere `kandidaten`-Liste bis hierhin) — der Leer-Check greift erst
        // danach.
        //
        // Der Katalog ist eine fremde Datei (verschoben, abgeschnitten, unvoll-
        // ständig): jeder Fehler dort heißt „keine externen Kandidaten“, nie
        // „keine Auflösung“. Den Grund zeigt die Quellen-Liste (`zeilenzahl`).
        if let Some(katalog) = self.quellen()?.into_iter().find(|q| q.import == Importart::Katalog) {
            let extern_kandidaten = katalog_extern::externe_asam_kandidaten(Path::new(&katalog.herkunft), katalog.id, &katalog.name, &katalog.version, basisname);
            kandidaten.extend(extern_kandidaten.unwrap_or_default());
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
                // `name` ist nicht leer, aber kein Kandidat passt dazu. Bevor das
                // als echtes Nicht-Treffen gilt: das Gerät hat über `rod` selbst
                // eine zweite Identität ausdrücklich belegt (Dateiname ohne
                // Endung) — manche Geräte melden einen eigenen (z. B.
                // generischen Plattform-)Namen, der von der Katalog-Kennung
                // abweicht, verweisen aber per `rod` exakt auf die passende
                // Datei. Passt dieser Ersatz-Beleg, zählt er als Treffer; sonst
                // bleibt es beim echten Nicht-Treffen (sofort `Keine`, nie mit
                // der vollen, unbereinigten Liste weitermachen — sonst könnte
                // der Versionsfilter einen zum `name` widersprüchlichen
                // Kandidaten treffen).
                let rod_kennung = basisname.strip_suffix(".rod").unwrap_or(basisname);
                let ueber_rod: Vec<&AsamKandidat> = if rod_kennung.is_empty() {
                    Vec::new()
                } else {
                    aktuelle.iter().copied().filter(|k| k.asam_kennung == rod_kennung).collect()
                };
                if ueber_rod.is_empty() {
                    return Ok(AsamErgebnis::Keine);
                }
                aktuelle = ueber_rod;
            } else {
                aktuelle = eingeschraenkt;
            }
        }

        // Die ASAM-Version des Geräts (`z.version`) und der Katalog-Datenstand
        // (`sammlung`) sind unterschiedliche Angaben (keine gemeinsame
        // Formatvorgabe) — der konkrete Datenstand gilt nur dann als bestätigt,
        // wenn `z.version` nicht leer ist UND mindestens ein verbleibender
        // Kandidat eine passende `sammlung` hat. Eine leere `z.version`
        // bestätigt nichts: auch dann bleibt der Datenstand offen, selbst wenn
        // nur ein einziger Kandidat übrig ist (Randfall aus echten Daten —
        // Gerät ohne gemeldete ASAM-Version, Katalog mit genau einem Treffer
        // für den Dateinamen). Das darf nicht stillschweigend als `Eindeutig`
        // durchgehen: die Funktion muss ihn stattdessen zur manuellen Auswahl
        // anbieten (`Mehrdeutig`), statt eine nicht bestätigte Übereinstimmung
        // als sicher auszugeben. Eine spätere manuelle Bestätigung
        // (`Db::asam_katalog_zuordnung`) darf ihn danach trotzdem direkt
        // anzeigen — sie prüft unabhängig davon jeden aktuellen Kandidaten.
        let mut datenstand_bestaetigt = false;
        if !z.version.is_empty() {
            let eingeschraenkt: Vec<&AsamKandidat> = aktuelle.iter().copied().filter(|k| k.sammlung == z.version).collect();
            if !eingeschraenkt.is_empty() {
                aktuelle = eingeschraenkt;
                datenstand_bestaetigt = true;
            }
        }

        if aktuelle.len() == 1 && datenstand_bestaetigt {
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

/// Ergebnis der erneuten Prüfung einer gespeicherten Bestätigung (wie
/// `labelwahl::Pruefstand`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsamPruefstand {
    /// einer der aktuellen Kandidaten hat noch denselben Fingerabdruck
    Gueltig,
    /// Kandidaten zu dieser Datei vorhanden, aber keiner mit unverändertem Inhalt
    Geaendert,
    /// kein Katalogeintrag mehr zu dieser Datei (Quelle entfernt oder ersetzt)
    Fehlt,
}

/// Resolver-Ergebnis, ergänzt um eine ggf. gültige gespeicherte Bestätigung.
/// Eine gültige Bestätigung geht einem neuen `Mehrdeutig` vor: `ergebnis`
/// zeigt dann bereits `Eindeutig` mit dem bestätigten Kandidaten. Bei
/// `Geaendert`/`Fehlt` bleibt `ergebnis` dagegen unverändert (das rohe
/// Resolver-Ergebnis, z. B. weiterhin `Mehrdeutig`) — die alte Bestätigung
/// wird dann NICHT blind weiterverwendet, `bestaetigung` zeigt nur den Hinweis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsamZuordnungsErgebnis {
    pub ergebnis: AsamErgebnis,
    /// `None`, wenn keine Bestätigung gespeichert ist
    pub bestaetigung: Option<AsamPruefstand>,
}

/// Kurzer Anzeige-Zusatz zu einem Resolver-Ergebnis, für reine Textzeilen
/// (`swinfo::datenbank_zeilen`, `Db::teileansicht`): bei
/// [`AsamErgebnis::Eindeutig`] Quelle, Sammlung und Datensatz-ID (mit Hinweis,
/// falls eine gespeicherte Bestätigung nicht mehr zum aktuellen Katalog
/// passt), bei [`AsamErgebnis::Mehrdeutig`] nur die Kandidatenzahl — Details
/// dazu gehören in die GUI-Kandidatenliste (siehe [`Db::asam_katalog_bestaetigen`]).
/// Bei [`AsamErgebnis::Keine`] `None`, AUSSER es gab eine jetzt ungültige
/// Bestätigung ([`AsamPruefstand::Fehlt`]) — dann ein Warnhinweis statt
/// stillschweigend nichts anzuzeigen.
///
/// Review Focus: `AsamPruefstand::Fehlt` tritt laut Resolver
/// (`Db::asam_bestaetigung_pruefen`) ausschließlich auf, wenn die aktuelle
/// Kandidatenliste leer ist — und das ist nur bei `AsamErgebnis::Keine` der
/// Fall (`kandidatenliste()`/`asam_katalog_kandidaten()` garantieren bei
/// `Eindeutig`/`Mehrdeutig` mindestens einen Kandidaten). Die Kombination
/// `Eindeutig` + `Fehlt` kann also nie eintreten; der Hinweis gehört deshalb
/// in den `Keine`-Zweig, nicht in den `Eindeutig`-Zweig.
pub fn zusatztext(e: &AsamZuordnungsErgebnis) -> Option<String> {
    match &e.ergebnis {
        AsamErgebnis::Keine => (e.bestaetigung == Some(AsamPruefstand::Fehlt)).then(|| format!("⚠ {}", crate::tr!("Katalogeintrag seit Bestätigung entfernt"))),
        AsamErgebnis::Eindeutig(k) => {
            let hinweis = match e.bestaetigung {
                Some(AsamPruefstand::Geaendert) => format!(" ({})", crate::tr!("Katalog seit Bestätigung geändert")),
                // Fehlt: unerreichbar bei Eindeutig (siehe Doc-Kommentar oben)
                _ => String::new(),
            };
            Some(crate::tr!("→ {q} · {s} · Datensatz {d}{h}{a}", q = &k.quelle, s = &k.sammlung, d = &k.datensatz_id, h = hinweis, a = abschnitte_text(k)))
        }
        AsamErgebnis::Mehrdeutig(liste) => Some(crate::tr!("→ {n} Kandidaten im Textkatalog", n = liste.len())),
    }
}

/// Lesbare/offene Abschnitte eines Kandidaten als Anzeigetext, z. B. „ · lesbar
/// CMP, MWB · offen MWB“ — nur die nicht-leeren Teile, leer, wenn beide leer
/// sind (manche Katalogeinträge melden keine Abschnitte). Auch für die
/// GUI-Kandidatenliste bei Mehrdeutigkeit (siehe `datenbank_tab.rs`), daher
/// `pub` (wie [`zusatztext`]) statt nur `pub(crate)` — GUI/CLI sind eigene
/// Binärziele, kein Teil der Bibliothekscrate.
pub fn abschnitte_text(k: &AsamKandidat) -> String {
    let mut teile = Vec::new();
    if !k.vorhanden.is_empty() {
        teile.push(crate::tr!("lesbar {a}", a = k.vorhanden.join(", ")));
    }
    if !k.offen.is_empty() {
        teile.push(crate::tr!("offen {a}", a = k.offen.join(", ")));
    }
    if teile.is_empty() {
        String::new()
    } else {
        format!(" · {}", teile.join(" · "))
    }
}

/// Fingerabdruck eines Kandidaten (Quelle, Version, Sammlung, ASAM-Kennung,
/// Datensatz-ID, lesbare/offene Abschnitte, in fester Reihenfolge) — ändert
/// sich garantiert, wenn sich der Inhalt eines Reimports ändert (Review Focus:
/// gleicher Dateiname, aber andere Datensatz-ID/Abschnitte darf eine alte
/// Bestätigung nicht stillschweigend weiter gültig erscheinen lassen).
fn asam_fingerabdruck(k: &AsamKandidat) -> String {
    let text = format!("{}\0{}\0{}\0{}\0{}\0{}\0{}", k.quelle, k.quelle_version, k.sammlung, k.asam_kennung, k.datensatz_id, k.vorhanden.join(","), k.offen.join(","));
    crate::update::sha256(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Die aktuellen Kandidaten eines Resolver-Ergebnisses als Liste (für den
/// Abgleich mit einer gespeicherten Bestätigung).
fn kandidatenliste(e: &AsamErgebnis) -> Vec<AsamKandidat> {
    match e {
        AsamErgebnis::Keine => Vec::new(),
        AsamErgebnis::Eindeutig(k) => vec![k.clone()],
        AsamErgebnis::Mehrdeutig(ks) => ks.clone(),
    }
}

impl Db {
    /// Eine Bestätigung erneut prüfen: passt einer der aktuellen Kandidaten
    /// (gleicher Fingerabdruck) noch zur gespeicherten Bestätigung?
    fn asam_bestaetigung_pruefen(&self, aktuelle: &[AsamKandidat], fp: &str) -> AsamPruefstand {
        if aktuelle.is_empty() {
            return AsamPruefstand::Fehlt;
        }
        if aktuelle.iter().any(|k| asam_fingerabdruck(k) == fp) {
            AsamPruefstand::Gueltig
        } else {
            AsamPruefstand::Geaendert
        }
    }

    /// Einen Kandidaten für Teilenummer, Diagnoseadresse und Dateiname
    /// ausdrücklich bestätigen (Mehrdeutigkeit manuell auflösen).
    pub fn asam_katalog_bestaetigen(&self, teilenummer: &str, adresse: u16, dateiname: &str, kandidat: &AsamKandidat) -> Result<()> {
        let teil = norm(teilenummer);
        let fp = asam_fingerabdruck(kandidat);
        self.con.execute(
            "INSERT INTO asam_katalog_beleg (part_number, diagnostic_address, dateiname, fingerprint, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (part_number, diagnostic_address, dateiname) DO UPDATE SET fingerprint = excluded.fingerprint, created_at = excluded.created_at",
            params![teil, adresse, dateiname, fp, crate::report::now_local()],
        )?;
        Ok(())
    }

    /// Bestätigung aufheben; `true` = es gab eine.
    pub fn asam_katalog_bestaetigung_aufheben(&self, teilenummer: &str, adresse: u16, dateiname: &str) -> Result<bool> {
        let n = self.con.execute(
            "DELETE FROM asam_katalog_beleg WHERE part_number = ?1 AND diagnostic_address = ?2 AND dateiname = ?3",
            params![norm(teilenummer), adresse, dateiname],
        )?;
        Ok(n > 0)
    }

    /// Wie [`Db::asam_katalog_kandidaten`], ergänzt um eine ggf. gespeicherte,
    /// erneut geprüfte Bestätigung (siehe [`AsamZuordnungsErgebnis`]).
    pub fn asam_katalog_zuordnung(&self, teilenummer: &str, adresse: u16, z: &AsamZuordnung) -> Result<AsamZuordnungsErgebnis> {
        let teil = norm(teilenummer);
        let dateiname = basisname(&z.rod);
        let ergebnis = self.asam_katalog_kandidaten(z)?;
        let gespeichert: Option<String> = self
            .con
            .query_row(
                "SELECT fingerprint FROM asam_katalog_beleg WHERE part_number = ?1 AND diagnostic_address = ?2 AND dateiname = ?3",
                params![teil, adresse, dateiname],
                |r| r.get(0),
            )
            .optional()?;
        let Some(fp) = gespeichert else {
            return Ok(AsamZuordnungsErgebnis { ergebnis, bestaetigung: None });
        };
        let aktuelle = kandidatenliste(&ergebnis);
        Ok(match self.asam_bestaetigung_pruefen(&aktuelle, &fp) {
            AsamPruefstand::Gueltig => {
                let k = aktuelle.into_iter().find(|k| asam_fingerabdruck(k) == fp).expect("gerade als vorhanden geprüft");
                AsamZuordnungsErgebnis { ergebnis: AsamErgebnis::Eindeutig(k), bestaetigung: Some(AsamPruefstand::Gueltig) }
            }
            stand => AsamZuordnungsErgebnis { ergebnis, bestaetigung: Some(stand) },
        })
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

    /// Review-Fund (sicherheitsrelevant): ein leeres Dateiname-Segment im
    /// Schlüssel darf nicht zu einem `AsamEintrag` mit leerem `dateiname` führen
    /// — sonst könnte ein Gerät mit leerem gemeldeten `.rod`-Namen fälschlich
    /// darauf treffen (das Muster „ein leerer String passt zu allem“).
    #[test]
    fn ueberspringt_eintrag_mit_leerem_dateiname_im_schluessel() {
        assert_eq!(
            asam_eintrag_parsen("ASAM/30.0.0/", "DEMO_Motor.rod · 30.0.0 · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 123456"),
            None
        );
    }

    /// Wie oben, für ein leeres Sammlung-Segment.
    #[test]
    fn ueberspringt_eintrag_mit_leerer_sammlung_im_schluessel() {
        assert_eq!(
            asam_eintrag_parsen("ASAM//DEMO_Motor.rod", "DEMO_Motor.rod ·  · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 123456"),
            None
        );
    }

    /// Review-Fund: ein Label ohne tatsächlichen Wert (nur Leerzeichen nach
    /// „Datensatz-ID“) darf nicht als `Some("")` durchgehen — die Datensatz-ID
    /// ist laut Doku ein Pflichtfeld für eine belastbare Zuordnung.
    #[test]
    fn ueberspringt_eintrag_mit_nur_leerzeichen_als_datensatz_id() {
        assert_eq!(
            asam_eintrag_parsen(
                "ASAM/30.0.0/DEMO_Motor.rod",
                "DEMO_Motor.rod · 30.0.0 · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID  | Lesbare Abschnitte CMP",
            ),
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

        // version bestätigt hier zusätzlich den Datenstand (beide Kandidaten
        // teilen dieselbe Sammlung) — dieser Test prüft isoliert den
        // Namens-Tie-Breaker, nicht die Datenstand-Bestätigung (siehe dazu
        // `leere_version_bei_einzelnem_kandidaten_erfordert_auswahl`).
        let z = zuordnung("DEMO_Getriebe", "30.0.0", "DEMO_Motor.rod");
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

    /// Review-Fund (sicherheitsrelevant): auch wenn ein Kandidat mit leerem
    /// `dateiname` am Parser vorbei in die Datenbank gelangt (zusätzliche
    /// Verteidigungslinie), darf eine `AsamZuordnung` mit leerem oder auf „/“
    /// endendem `rod` nie als Treffer gelten — der Resolver muss die
    /// Kandidatensuche dafür erst gar nicht durchführen.
    #[test]
    fn resolver_liefert_keine_bei_leerem_dateinamen_auch_mit_passendem_kandidaten() {
        let db = Db::im_speicher().unwrap();
        let source_id = db.quelle_anlegen(QuellArt::Community, "Testkatalog", "1", "frei", "Test").unwrap();
        db.con
            .execute(
                "INSERT INTO asam_katalog_eintrag (source_id, sammlung, dateiname, asam_kennung, datensatz_id, vorhanden, offen)
                 VALUES (?1, '30.0.0', '', '', '123456', '', '')",
                params![source_id],
            )
            .unwrap();

        assert_eq!(db.asam_katalog_kandidaten(&zuordnung("", "", "")).unwrap(), AsamErgebnis::Keine);
        assert_eq!(db.asam_katalog_kandidaten(&zuordnung("", "", "pfad/")).unwrap(), AsamErgebnis::Keine);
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

    /// Praxisfall: Ein Gerät meldet einen eigenen (z. B. generischen
    /// Plattform-)Namen, der nicht zur Katalog-ASAM-Kennung passt — verweist
    /// aber per `rod` ausdrücklich auf genau die Datei, deren Kennung dem
    /// Dateinamen ohne Endung entspricht. Diese vom Gerät selbst belegte
    /// Beziehung muss den einzigen Dateinamen-Treffer am Namensfilter
    /// vorbeiführen, statt ihn fälschlich als Nicht-Treffen zu verwerfen.
    #[test]
    fn rod_dateiname_ersetzt_namensfilter_wenn_gemeldeter_name_nicht_passt() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Testkatalog", "1", "30.0.0", "DEMO_Bauteil_BOSCH.rod", "DEMO_Bauteil_BOSCH", "123456");

        // version bestätigt hier zusätzlich den Datenstand — dieser Test prüft
        // isoliert den rod-Dateiname-Beleg im Namensfilter, nicht die
        // Datenstand-Bestätigung (siehe dazu
        // `leere_version_bei_einzelnem_kandidaten_erfordert_auswahl`).
        let z = zuordnung("DEMO_PLATTFORM_BCM", "30.0.0", "DEMO_Bauteil_BOSCH.rod");
        match db.asam_katalog_kandidaten(&z).unwrap() {
            AsamErgebnis::Eindeutig(k) => assert_eq!(k.asam_kennung, "DEMO_Bauteil_BOSCH"),
            other => panic!("erwartet Eindeutig (Treffer über rod-Dateiname), war {other:?}"),
        }
    }

    /// Randfall (echte Daten): fehlt die ASAM-Version am Gerät vollständig und
    /// enthält der Katalog genau einen Treffer für den Dateinamen, bleibt der
    /// konkrete Datenstand trotzdem offen — der Resolver darf das nicht
    /// automatisch als `Eindeutig` werten, sondern muss den einzigen
    /// Kandidaten zur Auswahl anbieten. Erst eine passende Version oder eine
    /// manuelle Bestätigung (`asam_katalog_zuordnung`) darf ihn direkt
    /// anzeigen.
    #[test]
    fn leere_version_bei_einzelnem_kandidaten_erfordert_auswahl() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Testkatalog", "1", "30.0.0", "DEMO_Bauteil.rod", "DEMO_Bauteil", "123456");

        let z = zuordnung("DEMO_Bauteil", "", "DEMO_Bauteil.rod");
        match db.asam_katalog_kandidaten(&z).unwrap() {
            AsamErgebnis::Mehrdeutig(k) => assert_eq!(k.len(), 1, "einziger Kandidat, Datenstand aber unbestätigt"),
            other => panic!("erwartet Mehrdeutig (Datenstand offen), war {other:?}"),
        }
    }

    /// Die ASAM-Version des Geräts (`AsamZuordnung::version`) und der
    /// Katalog-Datenstand (`sammlung`) sind unterschiedliche Angaben und
    /// müssen nicht im selben Format vorliegen — stimmen sie nicht überein,
    /// ist der konkrete Datenstand nicht bestätigt. Das gilt auch, wenn nur
    /// ein einziger Dateiname-Treffer übrig bleibt: der Resolver darf ihn
    /// dann nicht automatisch als `Eindeutig` übernehmen, sondern muss ihn
    /// zur manuellen Auswahl anbieten.
    #[test]
    fn einzelner_treffer_ohne_bestaetigten_datenstand_erfordert_auswahl() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Testkatalog", "1", "Beta 99.9.9.9", "DEMO_Bauteil.rod", "DEMO_Bauteil", "123456");

        let z = zuordnung("DEMO_Bauteil", "012345", "DEMO_Bauteil.rod");
        match db.asam_katalog_kandidaten(&z).unwrap() {
            AsamErgebnis::Mehrdeutig(k) => assert_eq!(k.len(), 1, "einziger Kandidat, aber nicht automatisch bestätigt"),
            other => panic!("erwartet Mehrdeutig (Datenstand unbestätigt), war {other:?}"),
        }
    }

    // ------------------------------------------------- Bestätigung (Task 4)

    fn mehrdeutig(db: &Db, z: &AsamZuordnung) -> Vec<AsamKandidat> {
        match db.asam_katalog_kandidaten(z).unwrap() {
            AsamErgebnis::Mehrdeutig(k) => k,
            other => panic!("erwartet Mehrdeutig, war {other:?}"),
        }
    }

    #[test]
    fn bestaetigung_wird_bei_naechstem_abruf_verwendet() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Installer-Stand", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");
        eintrag_anlegen(&db, "Lokale Prüfung", "1", "Installation", "DEMO_Motor.rod", "DEMO_Motor", "999999");
        let z = zuordnung("DEMO_Motor", "40.0.0", "DEMO_Motor.rod");
        let kandidaten = mehrdeutig(&db, &z);
        assert_eq!(kandidaten.len(), 2);

        db.asam_katalog_bestaetigen("1K0 907 530 AA", 0x01, "DEMO_Motor.rod", &kandidaten[1]).unwrap();

        let r = db.asam_katalog_zuordnung("1K0907530AA", 0x01, &z).unwrap();
        assert_eq!(r.bestaetigung, Some(AsamPruefstand::Gueltig));
        match r.ergebnis {
            AsamErgebnis::Eindeutig(k) => assert_eq!(k, kandidaten[1]),
            other => panic!("erwartet Eindeutig (bestätigt), war {other:?}"),
        }
    }

    #[test]
    fn bestaetigung_nach_geaenderter_quelle_erkannt() {
        // Review Focus: eine Bestätigung, deren Quelle inhaltlich geändert
        // reimportiert wurde (gleicher Dateiname, andere Datensatz-ID), darf
        // NICHT blind weiterverwendet werden.
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Installer-Stand", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");
        eintrag_anlegen(&db, "Lokale Prüfung", "1", "Installation", "DEMO_Motor.rod", "DEMO_Motor", "999999");
        let z = zuordnung("DEMO_Motor", "40.0.0", "DEMO_Motor.rod");
        let kandidaten = mehrdeutig(&db, &z);
        db.asam_katalog_bestaetigen("1K0907530AA", 0x01, "DEMO_Motor.rod", &kandidaten[1]).unwrap();

        // dieselbe Quelle ("Lokale Prüfung") liefert jetzt eine andere Datensatz-ID
        // für denselben Dateinamen
        db.con.execute("UPDATE asam_katalog_eintrag SET datensatz_id = '888888' WHERE sammlung = 'Installation'", []).unwrap();

        let r = db.asam_katalog_zuordnung("1K0907530AA", 0x01, &z).unwrap();
        assert_eq!(r.bestaetigung, Some(AsamPruefstand::Geaendert));
        // weiterhin die aktuelle (rohe) Kandidatenliste, keine stille Übernahme
        match r.ergebnis {
            AsamErgebnis::Mehrdeutig(k) => assert_eq!(k.len(), 2),
            other => panic!("erwartet weiterhin Mehrdeutig, war {other:?}"),
        }
    }

    #[test]
    fn bestaetigung_nach_entfernter_quelle_erkannt() {
        let db = Db::im_speicher().unwrap();
        let q1 = eintrag_anlegen(&db, "Installer-Stand", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");
        let z = zuordnung("DEMO_Motor", "30.0.0", "DEMO_Motor.rod");
        let k = match db.asam_katalog_kandidaten(&z).unwrap() {
            AsamErgebnis::Eindeutig(k) => k,
            other => panic!("erwartet Eindeutig, war {other:?}"),
        };
        db.asam_katalog_bestaetigen("1K0907530AA", 0x01, "DEMO_Motor.rod", &k).unwrap();

        // einzige Quelle dieses Dateinamens entfernt — kein Kandidat mehr
        assert!(db.quelle_entfernen(q1).unwrap());

        let r = db.asam_katalog_zuordnung("1K0907530AA", 0x01, &z).unwrap();
        assert_eq!(r.bestaetigung, Some(AsamPruefstand::Fehlt));
        assert_eq!(r.ergebnis, AsamErgebnis::Keine, "Quelle entfernt — kein Kandidat mehr");
        // Review-Fund: `Fehlt` tritt nur bei `Keine` auf (nie bei `Eindeutig`) — der
        // Warnhinweis muss trotzdem erscheinen, sonst sieht der Nutzer nach einer
        // entfernten Katalogquelle gar nichts von der ungültig gewordenen Bestätigung.
        assert_eq!(zusatztext(&r).as_deref(), Some("⚠ Katalogeintrag seit Bestätigung entfernt"));
    }

    /// Review-Fund: lesbare/offene Abschnitte werden geparst und in den
    /// Fingerabdruck übernommen, aber nirgends angezeigt — `zusatztext()` muss
    /// sie bei `Eindeutig` nennen (nur die nicht-leeren Teile).
    #[test]
    fn zusatztext_nennt_lesbare_und_offene_abschnitte() {
        let k = AsamKandidat {
            quelle_id: 1,
            quelle: "Installer-Stand".into(),
            quelle_version: "1".into(),
            sammlung: "30.0.0".into(),
            asam_kennung: "DEMO_Motor".into(),
            datensatz_id: "123456".into(),
            vorhanden: vec!["CMP".into(), "MWB".into()],
            offen: vec!["MWB".into()],
        };
        let e = AsamZuordnungsErgebnis { ergebnis: AsamErgebnis::Eindeutig(k), bestaetigung: None };
        let t = zusatztext(&e).unwrap();
        assert!(t.contains("CMP") && t.contains("MWB"), "{t}");
        assert!(t.contains("lesbar") && t.contains("offen"), "{t}");
    }

    #[test]
    fn bestaetigung_aufheben_entfernt_sie() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Installer-Stand", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");
        eintrag_anlegen(&db, "Lokale Prüfung", "1", "Installation", "DEMO_Motor.rod", "DEMO_Motor", "999999");
        let z = zuordnung("DEMO_Motor", "40.0.0", "DEMO_Motor.rod");
        let kandidaten = mehrdeutig(&db, &z);
        db.asam_katalog_bestaetigen("1K0907530AA", 0x01, "DEMO_Motor.rod", &kandidaten[0]).unwrap();
        assert!(matches!(db.asam_katalog_zuordnung("1K0907530AA", 0x01, &z).unwrap().ergebnis, AsamErgebnis::Eindeutig(_)));

        assert!(db.asam_katalog_bestaetigung_aufheben("1K0907530AA", 0x01, "DEMO_Motor.rod").unwrap());
        assert!(!db.asam_katalog_bestaetigung_aufheben("1K0907530AA", 0x01, "DEMO_Motor.rod").unwrap(), "zweites Aufheben: keine mehr da");

        let r = db.asam_katalog_zuordnung("1K0907530AA", 0x01, &z).unwrap();
        assert_eq!(r.bestaetigung, None);
        match r.ergebnis {
            AsamErgebnis::Mehrdeutig(k) => assert_eq!(k.len(), 2),
            other => panic!("erwartet wieder das rohe Resolver-Ergebnis Mehrdeutig, war {other:?}"),
        }
    }

    // ------------------------------------------ externer Katalog (Task 8)

    /// Regressionstest: lokale und externe Kandidaten durchlaufen denselben,
    /// einzigen Filter-/Mehrdeutigkeits-Durchlauf (kein separater Resolver).
    ///
    /// Aufrufweg aus Step 4: `asam_katalog_kandidaten` sucht externe
    /// Kandidaten über den aus `z.rod` abgeleiteten `basisname` (z. B.
    /// "TTText-DRV.rod"), NICHT über `z.name` ("TTText" ist die ASAM-Kennung,
    /// kein Dateiname) — `z.rod` muss deshalb auf einen der beiden echten
    /// Basisnamen aus der Fixture zeigen.
    #[test]
    fn asam_katalog_kandidaten_mischt_lokale_und_externe_treffer_und_bleibt_mehrdeutig_bei_gleicher_kennung() {
        let db = Db::im_speicher().unwrap();

        // Lokaler Textkatalog-Eintrag für "TTText-DRV.rod" mit derselben
        // ASAM-Kennung "TTText" wie die externen Kandidaten, aber eigenem
        // Datenstand (andere Sammlung/Datensatz-ID).
        eintrag_anlegen(&db, "Lokaler Katalog", "1", "Lokale-Sammlung-X", "TTText-DRV.rod", "TTText", "999999");

        // Externer Katalog registrieren: dieselbe Fixture wie Step 1
        // (export_id 1 = "TTText-DRV" mit rod_alias, export_id 2 =
        // "TTText2-DRV" nur über den Dateinamen-Fallback erreichbar; beide mit
        // `"ASAM-Kennung":"TTText"` im jeweiligen `rod_status.belege`).
        let dir = crate::db::katalog_extern::tests::testverzeichnis("asam-katalog-extern");
        let pfad = crate::db::katalog_extern::tests::fixture_katalogkandidaten(&dir);
        db.katalog_registrieren(&pfad, "Externer Katalog").unwrap();

        // Fall 1: "TTText-DRV.rod" hat sowohl einen lokalen als auch (über den
        // rod_alias) einen externen Kandidaten mit gleicher Kennung "TTText" —
        // beide müssen in der zusammengeführten Liste landen und bleiben ohne
        // bestätigten Datenstand (leere `z.version`) Mehrdeutig.
        let z1 = zuordnung("TTText", "", "TTText-DRV.rod");
        match db.asam_katalog_kandidaten(&z1).unwrap() {
            AsamErgebnis::Mehrdeutig(k) => {
                assert_eq!(k.len(), 2, "lokaler und externer Kandidat müssen beide in der Liste landen");
                assert!(k.iter().all(|c| c.asam_kennung == "TTText"));
                assert!(k.iter().any(|c| c.quelle == "Lokaler Katalog"), "lokaler Kandidat fehlt");
                assert!(k.iter().any(|c| c.quelle == "Externer Katalog"), "externer Kandidat fehlt");
            }
            other => panic!("erwartet Mehrdeutig (lokal + extern), war {other:?}"),
        }

        // Fall 2: "TTText2-DRV.rod" hat GAR KEINEN lokalen Textkatalog-Eintrag
        // (asam_eintraege_fuer liefert hier eine leere Liste) — der Resolver
        // darf trotzdem nicht leer/"Keine" zurückfallen, weil der
        // externe Kandidat (über den Dateinamen-Fallback ohne rod_alias)
        // erst NACH der lokalen Schleife, aber VOR dem Leer-Check angehängt
        // wird (siehe Step-4-Patch). Ohne bestätigten Datenstand bleibt er
        // trotzdem Mehrdeutig (ein einzelner Kandidat ohne Versionsbestätigung
        // gilt nie automatisch als Eindeutig, siehe
        // `leere_version_bei_einzelnem_kandidaten_erfordert_auswahl`).
        let z2 = zuordnung("TTText", "", "TTText2-DRV.rod");
        match db.asam_katalog_kandidaten(&z2).unwrap() {
            AsamErgebnis::Mehrdeutig(k) => {
                assert_eq!(k.len(), 1, "kein lokaler Eintrag — nur der externe Kandidat, Datenstand aber unbestätigt");
                assert_eq!(k[0].quelle, "Externer Katalog");
                assert_eq!(k[0].asam_kennung, "TTText");
                assert_eq!(k[0].offen, vec!["TXT".to_string()]);
            }
            other => panic!("erwartet Mehrdeutig (nur extern, kein lokaler Kandidat), war {other:?}"),
        }
    }

    /// Eine verschobene/gelöschte externe Katalogdatei darf den Resolver nicht
    /// scheitern lassen — nur die lokale Auflösung muss weiterhin funktionieren.
    #[test]
    fn nicht_erreichbarer_externer_katalog_laesst_lokale_aufloesung_unberuehrt() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Lokaler Katalog", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");

        let dir = crate::db::katalog_extern::tests::testverzeichnis("asam-katalog-extern-fehlt");
        let pfad = crate::db::katalog_extern::tests::fixture_katalogkandidaten(&dir);
        db.katalog_registrieren(&pfad, "Externer Katalog").unwrap();
        std::fs::remove_file(&pfad).unwrap();

        let z = zuordnung("DEMO_Motor", "30.0.0", "DEMO_Motor.rod");
        match db.asam_katalog_kandidaten(&z).unwrap() {
            AsamErgebnis::Eindeutig(k) => assert_eq!(k.quelle, "Lokaler Katalog"),
            other => panic!("erwartet Eindeutig trotz nicht erreichbarem externen Katalog, war {other:?}"),
        }
    }

    /// Eine beschädigte, abgeschnittene oder unvollständige Katalogdatei fällt erst
    /// bei der ersten Abfrage auf (SQLite öffnet verzögert) — auch dann zählt
    /// weiter der lokale Bestand, ohne Fehler.
    #[test]
    fn defekter_externer_katalog_laesst_lokale_aufloesung_unberuehrt() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Lokaler Katalog", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");
        let dir = crate::db::katalog_extern::tests::testverzeichnis("asam-katalog-extern-defekt");
        let pfad = crate::db::katalog_extern::tests::fixture_katalogkandidaten(&dir);
        db.katalog_registrieren(&pfad, "Externer Katalog").unwrap();
        let ganz = std::fs::read(&pfad).unwrap();
        let ohne_alias = {
            let p = dir.join("ohne-alias.sqlite3");
            std::fs::write(&p, &ganz).unwrap();
            rusqlite::Connection::open(&p).unwrap().execute_batch("DROP TABLE rod_alias;").unwrap();
            std::fs::read(&p).unwrap()
        };
        let z = zuordnung("DEMO_Motor", "30.0.0", "DEMO_Motor.rod");
        for (was, inhalt) in [("keine Datenbank", vec![b'x'; 8192]), ("abgeschnitten", ganz[..ganz.len() / 3].to_vec()), ("ohne rod_alias", ohne_alias)] {
            std::fs::write(&pfad, inhalt).unwrap();
            match db.asam_katalog_kandidaten(&z) {
                Ok(AsamErgebnis::Eindeutig(k)) => assert_eq!(k.quelle, "Lokaler Katalog", "{was}"),
                other => panic!("{was}: erwartet Eindeutig aus dem lokalen Bestand, war {other:?}"),
            }
        }
    }

    #[test]
    fn verschiedene_dateinamen_desselben_geraets_unabhaengig_bestaetigt() {
        let db = Db::im_speicher().unwrap();
        eintrag_anlegen(&db, "Installer-Stand", "1", "30.0.0", "DEMO_Motor.rod", "DEMO_Motor", "123456");
        eintrag_anlegen(&db, "Lokale Prüfung", "1", "Installation", "DEMO_Motor.rod", "DEMO_Motor", "999999");
        eintrag_anlegen(&db, "Installer-Stand", "1", "30.0.0", "DEMO_Getriebe.rod", "DEMO_Getriebe", "111111");
        eintrag_anlegen(&db, "Lokale Prüfung", "1", "Installation", "DEMO_Getriebe.rod", "DEMO_Getriebe", "222222");

        let motor = zuordnung("DEMO_Motor", "40.0.0", "DEMO_Motor.rod");
        let getriebe = zuordnung("DEMO_Getriebe", "40.0.0", "DEMO_Getriebe.rod");
        let motor_kandidaten = mehrdeutig(&db, &motor);

        // nur die Motor-Datei bestätigen
        db.asam_katalog_bestaetigen("1K0907530AA", 0x01, "DEMO_Motor.rod", &motor_kandidaten[0]).unwrap();

        let r_motor = db.asam_katalog_zuordnung("1K0907530AA", 0x01, &motor).unwrap();
        assert!(matches!(r_motor.ergebnis, AsamErgebnis::Eindeutig(_)));

        // die Getriebe-Datei desselben Geräts bleibt unberührt (weiterhin mehrdeutig)
        let r_getriebe = db.asam_katalog_zuordnung("1K0907530AA", 0x01, &getriebe).unwrap();
        assert_eq!(r_getriebe.bestaetigung, None);
        match r_getriebe.ergebnis {
            AsamErgebnis::Mehrdeutig(k) => assert_eq!(k.len(), 2),
            other => panic!("erwartet weiterhin Mehrdeutig für die Getriebe-Datei, war {other:?}"),
        }
    }

    // --------------------------------------- Task 9: Abnahme gegen die echte Katalogdatei
    //
    // Läuft nur mit `VAG_WERKBANK_TESTDATEN=<Ordner>` (Ordner mit den beiden
    // echten, nicht im Repo enthaltenen Dateien) gesetzt; sonst Skip statt
    // Fehlschlag — siehe `braucht_testdaten!()` unten.

    /// Ordner mit den echten, nicht versionierten Testdateien
    /// (`testdaten-diagnosekatalog.sqlite3`, `ecu-werkbank-sicherung-diagnosequellen.zip`),
    /// oder `None`, wenn die Variable fehlt oder der Ordner nicht existiert.
    fn testdaten_ordner() -> Option<std::path::PathBuf> {
        let p = std::path::PathBuf::from(std::env::var("VAG_WERKBANK_TESTDATEN").ok()?);
        p.exists().then_some(p)
    }
    // Nimmt den Bindungsnamen als Makroparameter entgegen (statt ihn fest
    // „ordner“ zu nennen): ein in der Vorlage selbst gebundener Bezeichner
    // wäre wegen Makro-Hygiene im Aufrufer nicht sichtbar.
    macro_rules! braucht_testdaten {
        ($ordner:ident) => {
            let Some($ordner) = testdaten_ordner() else {
                eprintln!("VAG_WERKBANK_TESTDATEN nicht gesetzt oder Ordner fehlt — Test übersprungen.");
                return Ok(());
            };
        };
    }

    /// Abnahme-Beispiel aus `testdaten-zusammenhaenge.md` (im Katalog selbst als
    /// `quellendokument` abgelegt) gegen die echte, 1,3 GB große Katalogdatei:
    ///
    /// - der `export`-Datensatz „RF“ hat in `zeile` eine Zeile `abschnitt =
    ///   'FFMUX'`, `nummer = '5'`; ihr Feld 12 referenziert laut `katalogregel`
    ///   den Export „TTText-DRV“ (Kennung 98291 → „Spannung Klemme 30“), Feld 8
    ///   den Export „Unit-DRV“ (Kennung 9 → „V“) — aufgelöst über
    ///   [`katalogbezug`](crate::db::katalog_extern::katalogbezug)
    /// - der Export „TTText2-DRV“ zeigt seinen `TXT`-Abschnitt laut
    ///   `rod_status` als „Inhalt offen“ (im Gegensatz zu „TTText-DRV“, dessen
    ///   `TXT` „Klartext vorhanden“ ist)
    /// - beide Exporte teilen dieselbe `"ASAM-Kennung":"TTText"` in ihrem
    ///   jeweiligen `rod_status.belege`-JSON; der ASAM-Resolver aus Task 8
    ///   liefert für beide (einzeln angefragt) `Mehrdeutig` — nicht `Eindeutig`,
    ///   da der einzelne externe Kandidat ohne passende `version` nie
    ///   automatisch als bestätigt gilt (siehe
    ///   `leere_version_bei_einzelnem_kandidaten_erfordert_auswahl` oben).
    #[test]
    fn echte_katalogdatei_rf_ffmux_5_und_ttext_beispiele() -> anyhow::Result<()> {
        braucht_testdaten!(ordner);
        let pfad = ordner.join("testdaten-diagnosekatalog.sqlite3");

        use crate::db::katalog_extern::{export_details, export_seite, katalogbezug, offene_abschnitte, seite_der_zeile, suche, KatalogFilter};

        // RF/FFMUX/5 über `suche()` (Datei- und Abschnittsfilter) finden, dann über
        // `export_details()` den Export bestätigen.
        let filter = KatalogFilter { datei: "RF.csv".into(), abschnitt: "FFMUX".into(), ..Default::default() };
        let treffer = suche(&pfad, &filter, 0, 10)?;
        let zeile_5 = treffer.iter().find(|z| z.nummer == "5").expect("RF/FFMUX/5 nicht in der echten Katalogdatei gefunden");
        let export = export_details(&pfad, zeile_5.export_id)?;
        assert_eq!(export.export.3, "RF", "export.name");

        // Auflösung über die Funktion, die auch die Detailansicht verwendet.
        let bezug = katalogbezug(&pfad, zeile_5.export_id, "FFMUX", "5")?;
        let feld = |n: i64| bezug.iter().find(|t| t.feld == n).map(|t| (t.ziel.as_str(), t.klartext.as_str(), t.trefferquote));
        assert_eq!(feld(12), Some(("TTText-DRV", "Spannung Klemme 30", (20813, 20813))), "{bezug:?}");
        assert_eq!(feld(8).map(|f| (f.0, f.1)), Some(("Unit-DRV", "V")), "{bezug:?}");
        assert_eq!(bezug.len(), 2, "{bezug:?}");

        // gleicher Bezug in der Detailansicht, auf der Seite der Zeile
        let nr = seite_der_zeile(&pfad, zeile_5.export_id, zeile_5.id, 200)?;
        let seite = export_seite(&pfad, zeile_5.export_id, nr, 200)?;
        assert_eq!(seite.iter().find(|z| z.zeile.id == zeile_5.id).map(|z| &z.bezuege), Some(&bezug));

        // dieselben Klartexte wie die View des Katalogs, für alle FFMUX-Zeilen dieser Seite
        let con = rusqlite::Connection::open_with_flags(&pfad, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut st = con.prepare("SELECT feld, ziel, katalogtext FROM katalogbezug WHERE quelle = 'RF' AND abschnitt = 'FFMUX' AND nummer = ?1 ORDER BY feld")?;
        for z in seite.iter().filter(|z| z.zeile.abschnitt == "FFMUX").take(20) {
            let view: Vec<(i64, String, String)> = st.query_map([&z.zeile.nummer], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            let eigene: Vec<(i64, String, String)> = z.bezuege.iter().map(|b| (b.feld, b.ziel.clone(), b.klartext.clone())).collect();
            assert_eq!(eigene, view, "FFMUX/{}", z.zeile.nummer);
        }

        // Status „Inhalt offen“ nennt die betroffenen Exporte
        let offen = offene_abschnitte(&pfad, &KatalogFilter { datei: "TTText2-DRV.csv".into(), ..Default::default() }, 0, 10)?;
        assert!(offen.iter().any(|o| o.name == "TTText2-DRV" && o.abschnitt == "TXT"), "{offen:?}");

        // Teilenummer mit Bindestrichen: wörtlich gesucht, mit Treffern
        let teil = suche(&pfad, &KatalogFilter { freitext: "04E-906".into(), ..Default::default() }, 0, 5)?;
        assert!(!teil.is_empty() && teil.iter().all(|z| z.rohtext.contains("04E")), "{teil:?}");

        // TTText2-DRV: TXT-Abschnitt "Inhalt offen"
        let ttext2 = suche(&pfad, &KatalogFilter { datei: "TTText2-DRV.csv".into(), ..Default::default() }, 0, 1)?;
        let ttext2_export_id = ttext2.first().expect("TTText2-DRV.csv nicht gefunden").export_id;
        let d2 = export_details(&pfad, ttext2_export_id)?;
        assert!(d2.status.contains(&("TXT".to_string(), "Inhalt offen".to_string())), "{:?}", d2.status);

        // ASAM-Resolver: TTText-DRV und TTText2-DRV bleiben beide Mehrdeutig
        // (gleiche ASAM-Kennung "TTText", kein lokaler Textkatalog-Eintrag, keine
        // passende `version` — ein einzelner Kandidat gilt dann nie als Eindeutig).
        let db = crate::db::Db::im_speicher()?;
        db.katalog_registrieren(&pfad, "Testdaten-Diagnosekatalog")?;
        for rod in ["TTText-DRV.rod", "TTText2-DRV.rod"] {
            let z = crate::db::diagnosedaten::AsamZuordnung { name: "TTText".into(), version: String::new(), rod: rod.into() };
            match db.asam_katalog_kandidaten(&z)? {
                AsamErgebnis::Mehrdeutig(k) => assert_eq!(k.len(), 1, "{rod}: einziger externer Kandidat ohne bestätigten Datenstand"),
                other => panic!("erwartet Mehrdeutig für {rod}, war {other:?}"),
            }
        }

        Ok(())
    }

    /// Addendum (2027-01-02): die drei im Design freigegebenen, aber zunächst
    /// nicht umgesetzten Punkte, real gegen die echte Katalogdatei geprüft.
    #[test]
    fn echte_katalogdatei_quelltext_uds_beleg_und_numerische_kennung() -> anyhow::Result<()> {
        braucht_testdaten!(ordner);
        let pfad = ordner.join("testdaten-diagnosekatalog.sqlite3");

        use crate::db::katalog_extern::{gruppiert_nach_kontext, original_txt_lesen, quellendokument_lesen, quellendokumente, uds_belege_fuer_did};

        // Item 1: Referenzdokumente (`quellendokument`) — real geprüft: Klartext,
        // kein gzip, siehe Moduldoku von `quellendokument_lesen`.
        let dokumente = quellendokumente(&pfad)?;
        assert!(dokumente.iter().any(|(name, _)| name == "testdaten-zusammenhaenge.md"), "{dokumente:?}");
        let text = quellendokument_lesen(&pfad, "testdaten-zusammenhaenge.md")?;
        assert!(text.contains("98291"), "{text}");

        // Item 1: Originaltext (`original_txt.gzip_bytes`) — real geprüft: echtes
        // gzip, über die 10 Header-Bytes hinweg entpackt.
        let roh = original_txt_lesen(&pfad, "---08.txt")?;
        assert_eq!(roh, "REDIRECT,FAULTY-MODULE.CLB,----???-???-???        \r\nV,16A0\r\n");

        // Item 2: `uds_beleg` zu DID 0286 — 6 Zeilen, davon zwei mit demselben
        // Kontext „ODIS-Fehlerumgebungsdaten, 1 Byte" (unterschiedliche Nutzdaten/
        // Werte) — müssen als zwei eigene Einträge INNERHALB derselben Gruppe
        // erhalten bleiben, nicht zu einem zusammengefasst.
        let belege = uds_belege_fuer_did(&pfad, "0286")?;
        assert_eq!(belege.len(), 6, "{belege:?}");
        let gruppiert = gruppiert_nach_kontext(belege);
        assert_eq!(gruppiert.len(), 5, "{gruppiert:?}");
        let odis_1_byte = &gruppiert.iter().find(|(k, _)| k == "ODIS-Fehlerumgebungsdaten, 1 Byte").expect("Kontext fehlt").1;
        assert_eq!(odis_1_byte.len(), 2, "beide Belege mit diesem Kontext müssen erhalten bleiben: {odis_1_byte:?}");
        assert_eq!(odis_1_byte.iter().map(|b| b.nutzdaten.as_str()).collect::<Vec<_>>(), vec!["8E", "91"]);

        // Item 2 zusätzlich: numerischer DID-Abgleich (führende Null egal) liefert dieselben Zeilen.
        assert_eq!(uds_belege_fuer_did(&pfad, "286")?.len(), 6);

        Ok(())
    }
}
