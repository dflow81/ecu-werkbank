# Diagnosedaten-Zuordnung (Schritt A) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Für ein Steuergerät mit vorhandener `DiagnoseReferenz.asam`-Information (Live-Diagnose
oder Datenpaket) automatisch den passenden importierten Textkatalog-Eintrag anzeigen (Quelle,
Sammlung, Datensatz-ID, vorhandene/offene Abschnitte) — bei Mehrdeutigkeit eine Kandidatenliste
mit manueller Bestätigung, die beim Reimport erneut geprüft wird.

**Architecture:** Beim Import eines Textkatalogs werden `ASAM/<Sammlung>/<Dateiname>`-Schlüssel
aus `[rod_textkatalog]` (die heute nur als normale Kennung→Text-Zeile landen) zusätzlich in eine
neue, strukturierte Tabelle geparst. Ein Resolver findet zu einem `.rod`-Dateinamen alle
Kandidaten, grenzt mit ASAM-Kennung/Sammlung ein und entscheidet eindeutig/mehrdeutig. Eine
Bestätigungstabelle (Vorbild `label_beleg`/`labelwahl.rs`) speichert die manuelle Wahl pro
Teilenummer+Adresse+Dateiname mit Inhalts-Fingerabdruck, erneut geprüft bei jedem Abruf. Anzeige
in `swinfo.rs` (Textzeile, GUI+CLI gemeinsam) und in der GUI-Datenbank-Ansicht
(`datenbank_tab.rs`, neben der bestehenden Rohlabel-Zuordnung).

**Tech Stack:** Rust, rusqlite (SQLite-Migration `schema_012.sql`), kein neues Crate.

**Spec:** docs/superpowers/specs/2026-12-15-diagnosedaten-zuordnung-design.md

## Global Constraints

- Scan-Report-Import (`scanprotokoll.rs`/`report.rs`) wird **nicht** angefasst — nur
  Live-Diagnose/Datenpaket (`DiagnoseReferenz.asam`).
- Der Textkatalog bleibt eine reine Referenzquelle: aktive Fehlertexte, Messwertnamen,
  Anpassungskanäle kommen weiterhin aus ihren bisherigen Quellen (`teile.rs`/`anzeigenamen`).
  Nur ein zusätzlicher Anzeige-Link entsteht.
- Kein neues TOML-Tabellenformat für den Import — die Angaben kommen ausschließlich aus dem
  bereits vorhandenen `[rod_textkatalog]`.
- Kennungen/IDs als Text behandeln, führende Nullen erhalten (Datensatz-ID).
- Deutsche Bezeichner/Kommentare; `anyhow::Result`; `tr!`/`trn!` für neue nutzersichtbare Texte;
  `lang/en.toml` am Ende synchron halten.
- Tests: eigene Datenbank (`VAG_DATA_DIR`/`XDG_*` nach `CONTRIBUTING.md`), nur erfundene Werte —
  nie reale ASAM-Kennungen, Teilenummern oder Dateinamen aus echten Katalogen.
- Kein Wort für das alte Fremdprogramm irgendwo (neutral formulieren).
- Reimport derselben Quelle (gleicher `[quelle] name`) ersetzt die alte Quelle vollständig
  (bestehende `quelle_fuer_import`-Logik) — keine Duplikate in der neuen Tabelle.

## Review Focus

- Ein `ASAM/`-Schlüssel, dessen Wert nicht ins erwartete Pipe-/Mittelpunkt-Format passt
  (z. B. fehlendes „Datensatz-ID“-Feld, zusätzliches unbekanntes Feld, leere Abschnittsliste):
  der Parser überspringt die Zeile (kein Absturz, kein Teilimport), die normale
  Kennung→Text-Zeile für die Volltextsuche entsteht trotzdem.
- Zwei Kandidaten mit demselben Dateinamen, aber unterschiedlicher Sammlung/Datensatz-ID
  (genau der vom Nutzer beschriebene Fall: Installer-Stand vs. lokale Installationsprüfung) —
  muss als mehrdeutig erkannt werden, nicht als zwei unabhängige Treffer oder zufällig der erste.
