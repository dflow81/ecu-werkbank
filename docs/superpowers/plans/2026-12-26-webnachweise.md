# Webnachweise Implementation Plan

> **Ausführung:** Inline durch mich selbst (TDD je Task, Commit je Task), kein Subagent-Dispatch — Umfang und Architektur stehen bereits fest, die Aufgabe hat einen klaren Fahrzeugkontext und keine Mehrdeutigkeit, die einen Reviewer pro Task rechtfertigt.

**Ziel:** 35.110 Web-Diagnosebelege (`logs/uds-ev-webnachweise-ecuwerkbank.toml`, Schlüssel `Web/<Tabelle>.tsv/<Zeile>`) durchsuchbar machen und — wo die Variante belegt oder bestätigt ist — als „Diagnosenachweise“ beim passenden Steuergerät, Fehlercode, Messwert-/Anpassungsreferenz zeigen.

**Architektur:** Neues Modul `src/db/web_beleg.rs`, das das Muster von `src/db/asam_katalog.rs` 1:1 wiederverwendet (Status-Enums `Keine/Eindeutig/Mehrdeutig`, Bestätigung mit Fingerabdruck, erneute Prüfung nach Reimport/Entfernen). Vollimport bleibt unverändert (jeder `[rod_textkatalog]`-Eintrag landet wie bisher in `text_catalog`); die strukturierte Zusatztabelle ist rein additiv.

**Spec:** Nutzerauftrag „Webnachweise in ECUWerkbank nutzen“ (dieses Gesprächs) + Datengrundlage in `logs/uds-ev-ergaenzung.zip` (`Nachweise/*.tsv`, `Liesmich.md`, `Weihnachtsergaenzung.md`).

## Global Constraints

- Katalogquellen bleiben immer `local_only` (keine Ableitung, kein Export, keine Schnittstelle) — wie bestehender Textkatalog.
- Bestätigte Messwertdefinitionen, Fehlertexte, Service-/Diagnosefunktionen behalten Vorrang vor einem Web-Beleg.
- Schlüssel `Web/<Tabelle>.tsv/<Zeile>` nur lesen, nicht neu nummerieren — die Datei ist extern erzeugt.
- Werte können `" | "` als Teil eines Feldinhalts enthalten (z. B. mehrere Quell-URLs) — Aufsplitten nur an Grenzen, an denen unmittelbar ein bekanntes Label mit `": "` folgt.
- Keine automatische Zuordnung bei leerer/widersprüchlicher Variantenangabe — immer sichtbar machen, nie raten.

## Review Focus

- Wert mit mehrfachem `" | "` innerhalb eines Feldes (OBDb-Quellenliste) darf nicht an der falschen Stelle aufgetrennt werden.
- Zwei Belegzeilen mit derselben Teilenummer, aber unterschiedlicher ROD-Datei (echter Daten-Fall `5Q0614517GT`) müssen als Mehrdeutig/widersprüchlich sichtbar bleiben, nicht automatisch zusammengeführt.
- Gleiche ASAM-Version, unterschiedliche ROD-Datei (T-Roc VW26/VW27) darf nicht fälschlich zusammengeführt werden.
- Ein Katalogeintrag ohne erkennbares Label-Muster darf den Gesamtimport nicht abbrechen (nur strukturierte Zuordnung überspringen, Volltext bleibt).
- Reimport derselben Quelle darf keine Duplikate erzeugen und muss eine gespeicherte Bestätigung erneut prüfen (gültig/geändert/fehlt), wie bei `asam_katalog_beleg`.

---

## Task 1: Parser `web_beleg.rs`

**Dateien:**
- Neu: `src/db/web_beleg.rs`
- Modify: `src/db/mod.rs` (Modul einhängen)

**Interfaces (Produziert):**
```rust
pub struct WebBeleg {
    pub tabelle: String,
    pub zeile: u32,
    pub kategorie: String,       // führendes Segment vor dem ersten " | "
    pub adresse: String,         // "" wenn Tabelle keine Spalte hat
    pub teilenummer: String,
    pub asam_kennung: String,
    pub asam_version: String,
    pub rod: String,             // Dateiname wie im Beleg (mit oder ohne Pfad)
    pub belegart: String,
    pub vag_fehlernummer: String,
    pub dtc: String,
    pub felder: Vec<(String, String)>, // ALLE Label/Wert-Paare, Originalreihenfolge — für Anzeige
}

pub(crate) fn web_beleg_parsen(schluessel: &str, wert: &str) -> Option<WebBeleg>;
```

