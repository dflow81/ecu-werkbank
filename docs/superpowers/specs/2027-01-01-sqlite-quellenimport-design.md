# SQLite-Quellenimport: Sicherungs-ZIPs vereinheitlichen, externen Diagnosekatalog anbinden — Design

## Intent und Warum

Auftrag (`logs/neu/claude-code-ecuwerkbank-sqlite-quellenimport.md`, die zwei
dort referenzierten Dokumente `ecuwerkbank-umbauvorschlag-diagnosekatalog.md`
und `ecuwerkbank-sqlite-import.md` fehlen im Ordner und werden laut
Rückmeldung des Nutzers nicht nachgereicht): drei Diagnosequellen, die heute
nur umständlich oder gar nicht erreichbar sind, in den normalen Ablauf
einbinden:

1. Eine ECUWerkbank-Sicherungs-ZIP (`ecu-werkbank-sicherung-diagnosequellen.zip`,
   17 Quellen) soll sich wie jede andere Datei über **Datenbank → 📂 Datei
   importieren…** übernehmen lassen.
2. Der externe, 1,3 GB große „Converter"-Diagnosekatalog
   (`testdaten-diagnosekatalog.sqlite3`, 6,09 Mio. Zeilen) soll registriert,
   schreibgeschützt durchsucht und angesehen werden können, ohne seine Daten
   zu kopieren.
3. Ein gewähltes Steuergerät soll zusätzlich zur bestehenden ASAM-Auflösung
   auch passende Treffer aus diesem externen Katalog zeigen, über denselben
   Mehrdeutigkeits-Mechanismus wie heute.

Punkt 4 des Auftrags (TOML-Direktimport abschaffen, sobald die SQLite-Wege
dieselben Ergebnisse liefern) ist ausdrücklich eine spätere Entscheidung —
dieses Dokument liefert nur den Bericht, der sie vorbereitet.

**Wichtiger Fund bei der Recherche:** Die Tabelle `quellendokument` im
externen Katalog enthält selbst ein kurzes Markdown-Dokument
(`testdaten-zusammenhaenge.md`, 3,5 KB), das die Abkürzungen und Beispiele aus
der Abnahme des Auftrags direkt erklärt — u. a. genau das Beispiel „RF /
FFMUX / 5" und das Format-Paar zu DID `0x0286`. Es ersetzt die fehlenden
Referenzdokumente für die unten zitierten Abnahme-Beispiele vollständig;
siehe „Geklärte Abnahme-Beispiele" unten.

Drei Architekturfragen wurden mit dem Nutzer geklärt (AskUserQuestion):

- **Katalog nie kopieren** — schreibgeschützt anhängen, nur ein schlanker
  Zeiger + Metadaten werden lokal gespeichert.
- **ZIP-Import zusätzlich verdrahten**, nicht den bestehenden
  Sicherungsbrowser unter Konfiguration verschieben.
- **Bestehenden ASAM-Resolver erweitern**, statt eine zweite, parallele
  Auflösung nur für den externen Katalog zu bauen.

## Ziele

- ZIP-Erkennung und -Übernahme in **Datenbank → Datei importieren…**, inkl.
  Mehrfachauswahl, Vorauswahl der „aktuellen" Version bei gleichnamigen
  Varianten, Konflikt nur auf ausdrücklichen Wunsch ersetzen, sichtbarer und
  wiederholbarer Fehlschlag/Abbruch.
- Externen Katalog als eigene, immer lokale Quelle registrieren (auch nach
  Verschieben der Datei erneut auffindbar), paginiert und mit Filtern
  (Datei/Kennung/Abschnitt/Status) durchsuchbar, reaktionsfähig über alle
  6 Mio. Zeilen.
- Gerätebezug: ASAM-Resolver liefert zusätzlich Treffer aus dem externen
  Katalog, über denselben Bestätigungs-/Fingerprint-Mechanismus wie heute.
- Lokale Quellen (insbesondere der Katalog) bleiben, wie jede `nur_lokal`-
  Quelle schon heute, von Export und HTTP-API ausgeschlossen — das ist kein
  neuer Mechanismus, nur eine Pflicht-Prüfung für die neue Quellenart.
- Abschlussbericht: welche Daten über die neuen Wege erreichbar sind, welche
  Tests liefen, ab wann der TOML-Direktimport entbehrlich wäre.

## Nicht-Ziele / Anti-Ziele