- Fehlende Identitätsfelder: ein Gerät mit `AsamZuordnung{name: "", version: "", rod: "..."}`
  (ASAM-Kennung leer) — Abgleich fällt auf reinen Dateinamen-Vergleich zurück, keine
  falsch-positive Eindeutigkeit durch einen leeren String, der zufällig zu allem „passt“.
- Eine bestätigte Zuordnung, deren Quelle neu importiert wurde und sich dabei inhaltlich
  geändert hat (gleicher Dateiname, andere Datensatz-ID/Abschnitte) — muss beim nächsten Abruf
  als `Geaendert` erkannt werden, nicht stillschweigend weiterverwendet.
- GUI und CLI müssen für dieselbe Teilenummer/Adresse dasselbe Resolver-Ergebnis zeigen (beide
  rufen dieselbe `Db`-Funktion auf, keine eigene Logik an einer der beiden Stellen).

---

### Task 1: Parser für ASAM-Einträge

**Files:**
- Create: `src/db/asam_katalog.rs`
- Modify: `src/db/mod.rs` (Modul einhängen: `pub mod asam_katalog;` o. ä. — wie die anderen
  `db`-Untermodule eingehängt sind, siehe `pub mod textkatalog;`/`pub mod labelwahl;`)

**Interfaces:**
- Produces: `pub struct AsamEintrag { pub sammlung: String, pub dateiname: String,
  pub asam_kennung: String, pub datensatz_id: String, pub vorhanden: Vec<String>,
  pub offen: Vec<String> }` und `pub(crate) fn asam_eintrag_parsen(schluessel: &str, wert: &str)
  -> Option<AsamEintrag>` — für Task 2.

- [ ] **Step 1: Failing tests** in `src/db/asam_katalog.rs`:
  - `parst_vollstaendig_lesbaren_eintrag`: Schlüssel
    `"ASAM/30.0.0/DEMO_Motor.rod"`, Wert
    `"DEMO_Motor.rod · 30.0.0 · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 123456 | Lesbare Abschnitte CMP, MWB"`.
    Erwartet: `Some(AsamEintrag { sammlung: "30.0.0", dateiname: "DEMO_Motor.rod",
    asam_kennung: "DEMO_Motor", datensatz_id: "123456", vorhanden: vec!["CMP","MWB"],
    offen: vec![] })`.
  - `parst_teilweise_lesbaren_eintrag_mit_offenen_abschnitten`: Schlüssel
    `"ASAM/Installation/DEMO_Motor.rod"`, Wert
    `"DEMO_Motor.rod · Installation · Teilweise lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 87654321 | Lesbare Abschnitte CMP | Offene Abschnitte MWB"`.
    Erwartet `vorhanden: vec!["CMP"], offen: vec!["MWB"]`, `datensatz_id: "87654321"`
    (führende Ziffer bleibt, falls vorhanden — mit einer zweiten Variante desselben Tests mit
    führender Null in der Datensatz-ID prüfen, dass sie erhalten bleibt, z. B. `"0087654321"`).
  - `ignoriert_rod_schluessel`: Schlüssel `"ROD/30.0.0/DEMO_Motor.rod/MWB/000002"` (Abschnittstext,
    kein Dateieintrag) → `None`.
  - `ignoriert_normale_kennung`: Schlüssel `"000003"` → `None`.
  - `ueberspringt_eintrag_mit_unerwartetem_format` (Review Focus 1): Schlüssel mit `ASAM/`-Präfix,
    aber Wert ohne das erwartete `" · "`/`" | "`-Muster (z. B. nur `"irgendein Text"`) → `None`,
    kein Panic.
  - `ueberspringt_eintrag_ohne_datensatz_id`: `ASAM/`-Schlüssel, Wert ohne `"Datensatz-ID "`-Teil
    → `None` (Datensatz-ID ist Pflicht für eine belastbare Zuordnung).