- [ ] **Schritt 1: Feste Label-Liste anlegen**

`const LABELS: &[&str]` mit allen in der echten TOML vorkommenden Feldnamen (per `grep`/Python-Auszug bereits ermittelt — siehe Gesprächskontext): u. a. `Adresse, SW-Teilenummer, ASAM-Kennung, ASAM-Version, ROD im Webbeleg, Belegart, VAG-Fehlernummer, DTC, Fehlerart hex, Beobachtung, Quelle, Quellenart, Kennung, UDS-DID, Feld, Beobachteter Wert, Einheit, Länge (Byte), Ziel-Fahrzeug, Ziel-SW-Teilenummer, Ziel-ASAM, Diagnoseadresse, DID, VCDS-Kennung, Bezeichnung, Format oder Faktor, Belegstand, Begründung, Ergänzende Quelle, Fahrzeugmodell, CLB, VCDS-Datenstand, Reihenfolge, Basiskennung, Unterkennung, Loghinweise der Quelle, Quelle am Commit, Lizenz, Signalprofil, UDS-Dienst, DID hex, CAN-Anfrage, CAN-Antwortfilter, OBDb-Signal-ID, Beschreibung, Format (JSON), Filter (JSON), Debugfilter (JSON), Debug, Testeradresse hex laut Quelle, Diagnoseebene laut Quelle, Modell, Modelljahr, CAN-TX, CAN-RX, Signal-ID, Positive Antwortbeispiele, Antwortdatenlängen, Erster Sollwert aus Testdatei, Antwortquelle, Definitionsquellen, Antwortdaten in Byte, Belegte Bezeichnung, Signal-ID der Referenz, Bezeichnung der Referenz, Einheit der Referenz, Format der Referenz (JSON), Modelljahre der Referenz, Antwortquellen, Status, Lizenz der Referenz, Status im Scan, Signal im Scan, Zeile im Scan`.

- [ ] **Schritt 2: Grenzen-Scanner**

`fn felder_parsen(rest: &str) -> Vec<(&str, &str)>`: Erstes Feld beginnt bei Index 0 (muss `"<Label>: "` sein, sonst Rückgabe mit einem Pseudo-Feld `("", rest)` statt Absturz). Danach: über `rest.match_indices(" | ")` iterieren, eine Fundstelle ist nur dann eine Feldgrenze, wenn der Text unmittelbar danach `"<Label>: "` für ein `label` aus `LABELS` ist (exakter Vergleich `starts_with(&format!("{label}: "))`, keine Mehrdeutigkeit nötig, da `": "` ein harter Trenner ist und kein Label Präfix eines anderen Labels bis zum Doppelpunkt ist). Alles dazwischen gehört zum vorherigen Feld.

- [ ] **Schritt 3: Tests (vor der Implementierung schreiben, RED zuerst)**

```rust
#[test]
fn erhaelt_mehrere_quellen_mit_pipe_im_selben_feld() {
    let wert = "OBDb-Antwortbeispiele | Modell: Audi-A1 | Antwortquellen: https://a/1 | https://a/2 | Lizenz: CC BY-SA 4.0";
    let b = web_beleg_parsen("Web/obdb-uds-antwortbelege.tsv/000001", wert).unwrap();
    let antwortquellen = b.felder.iter().find(|(l, _)| l == "Antwortquellen").unwrap();
    assert_eq!(antwortquellen.1, "https://a/1 | https://a/2");
}

#[test]
fn troc_vw26_und_vw27_bleiben_getrennt() {
    let a = web_beleg_parsen("Web/x.tsv/1", "T-Roc-Kanalexporte | Adresse: 09 | SW-Teilenummer: 5Q0937084EB | ASAM-Kennung: EV_BCMMQB | ASAM-Version: 022001 | ROD im Webbeleg: EV_BCMBOSCH_022_VW27.rod | Belegart: VCDS ADPMAP | Kennung: X | Quelle: y").unwrap();
    let b = web_beleg_parsen("Web/x.tsv/2", "T-Roc-Kanalexporte | Adresse: 09 | SW-Teilenummer: 5Q0937084EA | ASAM-Kennung: EV_BCMMQB | ASAM-Version: 022001 | ROD im Webbeleg: EV_BCMBOSCH_022_VW26.rod | Belegart: VCDS ADPMAP | Kennung: Y | Quelle: y").unwrap();
    assert_ne!(a.rod, b.rod);
}

#[test]
fn ignoriert_schluessel_ohne_web_praefix() { assert_eq!(web_beleg_parsen("ASAM/30.0.0/x.rod", "irgendwas"), None); }

#[test]
fn ignoriert_normale_kennung() { assert_eq!(web_beleg_parsen("000003", "100m,7,02562"), None); }

#[test]
fn ueberspringt_leeres_tabellen_oder_zeilensegment() {
    assert_eq!(web_beleg_parsen("Web//000001", "x | y: z"), None);
    assert_eq!(web_beleg_parsen("Web/tab.tsv/", "x | y: z"), None);
    assert_eq!(web_beleg_parsen("Web/tab.tsv/abc", "x | y: z"), None); // keine Zahl
}

#[test]
fn unerkanntes_format_liefert_pseudo_feld_statt_absturz() {
    let b = web_beleg_parsen("Web/tab.tsv/1", "nur ein Text ohne Label").unwrap();
    assert_eq!(b.kategorie, "nur ein Text ohne Label");
    assert!(b.felder.is_empty());
}
```