- Keine Entscheidung und keine Umsetzung von Punkt 4 (TOML-Import
  abschaffen) — nur der Befund dafür.
- Keine Kopie von Katalogzeilen in das eigene Schema, auch nicht teilweise.
- Kein Verschieben oder Umbau des bestehenden Sicherungsbrowsers unter
  Konfiguration — der bleibt unverändert.
- Keine Änderung an `fremde_quellen`/`quelle_uebernehmen_aus`/`quelle_kopieren`
  selbst (`src/db/umzug.rs`) — die werden nur von einer zweiten Stelle aus
  aufgerufen.
- Keine generische „mehrere externe Kataloge verwalten"-UI — ein
  registrierter externer Katalog genügt für diesen Auftrag; das Schema darf
  das aber nicht ausschließen (mehrere `Importart::Katalog`-Quellen mit
  unterschiedlichem Namen sind schon durch die bestehende
  Quellen-Identifikation über `source_name` möglich).

## Baustein 1 — ZIP-Import in „Datei importieren…" vereinheitlichen

**Befund:** Der komplette Übernahme-Mechanismus existiert bereits und ist
getestet: `Db::fremde_quellen`/`Db::quelle_uebernehmen_aus`
(`src/db/umzug.rs`), `ecu_werkbank::datensicherung::inhalt`/
`quelle_zurueckspielen` (`src/datensicherung.rs:623,696`), GUI in
`src/bin/gui/fahrzeuge.rs` (`sicherung_ansehen`, `sicherung_quelle_uebernehmen`,
`ui_sicherung_inhalt`). Erreichbar ist er nur über Konfiguration →
Datensicherung → Sicherung ansehen. `ui.button(tr!("📂 Datei
importieren…"))` in `src/bin/gui/datenbank_tab.rs` (~Zeile 415) akzeptiert
nur `dbc/toml/json/csv/odx/pdx` + Plugin-Endungen.

**Ansatz:**

1. Dateifilter um `.zip` erweitern.
2. Bei `.zip`-Auswahl: `ecu_werkbank::datensicherung::inhalt(&pfad)` im
   Hintergrund versuchen (gleiches Muster wie `sicherung_ansehen`). `Ok` →
   als ECUWerkbank-Sicherung behandeln (Struktur-Erkennung, kein Datei-
   endungs-Raten); `Err` → bestehende Fehlermeldung „nicht unterstütztes
   Format" wie heute, keine Verhaltensänderung für andere Dateien.
3. Erkannt: denselben Inhalt wie `ui_sicherung_inhalt` zeigen (Datenbank-Tab
   bekommt eine eigene, kleine Variante davon — kein Umbau von
   `fahrzeuge.rs`), aber mit zwei Erweiterungen gegenüber der bestehenden
   Sicherungsbrowser-Ansicht:
   - **Mehrfachauswahl:** Checkbox je Quelle mit Stand `Neu` oder
     `Konflikt`; ein Knopf „Ausgewählte übernehmen" ruft
     `sicherung_quelle_uebernehmen` nacheinander auf (der bestehende
     Mechanismus lässt ohnehin nur einen Auftrag gleichzeitig laufen —
     `ds_quelle_job.is_some()`-Sperre — also Warteschlange, kein neuer
     Hintergrund-Mechanismus).
   - **Vorauswahl der aktuellen Version:** Quellen mit gleichem `name`
     gruppieren; davon die mit der höchsten Version vorauswählen. Version
     zuerst mit `ecu_werkbank::update::version_teile` (MAJOR.MINOR.PATCH)
     vergleichen; lässt sich das nicht parsen, als reine Zahl vergleichen;
     lässt sich auch das nicht parsen, nichts vorauswählen (keine Erfindung
     einer Reihenfolge ohne Beleg) und dem Nutzer die Wahl überlassen. Eine
     **explizite Ersetzung bestehender Quellen geschieht weiterhin nur bei
     `Konflikt`** und nur auf Klick — die Vorauswahl wählt unter den
     *neuen* Varianten, ersetzt nichts automatisch.
4. **Abbruch/Fehlschlag sichtbar und wiederholbar:** Der bestehende
   `self.status`-Text zeigt den Fehler schon heute an (z. B. bei
   `quelle_zurueckspielen`-Fehler, Zeile `Err(e) => format!("{e:#}")`), und
   ein erneuter Klick auf „übernehmen" ist jederzeit möglich, weil der
   Auftrag nur läuft, während `ds_quelle_job` belegt ist — keine neue
   Fehlerbehandlung nötig, nur ein Test, der das mit echten Konfliktfällen
   beweist.