- [ ] **Step 2–4:** RED, implementieren (Aufteilung: Schlüssel an `/` in genau 3 Teile; erster
  Teil muss `"ASAM"` sein (Groß-/Kleinschreibung exakt); Wert am ersten `" | "` in Kopf und
  Rest teilen; Kopf an `" · "` in genau 3 Teile (Dateiname/Sammlung/Lesbarkeit — Lesbarkeit wird
  geparst, aber nicht in `AsamEintrag` übernommen, nur zur Formatprüfung); Rest an `" | "`
  weiter teilen, jedes Segment `"Label Wert"` am ersten Leerzeichen nach dem Label; bekannte
  Labels `"ASAM-Kennung"`, `"Datensatz-ID"`, `"Lesbare Abschnitte"`, `"Offene Abschnitte"`
  (Listen an `", "` teilen, trimmen); unbekannte Labels ignorieren (Vorwärtskompatibilität);
  `Datensatz-ID` fehlt → `None`), GREEN.
- [ ] **Step 5: Commit** „Diagnosedaten-Zuordnung: Parser für ASAM-Katalogeinträge“.

---

### Task 2: Schema-Migration und Persistenz beim Import

**Files:**
- Create: `src/db/schema_012.sql`
- Modify: `src/db/mod.rs` (Zeile mit `MIGRATIONEN`: `include_str!("schema_012.sql")` anhängen —
  `SCHEMA_VERSION` ergibt sich automatisch aus der Array-Länge)
- Modify: `src/db/textkatalog.rs::textkatalog_importieren` (zusätzlicher Insert-Schritt)

**Interfaces:**
- Consumes: Task 1 `asam_katalog::asam_eintrag_parsen`.
- Produces: Tabelle `asam_katalog_eintrag(id, source_id, sammlung, dateiname, asam_kennung,
  datensatz_id, vorhanden, offen)` — `vorhanden`/`offen` als Komma-getrennter Text (wie andere
  Listenfelder im Projekt). `source_id INTEGER NOT NULL REFERENCES data_source(id) ON DELETE
  CASCADE` (wie `text_catalog`). Index auf `dateiname` für Task 3/4.

- [ ] **Step 1: Failing test** in `src/db/asam_katalog.rs` (oder `textkatalog.rs`, je nachdem wo
  die Test-Helfer für einen Textkatalog-Import bereits liegen):
  `import_speichert_asam_eintraege_strukturiert` — Textkatalog mit `[rod_textkatalog]` und zwei
  `ASAM/`-Zeilen (erfunden, wie Task 1) plus einer normalen Kennung-Zeile importieren; danach
  per einfacher SQL-Abfrage (oder einer kleinen Hilfsfunktion `asam_eintraege_fuer(&self,
  dateiname: &str) -> Result<Vec<(i64, AsamEintrag)>>`, `i64` = `source_id`) genau 2 Zeilen in
  `asam_katalog_eintrag` erwarten, die normale Kennung-Zeile landet NICHT dort. Die bestehende
  `text_catalog`-Zeile für die `ASAM/`-Kennung muss weiterhin existieren (Volltextsuche
  unverändert).
- [ ] **Step 2: Test für Review Focus 1**:
  `import_ueberspringt_asam_zeile_mit_unerwartetem_format_ohne_absturz` — ein `ASAM/`-Schlüssel
  mit kaputtem Wert im selben Import wie gültige Zeilen; Import muss trotzdem erfolgreich sein
  (keine `bail!`), die kaputte Zeile landet nicht in `asam_katalog_eintrag`, alle anderen schon.
- [ ] **Step 3: Test für Reimport ohne Duplikate** (Review Focus/Nutzer-Vorgabe):
  `reimport_derselben_quelle_ersetzt_asam_eintraege_ohne_duplikate` — dieselbe Quelle
  (`[quelle] name` gleich) zweimal importieren, einmal mit 2 `ASAM/`-Zeilen, dann mit 1
  geänderten `ASAM/`-Zeile; danach genau 1 Zeile in `asam_katalog_eintrag` für diese Quelle,
  keine Waisen von der ersten Quelle (`source_id` existiert nicht mehr).