- [ ] **Schritt 4: Implementieren**, Tests grün, `cargo clippy` sauber.
- [ ] **Schritt 5: Commit** `git commit -m "Parser für Web-Diagnosenachweise (Web/<Tabelle>/<Zeile>)"`

---

## Task 2: Schema + Import

**Dateien:**
- Neu: `src/db/schema_014.sql`
- Modify: `src/db/mod.rs` (`MIGRATIONEN`, Backfill wie `asam_katalog_aus_textkatalog_nachtragen`)
- Modify: `src/db/textkatalog.rs` (zweiter strukturierter Einhängepunkt neben dem ASAM-Zweig)

**Interfaces (Konsumiert):** `web_beleg::web_beleg_parsen` aus Task 1.
**Interfaces (Produziert):** Tabelle `web_beleg_eintrag(id, source_id, tabelle, zeile, kategorie, adresse, teilenummer, asam_kennung, asam_version, rod, belegart, vag_fehlernummer, dtc, felder_json)`; `ImportErgebnis.katalog_web_uebersprungen: usize` (neues Feld, Default 0).

- [ ] **Schritt 1: Schema**

`schema_014.sql`, Tabelle wie oben (Index auf `(teilenummer)` und auf `(rod)`), `felder_json` als TEXT (JSON-Array von `[Label, Wert]`, über `serde_json`).

- [ ] **Schritt 2: Test schreiben (RED)** in `textkatalog.rs`: eigenes Beispiel-TOML mit 2 `Web/…`-Zeilen (eine davon mit `" | "` in einem Feld), Import, danach `SELECT COUNT(*) FROM web_beleg_eintrag` und ein gezielter Feldabgleich; zusätzlich ein Reimport-Test (keine Duplikate) und ein Test, dass eine unparsebare `Web/…`-Zeile `katalog_web_uebersprungen` erhöht statt den Import abzubrechen.
- [ ] **Schritt 3: Verify RED**, dann in `textkatalog_importieren` einen zweiten Zweig neben dem bestehenden ASAM-`match` ergänzen: `if let Some(w) = web_beleg::web_beleg_parsen(kennung, text) { insert... } else if kennung.starts_with("Web/") { katalog_web_uebersprungen += 1; }`.
- [ ] **Schritt 4: Backfill-Migration** (Review-Fund-Muster wie `asam_katalog_aus_textkatalog_nachtragen`): beim Durchlaufen von Migration 14 vorhandene `text_catalog`-Zeilen mit `ident LIKE 'Web/%'` rückwirkend strukturiert nachtragen.
- [ ] **Schritt 5: Test mit echter Datei** (nicht `#[ignore]`, aber mit Pfadprüfung, die den Test überspringt, falls die Datei lokal fehlt — Muster wie bestehende „echte Datei“-Tests im Projekt, falls vorhanden; sonst einfacher Integrationstest gegen `logs/uds-ev-webnachweise-ecuwerkbank.toml` in einer Testdatenbank): Import, `35110` Volltext-Treffer über `katalog_anzahl`, `katalog_suchen("Audi-A1", Suchfeld::Alles, 10).1 > 0`, `katalog_suchen("audi-A1", …)` findet OBDb-Zeilen, Reimport liefert dieselbe Gesamtzahl.
- [ ] **Schritt 6: Commit** `git commit -m "Web-Diagnosenachweise strukturiert importieren"`