**Zu verdrahten, nicht neu zu bauen:** Diese Ansicht ruft **dieselben**
`sicherung_ansehen`/`sicherung_quelle_uebernehmen`-Funktionen aus
`fahrzeuge.rs` auf (als `pub(super)` schon erreichbar) — der Datenbank-Tab
bekommt nur eine eigene kleine Render-Funktion mit den zwei Erweiterungen
oben, keine Kopie der Übernahme-Logik.

## Baustein 2 — Externen Katalog registrieren und durchsuchen

**Schema des externen Katalogs** (per Python/`sqlite3` read-only geprüft,
`testdaten-diagnosekatalog.sqlite3`): Kerntabellen `export` (ein „ROD-Fassung"-
Datensatz: `datei`, `bereich`, `name`, `format`, `datensatz_id`), `zeile`
(6.091.346 Zeilen: `export_id`, `abschnitt`, `nummer`, `kennung`, `rohtext`,
`felder`-JSON), `rod_status` (je `export_id`+`abschnitt` einer von drei
Werten: „Klartext vorhanden", „Klartext im Export vorhanden", „Inhalt
offen" — das ist die „Status"-Filterspalte aus der Aufgabenstellung),
`rod_alias` (Dateiname-Alias → `ziel_export_id`), `verweis` (REDIRECT/INC),
`katalogregel`/`katalogtreffer`/View `katalogbezug` (automatische
Feld→Klartext/Einheit-Zuordnung, siehe unten), `uds_beleg` (9 Zeilen,
strukturierte Web-Diagnosenachweise — das Pendant zu den bereits
vorhandenen `Web/<Tabelle>/<Zeile>`-Textkatalogeinträgen,
`src/db/web_beleg.rs`), `quellendokument` (30 Referenzdokumente, darunter
`testdaten-zusammenhaenge.md`), `suche` (FTS5 über `zeile.rohtext`,
`content_rowid='id'`).

**Registrierung über ein eigenes Steuerelement, nicht über „Datei
importieren…":** `katalog_registrieren` ist kein „Vorschau dann
Stapel-Übernahme"-Import wie alles hinter dem Knopf „📂 Datei
importieren…" (`stapel_pruefen` → `Vorschau` → `db_dateien_uebernehmen`,
`datenbank_tab.rs:172-260`) — es schreibt einmalig einen Metadaten-Zeiger,
ohne `ImportErgebnis`, ohne Vorschau-Zeilen. Es in den ZIP-Erkennungspfad
aus Baustein 1 zu zwingen würde dessen Vorschau-Semantik verbiegen. Eigener
kleiner Block direkt bei der Quellen-Liste im Datenbank-Tab: Knopf „🔗
Externen Katalog registrieren…" → `rfd::FileDialog` mit Filter `sqlite3`/
`db`/`sqlite`, Namensfeld vorbelegt mit dem Dateistamm (editierbar, da
`name` der Schlüssel für Wiedererkennung/Ersetzung bei Verschieben ist).

**Gemischte Mehrfachauswahl bei „Datei importieren…":** Enthält die
gewählte Dateiliste mindestens eine `.zip`, wird die gesamte Auswahl
**abgelehnt** mit der Meldung „ZIP-Sicherungen bitte einzeln auswählen,
nicht zusammen mit anderen Dateien" — kein Aufteilen in zwei parallele
Abläufe, die um denselben GUI-Zustand (`self.dbs.auftrag`/`self.dbs.vorschau`)
konkurrieren könnten. Reine ZIP-nur-Auswahl (auch mehrere ZIPs) ist erlaubt
und nutzt den Baustein-1-Pfad für jede einzeln, nacheinander.