- [ ] **Step 4–6:** RED, implementieren (`schema_012.sql` nach Vorbild von `schema_008.sql`;
  in `textkatalog_importieren` nach dem bestehenden `rod_textkatalog`-Einfüge-Loop zusätzlich
  für jede Zeile `asam_eintrag_parsen(kennung, text)` aufrufen und bei `Some` in
  `asam_katalog_eintrag` einfügen, in derselben Transaktion `tx`), GREEN.
- [ ] **Step 7: Commit** „Diagnosedaten-Zuordnung: Schema und Import-Anbindung“.

---

### Task 3: Resolver

**Files:**
- Modify: `src/db/asam_katalog.rs`

**Interfaces:**
- Consumes: Task 2 `asam_katalog_eintrag`-Tabelle; `crate::db::diagnosedaten::AsamZuordnung
  {name, version, rod}` (unverändert, existiert bereits).
- Produces: `pub struct AsamKandidat { pub quelle_id: i64, pub quelle: String, pub
  quelle_version: String, pub sammlung: String, pub asam_kennung: String, pub datensatz_id:
  String, pub vorhanden: Vec<String>, pub offen: Vec<String> }` und
  `pub enum AsamErgebnis { Keine, Eindeutig(AsamKandidat), Mehrdeutig(Vec<AsamKandidat>) }` und
  `impl Db { pub fn asam_katalog_kandidaten(&self, z: &AsamZuordnung) -> Result<AsamErgebnis> }`
  — für Task 4/5.

- [ ] **Step 1: Failing tests**:
  - `eindeutiger_treffer_nach_dateiname`: ein Kandidat mit passendem Dateinamen in der DB,
    `AsamZuordnung{name: "DEMO_Motor", version: "30.0.0", rod: "DEMO_Motor.rod"}` →
    `AsamErgebnis::Eindeutig(..)`.
  - `mehrdeutig_bei_gleichem_dateinamen_verschiedener_sammlung` (Review Focus): zwei Kandidaten
    mit demselben Dateinamen, unterschiedlicher Sammlung/Datensatz-ID, beide mit derselben
    `asam_kennung` (wie im echten Beispiel: Installer-Stand + lokale Prüfung, beide
    „DEMO_Motor“) und `AsamZuordnung.version` passt zu keiner der beiden Sammlungen exakt →
    `AsamErgebnis::Mehrdeutig(vec![..,..])` mit beiden Kandidaten, in stabiler Reihenfolge.
  - `eindeutig_durch_version_als_tie_breaker`: wie oben, aber `AsamZuordnung.version` passt
    exakt zu einer der beiden Sammlungen → `AsamErgebnis::Eindeutig(..)` mit genau dieser.
  - `eindeutig_durch_asam_kennung_als_tie_breaker`: zwei Kandidaten mit demselben Dateinamen,
    unterschiedlicher `asam_kennung`, `AsamZuordnung.name` passt zu genau einer →
    `AsamErgebnis::Eindeutig(..)`.
  - `keine_kandidaten_ohne_passenden_dateinamen` → `AsamErgebnis::Keine`.
  - `leere_asam_kennung_erzwingt_keine_falsche_eindeutigkeit` (Review Focus, fehlende
    Identitätsfelder): zwei Kandidaten mit demselben Dateinamen, einer mit leerer
    `asam_kennung` in der DB (sollte nicht vorkommen, aber Daten können lückenhaft sein), eine
    leere `AsamZuordnung.name` darf NICHT automatisch zu diesem oder irgendeinem Kandidaten
    „passen“ — bei mehreren Dateinamen-Treffern und leerem `name`/`version` bleibt es
    `Mehrdeutig`.
  - `dateiname_vergleich_ignoriert_pfadanteil`: `AsamZuordnung.rod` wird mit vollem Pfad (falls
    er je einen enthält) genauso gefunden wie mit bloßem Dateinamen — Vergleich über den
    Basisnamen (wie der bestehende `dateiname()`-Helfer für Labeldateien).