---

## Task 3: Resolver

**Dateien:** Modify `src/db/web_beleg.rs`

**Interfaces (Konsumiert):** `super::diagnosedaten::AsamZuordnung`, `super::teile::norm`, `super::asam_katalog::AsamPruefstand` (wiederverwendet, gleiche Statuswerte).
**Interfaces (Produziert):**
```rust
pub struct WebVariante { pub rod: String, pub asam_kennung: String, pub asam_version: String, pub teilenummer: String, pub belege: usize }
pub enum WebErgebnis { Keine, Eindeutig(WebVariante), Mehrdeutig(Vec<WebVariante>) }
pub struct WebZuordnungsErgebnis { pub ergebnis: WebErgebnis, pub bestaetigung: Option<AsamPruefstand> }

impl Db {
    pub fn web_varianten(&self, teilenummer: &str) -> Result<Vec<WebVariante>>;
    pub fn web_zuordnung(&self, teilenummer: &str, adresse: u16, z: &AsamZuordnung) -> Result<WebZuordnungsErgebnis>;
    pub fn web_bestaetigen(&self, teilenummer: &str, adresse: u16, v: &WebVariante) -> Result<()>;
    pub fn web_bestaetigung_aufheben(&self, teilenummer: &str, adresse: u16) -> Result<bool>;
    pub fn web_belege(&self, teilenummer: &str, variante: &WebVariante) -> Result<Vec<WebBeleg>>;
}
```

- [ ] **Schritt 1: Schema-Ergänzung** `schema_015.sql`: `web_beleg_beleg(id, part_number, diagnostic_address, fingerprint, created_at, UNIQUE(part_number, diagnostic_address))` — Grundlage für manuelle Bestätigung (Schlüssel ist Teilenummer+Adresse, **nicht** Dateiname wie bei `asam_katalog_beleg`, weil die Gruppierung hier über die Teilenummer läuft, nicht über eine einzelne ROD-Datei).
- [ ] **Schritt 2: Tests zuerst (RED)**, mirror der bestehenden `asam_katalog.rs`-Testfälle, u. a.:
  - `eindeutige_variante_nach_teilenummer` (genau eine (rod, asam_kennung, asam_version)-Kombination für die Teilenummer)
  - `widerspruechliche_variante_bleibt_mehrdeutig` — **echter Datenfall**: `5Q0614517GT` hat zwei ROD-Varianten (`EV_Brake1UDSContiMK100OMG_060_VW48.rod` und `EV_Brake1UDSContiMK100OMG_060.rod`) → `Mehrdeutig`, keine automatische Wahl.
  - `bereits_bekannte_asam_zuordnung_entscheidet_direkt` — wenn `AsamZuordnung` bereits `rod`/`name`/`version` passend zu einer der Varianten liefert, direkt `Eindeutig` ohne manuelle Bestätigung.
  - `bestaetigung_wird_wiederverwendet`, `bestaetigung_nach_geaendertem_bestand_erkannt` (Fingerabdruck ändert sich, wenn sich die Belegzahl/Variante ändert), `bestaetigung_nach_entfernter_quelle_erkannt`.
  - `web_belege_liefert_alle_belegarten_der_bestaetigten_variante` (Steuergerätezuordnung + Fehlerbeobachtung + VCDS ADPMAP gemischt für dieselbe Variante).
- [ ] **Schritt 3: Implementieren** (Fingerabdruck über `sha256` wie `asam_fingerabdruck`, aber aus `(rod, asam_kennung, asam_version, belege.len())` gebildet), Tests grün.
- [ ] **Schritt 4: Commit** `git commit -m "Resolver für Web-Diagnosenachweise (Status wie ASAM-Katalog)"`

---

## Task 4: GUI — Diagnosenachweise

**Dateien:** Modify `src/bin/gui/geraet.rs`, Modify `lang/en.toml`

**Interfaces (Konsumiert):** `Db::web_zuordnung/web_bestaetigen/web_bestaetigung_aufheben/web_belege` aus Task 3.