**Korrektur beim Schreiben des Plans — kein neuer `QuellArt`-Wert:**
`data_source.source_type` hat eine `CHECK`-Bedingung
(`schema_001.sql:10`, nur `'COMMUNITY','ODX','PDX','DBC','USER','MANUAL'`
erlaubt). Eine siebte Variante wie `QuellArt::Katalog` bräuchte eine
Migration, die die Tabelle neu anlegt (SQLite kennt kein `ALTER … DROP
CONSTRAINT`) — der erste Tabellen-Neuaufbau unter aktiven Fremdschlüsseln in
dieser Codebase (viele Tabellen referenzieren `data_source(id)`), unnötig
riskant für das, was dabei gewonnen wird. `Db::ist_teilbar()` (`src/db/mod.rs:179`)
prüft `!self.nur_lokal && darf_weitergeben(...)` — bei erzwungenem
`nur_lokal = true` ist das Ergebnis immer `false`, **unabhängig von
`art`**. Registrierung nutzt daher die bestehende Variante
`QuellArt::Manual` für `art` (keine Schema-Änderung nötig); die eigentliche
Unterscheidung (Resolver, Erkennung, Anzeige) läuft über die neue
`Importart::Katalog` (`ersetzt(self, alt) = self == alt`, wie
`Textkatalog`) — die hat keine `CHECK`-Bedingung
(`import_kind TEXT NOT NULL DEFAULT ''`, `schema_009.sql`), additiv ohne
Migration erweiterbar. Einzige Folge: die Quellen-Liste im Datenbank-Tab
zeigt für eine Katalog-Quelle in der Spalte „Art" nicht „MANUAL", sondern
— reine Anzeigesache, siehe unten — „KATALOG" (aus `q.import`, nicht aus
`q.art`).

**Ansatz — Registrierung (nie kopieren):**

- Neue Variante `Importart::Katalog` (`ersetzt(self, alt) = self == alt`,
  wie `Textkatalog`) in `src/db/mod.rs`. Kein neuer `QuellArt`-Wert (siehe
  Korrektur oben).
- `Db::katalog_registrieren(&self, pfad: &Path, name: &str) -> Result<i64>`
  (neue Datei `src/db/katalog_extern.rs`): öffnet `pfad` schreibgeschützt
  (`SQLITE_OPEN_READ_ONLY`), prüft per `sqlite_master`, dass `zeile`,
  `export`, `rod_status`, `suche` existieren (klare Fehlermeldung sonst —
  „das ist keine ECUWerkbank-Diagnosekatalog-Datei"), ruft dann
  `self.quelle_fuer_import(QuellArt::Manual, Importart::Katalog, name, "",
  "nur lokal, nicht weitergeben", &pfad.display().to_string())` auf und
  erzwingt danach `local_only = 1` direkt per `UPDATE` (gleiches Muster wie
  `paket.rs:343`, `textkatalog.rs:240`) — nicht dem Nutzer überlassen.
- **Verschobene Datei:** Erneutes Registrieren mit demselben `name` ersetzt
  die alte Zeile automatisch (über die bestehende
  `quelle_fuer_import`-Logik: gleicher `source_type`+`source_name` → alte
  Zeile gelöscht, neue mit gleicher `id` und neuem `herkunft`-Pfad
  eingefügt) — kein Sonderfall nötig, nur ein Test, der das beweist.
- `Quelle::zeilen` (Summe über `ecu`/`did`/… in `src/db/mod.rs:507-540`)
  bleibt für eine Katalog-Quelle `0` (es landen nie Zeilen in diesen
  Tabellen) — die Quellen-Liste im Datenbank-Tab muss für
  `art == QuellArt::Katalog` stattdessen die Zeilenzahl live aus dem
  externen Katalog lesen (`SELECT COUNT(*) FROM zeile`) oder schlicht „extern
  — nicht kopiert" statt einer Zahl anzeigen.

**Ansatz — Suche/Ansicht (eigene Verbindung je Hintergrundauftrag, nicht in
`Db` gehalten — SQLite-Verbindungen sind nicht gefahrlos über Threads zu
teilen, und das Öffnen einer schreibgeschützten Datei ist billig):**

```rust
pub struct KatalogFilter { pub freitext: String, pub datei: String, pub kennung: String, pub abschnitt: String, pub status: String }
pub struct KatalogZeile { pub id: i64, pub export_id: i64, pub abschnitt: String, pub nummer: String, pub kennung: String, pub rohtext: String }
pub fn suche(pfad: &Path, filter: &KatalogFilter, nach_id: i64, grenze: u32) -> Result<Vec<KatalogZeile>>;
pub fn zeile_details(pfad: &Path, id: i64) -> Result<KatalogZeileDetails>;
```

`suche` paginiert per **Keyset** (`zeile.id > ?nach_id ORDER BY id LIMIT
?grenze`), **nicht** per `OFFSET` — bei 6 Mio. Zeilen würde eine späte Seite
mit `OFFSET` sonst spürbar langsamer, keyset bleibt konstant schnell (das ist
die geforderte Reaktionsfähigkeit). Freitext nutzt `suche MATCH ?` (FTS5,
auf `zeile.id = suche.rowid` verknüpft) nur, wenn `freitext` nicht leer ist;
die anderen vier Filter sind normale `WHERE`-Bedingungen
(`export.datei`/`zeile.kennung`/`zeile.abschnitt`/`rod_status.status`,
letzteres über einen Join auf `export_id`+`abschnitt`).

Ausgangspunkt für die GUI: die vorhandene Textkatalog-Suche (im Datenbank-Tab
schon vorhanden für lokale Textkataloge) — deren Layout (Filterzeile, Liste,
Detailbereich) übernehmen, Datenquelle austauschen. Anzeige je geöffneter
ROD-Fassung (`export`-Zeile): ihre `zeile`-Zeilen nach Abschnitt, ihr
`rod_status` (offen/vorhanden je Abschnitt), verweisende `rod_alias`-Einträge,
und — wo eine `katalogregel` für Export+Abschnitt einen Treffer hat — der
aufgelöste Klartext/Einheit aus `katalogbezug`, **immer mit der
Trefferquote** (`katalogregel.treffer`/`werte`) daneben, nie als sicherer
Wert verkauft (siehe Baustein 3, gleiche Vorsicht wie beim bestehenden
`AsamPruefstand`). Rohtext/Originaldokumente
(`quellendokument.inhalt`/`original_txt.gzip_bytes`, beide vermutlich gzip
— mit `flate2` entpacken, bestehende Abhängigkeit prüfen) über einen
„Quelltext anzeigen"-Knopf, nicht automatisch geladen (können mehrere MB
groß sein).