- [ ] **Step 2–4:** RED, implementieren (Kandidaten per `dateiname`-Index aus Task 2 holen,
  Einschränkung auf `asam_kennung == name` nur anwenden, wenn `name` nicht leer ist UND dadurch
  auf ≤1 einschränkt; sonst Einschränkung auf `sammlung == version` nur, wenn `version` nicht
  leer ist UND dadurch auf ≤1 einschränkt; danach 0/1/>1 auswerten), GREEN.
- [ ] **Step 5: Commit** „Diagnosedaten-Zuordnung: Resolver“.

---

### Task 4: Bestätigung bei Mehrdeutigkeit

**Files:**
- Create: `src/db/schema_013.sql`
- Modify: `src/db/mod.rs` (`MIGRATIONEN` erweitern)
- Modify: `src/db/asam_katalog.rs`

**Interfaces:**
- Consumes: Task 3 `AsamKandidat`/`AsamErgebnis`.
- Produces: `pub enum AsamPruefstand { Gueltig, Geaendert, Fehlt }` (wie `labelwahl::Pruefstand`),
  `impl Db { pub fn asam_katalog_bestaetigen(&self, teilenummer: &str, adresse: u16, dateiname:
  &str, kandidat: &AsamKandidat) -> Result<()>; pub fn asam_katalog_bestaetigung_aufheben(&self,
  teilenummer: &str, adresse: u16, dateiname: &str) -> Result<bool>; pub fn
  asam_katalog_zuordnung(&self, teilenummer: &str, adresse: u16, z: &AsamZuordnung) ->
  Result<AsamZuordnungsErgebnis> }` wobei `AsamZuordnungsErgebnis` das Resolver-Ergebnis UM eine
  ggf. gültige gespeicherte Bestätigung ergänzt (gültige Bestätigung geht einem neuen
  `Mehrdeutig`-Ergebnis vor, sofern einer der aktuellen Kandidaten noch zur Bestätigung passt).

- [ ] **Step 1: Failing tests**:
  - `bestaetigung_wird_bei_naechstem_abruf_verwendet`: mehrdeutiges Ergebnis, einen Kandidaten
    bestätigen, `asam_katalog_zuordnung` liefert danach diesen Kandidaten ohne erneute
    Mehrdeutigkeit.
  - `bestaetigung_nach_geaenderter_quelle_erkannt` (Review Focus): bestätigen, dann dieselbe
    Quelle mit geänderten Daten (andere `datensatz_id`/`offen` für denselben Dateinamen)
    reimportieren → `asam_katalog_zuordnung` liefert `Geaendert`-Hinweis, verwendet die alte
    Bestätigung NICHT blind weiter, zeigt wieder die aktuelle Kandidatenliste.
  - `bestaetigung_nach_entfernter_quelle_erkannt`: Quelle entfernen (`quelle_entfernen`) →
    `Fehlt`.
  - `bestaetigung_aufheben_entfernt_sie`: `asam_katalog_bestaetigung_aufheben` → danach wieder
    das rohe Resolver-Ergebnis.
  - `verschiedene_dateinamen_desselben_geraets_unabhaengig_bestaetigt`: ein Gerät mit zwei
    `AsamZuordnung`-Einträgen (zwei verschiedene `.rod`-Dateien) — Bestätigung des einen
    beeinflusst den Resolver für den anderen nicht.
- [ ] **Step 2–4:** RED, implementieren (`schema_013.sql`: Tabelle `asam_katalog_beleg
  (id, part_number, diagnostic_address, dateiname, fingerprint, created_at, UNIQUE
  (part_number, diagnostic_address, dateiname))`, kein `source_id`-Bezug — Vorbild
  `label_beleg`/`labelwahl.rs::rohlabel_bestaetigen`/`rohlabel_zuordnung`/`bestaetigt_treffer`.
  Fingerabdruck: `crate::update::sha256` über eine stabile Textform der Kandidaten-Felder
  (Sammlung, Dateiname, ASAM-Kennung, Datensatz-ID, vorhanden, offen, in fester Reihenfolge
  verknüpft) — kein neues Crate. Teilenummer normalisieren wie `teile::norm`.), GREEN.
- [ ] **Step 5: Commit** „Diagnosedaten-Zuordnung: Bestätigung bei Mehrdeutigkeit“.