- [ ] **Schritt 1:** In `ui_modul_identifikation` (nach der bestehenden ASAM-Zusatzzeile/analog zu deren Aufrufstelle in `anzeigenamen.rs`) einen neuen Abschnitt `"Diagnosenachweise"` einfügen: pro `WebBeleg` eine `CollapsingHeader`-Zeile mit `Belegart` + wichtigster Kurzinfo, aufgeklappt die vollständigen `felder` als Tabelle. Bei `WebErgebnis::Mehrdeutig` eine Kandidatenliste mit „Diese Variante bestätigen“-Button (UI-Muster 1:1 von der bestehenden ASAM-Kandidatenliste in `datenbank_tab.rs` übernehmen). Leerer Zustand: `ui.weak(tr!("Keine Diagnosenachweise für dieses Steuergerät."))`.
- [ ] **Schritt 2:** In `ui_modul_fehler`: nach jeder `dtc_row`-Zeile, falls zur bestätigten Variante eine `Belegart == "Fehlerbeobachtung"`-Zeile mit passendem `vag_fehlernummer`/`dtc` existiert, eine eingeklappte `CollapsingHeader` „Webbeleg“ mit der Beobachtung + Quelle anzeigen (mehrere interne Nummern zum selben SAE-Code bleiben einzeln sichtbar, kein Zusammenfassen).
- [ ] **Schritt 3:** Übersetzungstexte in `lang/en.toml` ergänzen (neue `tr!`-Strings).
- [ ] **Schritt 4: Manuelle Prüfung im Demo-Modus** (`VAG_TRANSPORT=demo`), Screenshot/Beschreibung des Ergebnisses (kein automatisierter Test nötig, UI-Smoke reicht; bestehende GUI-Tests dürfen nicht brechen).
- [ ] **Schritt 5: Commit** `git commit -m "GUI: Diagnosenachweise bei Steuergerät und Fehlercode anzeigen"`

---

## Task 5: Datenabdeckung

**Dateien:** Modify `src/db/datenabdeckung.rs`

**Interfaces (Konsumiert):** `Db::web_zuordnung` aus Task 3.

- [ ] **Schritt 1: Test (RED)** mirror `datenabdeckung_zeigt_asam_katalog_zuordnung`: neues Feld `web_belege: Vec<WebZuordnungsErgebnis>` an der Datenabdeckungs-Struktur, gefüllt parallel zu `asam_katalog`.
- [ ] **Schritt 2:** Implementieren, Anzeige-Zusatztext analog `zusatztext()` (neue Funktion `web_zusatztext` in `web_beleg.rs`, gleiche Fallunterscheidung Keine/Eindeutig/Mehrdeutig).
- [ ] **Schritt 3: Commit** `git commit -m "Datenabdeckung zeigt Web-Diagnosenachweise"`

---

## Task 6: Abnahme

Kein neuer Produktionscode; Verifikation gegen die echte Datei und die Abnahmekriterien aus dem Auftrag.

- [ ] 35.110 Einträge importiert und durchsuchbar (Volltext, inkl. CLI `db katalog`).
- [ ] OBDb-Quell-URL-Listen bleiben als ein Feld erhalten (Stichprobe `obdb-uds-antwortbelege.tsv`).
- [ ] T-Roc VW26/VW27 bleiben getrennt (24 ADPMAP / 118 ADPHEX, je eigene ROD-Datei).
- [ ] `5Q0614517GT`: zwei Varianten bleiben als Mehrdeutig sichtbar, keine stille Zusammenführung.
- [ ] Bremskraftverstärker-Fall `P0562 00`: mehrere interne Nummern einzeln sichtbar.
- [ ] OBDb-Treffer und Passat-Zeile zeigen erkennbar, wofür sie gelten (inkl. „ASAM-Version nicht bestätigt“ bei Passat).
- [ ] WIV-Vergleich ohne bestätigte Umrechnung erscheint nur als Herkunftshinweis, keine Übernahme als Sollwert.
- [ ] Bestätigte Messwertdefinition/Fehlertext/Diagnosefunktion wird durch einen konkurrierenden Webbeleg nicht überschrieben (Regressionstest).
- [ ] `cargo build`, `cargo clippy --all-targets`, volle Testsuite grün.
- [ ] GUI + CLI im Demo-Modus kurz von Hand geprüft (Gerätewechsel eingeschlossen).
- [ ] Abschlussbericht: Ausgangscommit, Änderungen, Testergebnisse, welche Belegarten im Fenster sichtbar sind.