## Baustein 3 — ASAM-Resolver um den externen Katalog erweitern

**Befund:** `src/db/asam_katalog.rs` löst eine `AsamZuordnung{name, version,
rod}` gegen lokale `AsamKandidat`-Einträge auf: zuerst nach ROD-Basisname,
dann `asam_kennung == name` (mit ROD-Basisname-Fallback), dann `sammlung ==
version` als **reine Einengung** der bereits namensgefilterten Liste (nie
eigenständig neu gefiltert — das war zweimal ein Regressionsfund). Bei
Mehrdeutigkeit: Bestätigung mit SHA-256-Fingerprint über `(quelle,
quelle_version, sammlung, asam_kennung, datensatz_id, vorhanden.join(","),
offen.join(","))`, bei jeder erneuten Auflösung gegen die aktuellen
Kandidaten nachgeprüft (`AsamPruefstand::{Gueltig,Geaendert,Fehlt}`).

**Passender, bereits im Katalog gefundener Beispielfall (siehe unten,
„TTText-DRV"/"TTText2-DRV"):** zwei externe `export`-Zeilen mit **derselben**
ASAM-Kennung `"TTText"`, aber unterschiedlichem `datensatz_id`
(`"361645"` vs. `"53922933"`) — exakt die Mehrdeutigkeit, für die der
bestehende Fingerprint/Bestätigungs-Mechanismus gebaut ist (er enthält
`sammlung`/`datensatz_id` schon als unterscheidende Felder). Das bestätigt
die Entscheidung, den Mechanismus zu *erweitern*, nicht zu verdoppeln.

**Ansatz:** Ist ein Katalog registriert, erzeugt die Auflösung zusätzliche
`AsamKandidat`-förmige Einträge aus dessen `export`/`rod_alias`-Tabellen
(gleiche Namens-/Versions-Logik wie oben: erst `rod_alias` nach ROD-
Basisname, dann `export.name == name`, dann `export.datensatz_id ==
version` als Einengung der bereits namensgefilterten Liste — **dieselbe
Reihenfolge, dieselbe Filter-Disziplin** wie die bestehende lokale Logik,
damit kein neuer Klassenfehler entsteht). Diese externen Kandidaten werden
**vor** der Mehrdeutigkeits-/Bestätigungsprüfung mit den lokalen
zusammengeführt (markiert, aus welcher Quelle ein Kandidat stammt, für die
Anzeige) — ein einziger Bestätigungs-/Fingerprint-Durchlauf deckt beide ab,
wie vom Nutzer entschieden. Die genaue Vereinigungs-Datenstruktur (neues
Feld an `AsamKandidat` vs. ein umschließender Typ) entscheidet die Planung;
beide Varianten sind mit dem bestehenden Code verträglich.

**Offene/lesbare Abschnitte zeigen:** direkt aus `rod_status` des
gewählten `export`-Datensatzes (siehe Baustein 2) — reine Anzeige, keine
Änderung an `ImportErgebnis`/Importzählern, da hier nichts importiert wird.

**Synchron, wie der bestehende Resolver — keine Hintergrundauftrag-Pflicht:**
`asam_katalog_kandidaten`/`asam_katalog_zuordnung` laufen heute synchron
direkt aus GUI-Aufrufstellen (`teil_nachschlagen`, `ui_asam_katalog`). Die
externe Ergänzung fragt nur `export` (20.435 Zeilen) und `rod_alias`
(18.290 Zeilen) ab — kleine Tabellen, kein Zugriff auf die 6,09-Mio.-Zeilen-
Tabelle `zeile`. Ein voller Tabellen-Scan ohne Index über diese
Größenordnung ist auch ohne Index schnell (keine Abhängigkeit von der
1,3-GB-Dateigröße — SQLite liest beim Öffnen nur den Header/das Schema;
eine Abfrage liest nur die Seiten der abgefragten Tabelle). Bleibt also
synchron, gleiche Architektur wie heute; erst wenn ein echter Test mit der
realen Datei eine spürbare Verzögerung zeigt, in einen Hintergrundauftrag
verschieben — kein lokaler Hilfsindex als Workaround (verstößt gegen das
Anti-Ziel „keine Kopie, auch nicht teilweise").

**DID `0x0286`, zwei Formate unterscheidbar halten:** schon heute durch
`web_beleg_eintrag`/`web_beleg_parsen` gelöst (unterschiedliche `kontext`
pro Fundstelle, z. B. „Lesebefehl für VW e-up…" vs. „ODIS-
Fehlerumgebungsdaten, 1 Byte", mit unterschiedlichem `faktor`/`einheit`).
Die externe Katalog-Tabelle `uds_beleg` ist die strukturierte Fassung
derselben Belege (9 Zeilen, Spalten `signal`/`vcds_kennung`/`did`/
`kontext`/`wert`/`einheit`/`faktor`/`quelle` — im Katalog real geprüft: zwei
Zeilen zu `did = "0286"` mit unterschiedlichem `kontext`/`faktor`). Die
neue Browse-Ansicht muss diese Zeilen **gruppiert nach `kontext`** zeigen,
nie zu einem Wert zusammenfassen — dieselbe bestehende Regel, nur auf eine
zweite, strukturierte Quelle derselben Information angewendet.

## Geklärte Abnahme-Beispiele

Aus `quellendokument` → `testdaten-zusammenhaenge.md` direkt beantwortet
(muss die Planung nicht mehr raten):

- **„RF / FFMUX / 5"**: `RF` ist die Tabellen-Kurzbezeichnung (Abschnitt
  `FFMUX`). In Zeile 5 verweist Feld 12 (Kennung `98291`) über `TTText-DRV`
  auf „Spannung Klemme 30"; Feld 8 (Kennung `9`) verweist über `Unit-DRV`
  auf Einheit `V`. Das ist exakt der `katalogbezug`-Mechanismus aus
  Baustein 3.
- **Führende Nullen**: dasselbe Beispiel nennt ausdrücklich `98291`
  gegenüber `098291` in `TTText-DRV` als denselben Katalogeintrag — die
  Suche/der Abgleich muss numerisch vergleichen, nicht als Zeichenkette.
- **Offener TXT-Abschnitt von `TTText2-DRV`**: `export`-Zeile 20415
  (`datensatz_id = "53922933"`), `rod_status` für Abschnitt `TXT` =
  „Inhalt offen" — real im Katalog geprüft.
- **Mehrdeutige ROD-Version**: `TTText-DRV` (datensatz_id `361645`, TXT
  „Klartext vorhanden") und `TTText2-DRV` (datensatz_id `53922933`, TXT
  „Inhalt offen") teilen beide die ASAM-Kennung `"TTText"` — das ist der
  Mehrdeutigkeitsfall für Baustein 3, real im Katalog vorhanden, kein
  konstruiertes Beispiel nötig.

## Testvorgehen für die beiden großen externen Dateien

`ecu-werkbank-sicherung-diagnosequellen.zip` (1,3 GB) und
`testdaten-diagnosekatalog.sqlite3` (1,3 GB) bleiben außerhalb des
Repositories (Vorgabe des Auftrags) und stehen nur lokal unter `logs/neu/`
zur Verfügung — sie können keine Commit-Fixtures werden. Neue Konvention,
analog zu `VAG_USBCAN_LOOPBACK` (`src/usbcan.rs:701`): ein Test liest einen
neuen Pfad aus der Umgebung (z. B. `VAG_WERKBANK_TESTDATEN`, zeigt auf den
Ordner `logs/neu`) und **überspringt sich selbst mit einer Meldung**, wenn
die Variable fehlt oder die Datei nicht existiert — kein `#[ignore]`, damit
er in der normalen Suite sichtbar bleibt, aber nie rot wird, wenn die
Dateien fehlen (z. B. in CI). Lokal (mit der Variable gesetzt) prüft er die
harten Abnahme-Fälle aus dem Auftrag direkt gegen die echten Dateien:
Paket „ECUWerkbank Komplettdaten VAG" Version 4 **und** die Quelle
„Converter – Testdaten-Belege und Nachträge" übernehmen, Gerät + Beleg
zeigen; Version 3 separat als Vergleichsstand laden, ohne dass sie Version 4
vorgezogen wird; die vier Abnahme-Beispiele aus dem Abschnitt oben.

Für alles andere (ZIP-Erkennung, Registrierungs-/Ersetzungs-Logik, Filter,
Keyset-Paginierung, Resolver-Erweiterung) genügen kleine, selbst gebaute
SQLite-/ZIP-Fixtures nach bestehendem Muster (`Db::im_speicher()`,
`VAG_DATA_DIR`-Testordner) — die echten Dateien sind nur für die oben
genannten, im Auftrag konkret benannten Fälle nötig.

## Abnahme (aus dem Auftrag)

- Test mit eigenem `VAG_DATA_DIR`.
- Frischer Import, identischer Re-Import, Konflikt, ausdrückliches
  Ersetzen, Abbruch, verschobener externer Katalog — je ein Test.
- Lokale Quellen (insbesondere der Katalog) nie in Export/HTTP-API sichtbar
  — Regressionstest gegen die bestehenden Ausschluss-Abfragen
  (`src/db/api.rs:78,86`).
- „ECUWerkbank Komplettdaten VAG" Version 4 + „Converter – Testdaten-Belege
  und Nachträge" in eine Test-DB übernehmen → Gerät + Beleg sichtbar;
  Version 3 separat, nicht vorgezogen.
- Die vier geklärten Abnahme-Beispiele oben.
- Abschlussbericht: erreichbare Daten, gelaufene Tests, Einschätzung ab
  wann der TOML-Direktimport entbehrlich wäre.

## Reihenfolge

1. Baustein 2, Registrierung (`QuellArt::Katalog`/`Importart::Katalog`,
   `katalog_registrieren`) — Grundlage für Baustein 3 und für die
   Akzeptanzkriterien „registrieren"/"verschobene Datei".
2. Baustein 2, Suche/Ansicht (eigenständig, keine Abhängigkeit auf
   Baustein 1 oder 3).
3. Baustein 1 (ZIP-Import) — unabhängig von 2/3, kann parallel.
4. Baustein 3 (Resolver-Erweiterung) — braucht die Registrierung aus Schritt 1.
5. Abschlussbericht.

## Was offen bleibt für die Planung

- Exakte Vereinigungs-Datenstruktur für lokale + externe `AsamKandidat`
  (neues Feld vs. umschließender Typ, siehe Baustein 3).
- Ob `original_txt.gzip_bytes`/`quellendokument.inhalt` tatsächlich gzip
  sind (Spaltenname legt es nahe, nicht aus dem Schema allein beweisbar) —
  vor dem entsprechenden Task an einer echten Zeile verifizieren.
- `flate2` ist **keine** bestehende Abhängigkeit (kein Treffer in
  `Cargo.toml`) — muss neu aufgenommen werden, falls die Blobs wirklich
  gzip sind.

Bereits geklärt (Builder-Check, siehe unten): Registrierungs-Einstiegspunkt,
gemischte ZIP-Mehrfachauswahl, Synchronität der Resolver-Erweiterung — alle
drei jetzt oben in den Bausteinen 1–3 entschieden. Vorlage für die
Such-UI aus Baustein 2: der bestehende „📚 Textkatalog durchsuchen"-Block,
`src/bin/gui/datenbank_tab.rs:474-504`.