---

### Task 5: Anzeige (swinfo, Datenabdeckung, GUI, CLI)

**Files:**
- Modify: `src/swinfo.rs` (`datenbank_zeilen`, um Zeile 103 herum)
- Modify: `src/db/datenabdeckung.rs` (`GeraetAbdeckung`, `Db::datenabdeckung`, um Zeile
  94-107 herum, Vorbild `rohlabel: Option<Rohstand>`)
- Modify: `src/bin/gui/datenbank_tab.rs` (neue Sektion neben der bestehenden
  Rohlabel-Zuordnung, mit Bestätigen-Knopf)
- Modify: `src/main.rs` (`Command::Teil`-Ausgabe erweitern, read-only — kein neuer CLI-Befehl
  für die Bestätigung selbst, wie bei Rohlabels auch nur die GUI)

**Interfaces:**
- Consumes: Task 4 `Db::asam_katalog_zuordnung`.
- Produces: `GeraetAbdeckung.asam_katalog: Vec<AsamZuordnungsErgebnis>` (ein Eintrag je
  `AsamZuordnung` des Geräts, leer wenn keins vorhanden).

- [ ] **Step 1: Failing test** in `src/swinfo.rs`: `datenbank_zeilen_zeigt_katalog_zuordnung` —
  Teilenummer mit `DiagnoseReferenz.asam` und passendem, eindeutigem Textkatalog-Eintrag in der
  Test-DB → die ASAM-Datensatz-Zeile enthält zusätzlich Quelle, Sammlung, Datensatz-ID.
  `datenbank_zeilen_zeigt_mehrdeutige_katalog_zuordnung` — mehrdeutiger Fall → Zeile nennt die
  Kandidatenzahl.
- [ ] **Step 2: Failing test** in `src/db/datenabdeckung.rs`:
  `datenabdeckung_zeigt_asam_katalog_zuordnung` — Szenario wie oben, `GeraetAbdeckung
  .asam_katalog` nicht leer, entsprechender Hinweis in `hinweise` bei Mehrdeutigkeit (wie beim
  `rohlabel`-Muster).
- [ ] **Step 3: Failing test**, GUI/CLI-Übereinstimmung (Review Focus): ein Integrationstest
  (`tests/`, nach Vorbild bestehender CLI-Tests), der `Command::Teil` auf eine erfundene
  Teilenummer mit eindeutigem Textkatalog-Treffer aufruft und per `--locked`-Testdatenbank
  prüft, dass die CLI-Ausgabe dieselbe Quelle/Sammlung/Datensatz-ID nennt wie
  `Db::asam_katalog_zuordnung` direkt zurückgibt (keine separate CLI-Logik).
- [ ] **Step 4–6:** RED, implementieren (GUI-Teil: Button/Dialog nach Vorbild der
  Rohlabel-Kandidatenliste in `datenbank_tab.rs`, exakte Platzierung dem Umsetzer überlassen),
  GREEN.
- [ ] **Step 7: Commit** „Diagnosedaten-Zuordnung: Anzeige in Software-Info, Datenabdeckung, GUI,
  CLI“.

---

### Task 6: Dokumentation und Übersetzung

**Files:**
- Modify: `lang/en.toml`, `README.md`, `README.en.md`, `CHANGELOG.md`

- [ ] **Step 1:** `lang/en.toml` auf 100 % (`sprache --vorlage en`, neue Texte übersetzen).
- [ ] **Step 2:** README DE/EN kurzer Abschnitt zur Diagnosekatalog-Zuordnung (Zweck: nur
  Live-Diagnose/Datenpaket in diesem Schritt, Scan-Import folgt später; Textkatalog bleibt reine
  Referenzquelle). CHANGELOG-Eintrag.
- [ ] **Step 3:** `cargo test -j 2` komplett grün, `cargo clippy -j 2 --all-targets -- -D
  warnings` sauber, Diff-Prüfung auf den alten Fremdprogramm-Namen: 0 Treffer.
- [ ] **Step 4: Commit** „Diagnosedaten-Zuordnung: Übersetzung und Doku“.
