# Diagnosekataloge Steuergeräten zuordnen — Entwurf (Schritt A)

## Auftrag und Zweck

Für ein erkanntes Steuergerät (Live-Diagnose oder Datenpaket) soll erkennbar sein, welcher
bereits importierte lokale Textkatalog dazu passt: Quelle, Datenstand, interne Datensatz-ID und
welche Diagnoseabschnitte darin vorhanden bzw. offen sind. Grundlage ist das vorhandene
`DiagnoseReferenz.asam: Vec<AsamZuordnung{name, version, rod}>` — unverändert aus
Live-Diagnose/Datenpaket befüllt, bereits in `swinfo.rs` als reine Textzeile angezeigt.

Ursprünglicher Auftrag: `logs/claude-code-ecuwerkbank-diagnosedaten-zuordnung.md`. Nach Rücksprache
mit dem Nutzer ist dieser Entwurf **Schritt A** davon: nur Live-Diagnose + Datenpaket. Der
Scan-Report-Import (altes Fremdprogramm) bleibt unverändert — das ist ein späterer Schritt.

## Nicht-Ziele / Anti-Ziele

- Scan-Report-Import (`scanprotokoll.rs`/`report.rs`) wird **nicht** angefasst.
- Der Textkatalog wird **nicht** grundsätzlich "einem Steuergerät zugeordnet" im Sinne der
  automatischen Textauflösung. Aktive Fehlertexte, Messwertnamen und Anpassungskanäle kommen
  weiterhin aus ihren bisherigen Quellen. Es entsteht nur ein zusätzlicher Anzeige-Link.
- Kein neues TOML-Tabellenformat für den Import (kein `[[datensatz]]`/`[[zuordnung]]` wie im
  Ursprungsauftrag skizziert). Die benötigten Angaben stecken bereits in den vorhandenen
  `[rod_textkatalog]`-Schlüsseln der Sammelkataloge des Nutzers — sie werden nur bisher nicht
  strukturiert ausgewertet.
- Keine Entschlüsselung/kein Import fremder `.clb`-Dateien (unverändert, bestehende Regel).
- Kein mitgeliefertes Beispiel mit echten Werten — nur erfundene Daten (Vorgabe des Nutzers,
  `CONTRIBUTING.md`).

## Ausgangslage: das reale Schlüsselformat

In `[rod_textkatalog]` (Tabelle in `src/db/textkatalog.rs`) stehen neben normalen Kennungen auch
zwei bisher unverarbeitete Schlüsselformen (vom Nutzer bestätigt, erfundenes Beispiel):

```toml
[rod_textkatalog]
"ASAM/30.0.0/DEMO_Motor.rod" = "DEMO_Motor.rod · 30.0.0 · Vollständig lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 123456 | Lesbare Abschnitte CMP, MWB"
"ASAM/Installation/DEMO_Motor.rod" = "DEMO_Motor.rod · Installation · Teilweise lesbar | ASAM-Kennung DEMO_Motor | Datensatz-ID 87654321 | Lesbare Abschnitte CMP | Offene Abschnitte MWB"
"ROD/30.0.0/DEMO_Motor.rod/MWB/000002" = "DEMO_Motor.rod · 30.0.0 · [MWB] · ab Zeile 2\n000123,07"
```

- **`ASAM/<Sammlung>/<Dateiname>`** = ein Dateieintrag: Lesestatus + strukturierte Angaben im
  Wert, Pipe-getrennt (`" | "`), erster Teil `" · "`-getrennt (Dateiname, Sammlung, Lesbarkeit).
  Felder nach dem ersten `" | "`: `ASAM-Kennung <text>`, `Datensatz-ID <text>`,
  `Lesbare Abschnitte <liste, Komma-getrennt>`, optional `Offene Abschnitte <liste>`.
- **`ROD/<Sammlung>/<Dateiname>/<Abschnitt>/<lfd. Nr.>`** = Abschnittstext (bleibt unverändert,
  wie jeder andere Textkatalog-Eintrag durchsuchbar — nur die `ASAM/`-Zeilen werden zusätzlich
  strukturiert ausgewertet).
- Eine importierte Quelle kann **mehrere Sammlungen** für denselben Dateinamen enthalten (z. B.
  Installer-Stand und lokale Installationsprüfung). `quelle.version` beschreibt nur das
  Gesamtpaket, nicht die einzelne Fassung — die Sammlung ist der Datenstand der Einzeldatei.
- Der Anzeigetext (Wert) ist **nur Anzeigetext**; für eine belastbare Zuordnung werden die
  Felder strukturiert aus Schlüssel + Wert geparst, nicht aus dem Text zur Laufzeit erraten.

## Datenmodell (neu)

Beim Import von `[rod_textkatalog]` wird jede `ASAM/<Sammlung>/<Dateiname>`-Zeile **zusätzlich**
(wie bisher auch als normale Kennung→Text-Zeile für die Volltextsuche) in eine neue Tabelle
`textkatalog_datensatz` strukturiert gespeichert:

| Feld | Typ | Herkunft |
|---|---|---|
| `id` | i64, Primärschlüssel | neu |
| `quelle_id` | i64, FK auf die Textkatalog-Quelle | `quelle_fuer_import()` |
| `sammlung` | Text | aus dem Schlüssel |
| `dateiname` | Text | aus dem Schlüssel (= `AsamZuordnung.rod`-Format) |
| `asam_kennung` | Text | aus dem Wert, Feld „ASAM-Kennung" |
| `datensatz_id` | Text (führende Nullen erhalten) | aus dem Wert, Feld „Datensatz-ID" |
| `vorhanden` | Text, Komma-Liste | aus dem Wert, „Lesbare Abschnitte" |
| `offen` | Text, Komma-Liste, leer wenn fehlt | aus dem Wert, „Offene Abschnitte" |

Eine Zeile, deren Wert nicht ins erwartete Format passt, wird **übersprungen und als Fund
gemeldet** (Importbericht), nicht als Fehler — die normale Kennung→Text-Zeile für die Volltextsuche
entsteht trotzdem unverändert. Reimport derselben Quelle (bestehende Quellen-Verwaltung: gleicher
Name ersetzt) löscht die alten `textkatalog_datensatz`-Zeilen dieser Quelle und legt sie neu an —
keine Duplikate, keine Waisen beim Entfernen der Quelle (Fremdschlüssel mit Kaskade oder expliziter
Lösch-Schritt im selben Vorgang wie heute schon für die Quelle).

## Resolver

Gegeben eine `AsamZuordnung{name, version, rod}` eines Steuergeräts:

1. Kandidaten = alle `textkatalog_datensatz`-Zeilen mit `dateiname == rod` (Basisname-Vergleich,
   wie der vorhandene `dateiname()`-Helfer es für Labeldateien schon macht).
2. Keine Kandidaten → keine Zuordnung, Anzeige bleibt wie heute (nur die ASAM-Textzeile).
3. Mehrere Kandidaten → zuerst auf `asam_kennung == name` einschränken, wenn das eindeutig macht;
   sonst zusätzlich auf `sammlung == version` einschränken (Sammlung ist oft, aber nicht immer,
   ein Versionsstring — nur als weicher Tie-Breaker, nie als Pflichtfeld); bleibt es danach
   mehrdeutig, **Kandidatenliste** (Quelle-Name, Quelle-Version, Sammlung, Datensatz-ID,
   ASAM-Kennung) zur manuellen Bestätigung.
4. Genau ein Kandidat nach Schritt 3 → automatisch verwendet, keine Bestätigung nötig.

## Bestätigung bei Mehrdeutigkeit

Vorbild `src/db/labelwahl.rs` (`Kandidat`/`Bestaetigung`/`Pruefstand`): neue Tabelle
`asam_katalog_bestaetigung`, Schlüssel = Geräte-Identität (Adresse + Teilenummer, wie an anderen
Stellen des Projekts üblich), gespeicherter Wert = die gewählte `textkatalog_datensatz.id` plus
ein Inhalts-Fingerabdruck ihrer Felder (nicht der `id` selbst, da Reimport eine neue `id` vergibt).
Bei jedem Abruf wird geprüft: passende Zeile mit gleichem Fingerabdruck noch da → `Gueltig`;
Dateiname+Sammlung noch da, aber Fingerabdruck anders → `Geaendert`; nichts mehr passend →
`Fehlt`. Genau wie bei `labelwahl.rs` wird bei `Fehlt`/`Geaendert` die Bestätigung nicht blind
weiterverwendet, sondern erneut die Kandidatenliste gezeigt.

## Anzeige

- `src/swinfo.rs`: die vorhandene Zeile „ASAM-Datensatz (Datenbank): {name} {version} · {rod}"
  bekommt bei eindeutiger/bestätigter Zuordnung einen Zusatz mit Quelle, Sammlung, Datensatz-ID
  und einem Sprung zum Katalogeintrag; bei Mehrdeutigkeit einen Hinweis mit Kandidatenzahl und
  einen Weg zur Auswahl (GUI: Dialog/Inline-Auswahl nach Vorbild der Label-Auswahl; CLI: Liste +
  Bestätigung über denselben Resolver wie die GUI, kein eigener CLI-Zuordnungscode).
- `src/db/datenabdeckung.rs`: `GeraetAbdeckung` bekommt ein neues optionales Feld für das
  Resolver-Ergebnis (aufgelöst / mehrdeutig mit Kandidaten / keine Zuordnung), analog zu
  bestehenden optionalen Feldern dort. GUI-Historie und CLI-Befehl `datenabdeckung` zeigen es,
  weil beide bereits `Db::datenabdeckung` aufrufen.

## Was dem Umsetzer überlassen bleibt

- Exakte Formulierung der neuen `tr!`-Texte.
- Genaue GUI-Platzierung des Sprungs zum Katalogeintrag (bestehende Katalog-Browse-Stelle finden
  und wiederverwenden, keine neue Ansicht erfinden, wenn eine passt).
- Ob `textkatalog_datensatz` eine eigene SQLite-Tabelle oder Teil einer bestehenden wird —
  Entscheidung anhand des bestehenden Schemas in `src/db/mod.rs`/Migrationen.
- Exakte Fehlerbehandlung für eine `ASAM/`-Zeile, deren Wert nicht dem erwarteten Format
  entspricht (überspringen + Importbericht-Hinweis, wie oben beschrieben — Formulierung offen).
