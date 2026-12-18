# Diagnosedaten-Anzeige: verbleibende Lücken schließen — Design

## Intent und Warum

Auftrag: Ein korrekt importierter und eindeutig zugeordneter Datenbankeintrag
soll überall erscheinen, wo ECUWerkbank den betreffenden Wert, Namen oder
Hinweis anzeigt. Geprüfter Ausgangspunkt: `main` bei Commit `4a4ff09`
(Version 1.10.0).

Drei parallele Recherche-Agenten haben den vollständigen Weg vom Import bis
zur Anzeige für alle acht Datenarten aus dem Auftrag geprüft (Fehlertexte,
Textkatalog/ASAM, UDS-Messwerte, TP-2.0-Altformat, Anpassung/Codierung,
Servicekonfiguration/Stellfunktionen, Geräteidentität, DBC). Ergebnis: der
überwiegende Teil ist bereits lückenlos von Import über Auflösung bis
Anzeige verdrahtet (siehe Abschlussbericht am Ende der Umsetzung). DBC ist
entgegen der Vermutung im Auftrag bereits vollständig implementiert
(Parser, Import, Live-Entschlüsselung in CAN-Monitor und Scope).

Vier konkrete, bestätigte Lücken bleiben. Dieses Dokument plant deren
Behebung.

## Ziele

- Die vier unten beschriebenen Lücken schließen, je mit Regressionstest.
- Bestehende Regeln unverändert lassen: Quellen-Priorität
  (`src/db/anzeigenamen.rs:1-37`), keine automatische Wahl bei
  mehrdeutiger Teilenummer/Adresse, Trennung Rohwert/aufgelöster Wert.
- Abschlussbericht: vollständige Status-Tabelle je Datenfeld (verwendet /
  ergänzt / nur Referenz / unpassend) als Chat-Nachricht, kein
  zusätzliches Dokument im Repo.

## Nicht-Ziele / Anti-Ziele

- Keine Änderung an Schreibfunktionen oder bestehenden Freigaben
  (`rechte::Aktion`).
- Keine Änderung an bereits funktionierenden Pfaden — die lange Liste
  „verwendet" aus der Recherche bleibt unangetastet.
- `fahrzeuge.rs`/`verbindung.rs` bekommen keine neue Anbindung an die
  Anzeigenamen-/Datenabdeckungs-Resolver (bewusst nicht zuständig für
  Gerätenamen/CAN-Infos — passt nicht zum Bedienweg dieser Tabs).
- DBC bleibt unverändert (schon vollständig: `src/dbc.rs`,
  `canmonitor_tab.rs`, `scope.rs`).
- Stellfunktionen bleiben beim Label-Pfad (kein ASAM-/Textkatalog-Bezug,
  das ist laut bestehendem Code so vorgesehen).

## Die vier Lücken

### Lücke 1 — PDF/CLI-Fehlerspeicherbericht zeigt keine Alternativtexte/Fehlerkombinationen

**Befund:** `src/report.rs` löst Fehlertexte auf (`dtc_description_geraet`,
`kwp_dtc_text`), ruft aber nie `fehlerreferenz_gemeldet`/`zusatz_zeilen`
auf. Die Live-GUI (`src/bin/gui/werkzeuge.rs:359-377`) zeigt diese
Hinweise längst, über
`ecu_werkbank::db::diagnosedaten::gemeldet_falls_vorhanden(&schluessel.0, schluessel.1).zusatz_zeilen()`.

**Ansatz:** `DtcEntry` (`src/report.rs:16-30`) bekommt ein neues Feld
`zusatz: Vec<String>`. Gefüllt in `uds_modul` (ca. Zeile 386-401) und
`tp20_modul` (ca. Zeile 417-426) über dieselbe Funktion wie die GUI:
- `codes`: alle Schreibweisen — `code` plus `alt`, wenn vorhanden und
  nicht leer.
- `uds_art`: bei UDS die gemeldete Fehlerart (`d.fehlerart()`); bei
  TP 2.0 immer `None` (siehe Doku `src/db/diagnosedaten.rs:218-222`:
  Fehlerkombinationen gelten nur für UDS mit bekannter Fehlerart).

Gerendert an zwei Stellen, je analog zum bestehenden `frueher`-Feld:
- `to_text()` (ca. Zeile 884-893): zusätzliche Zeile(n) je Eintrag in
  `zusatz`.
- PDF-Renderer (ca. Zeile 1102-1108): eigener Absatz je Eintrag, eigene
  Farbe (nicht die Warnfarbe von `frueher`, da kein Warnhinweis —
  z. B. neutrales Grau wie die Umgebungsbedingungen-Zeile, Zeile
  1109-1116).

### Lücke 2 — Moderne UDS-Anpassung zeigt nur rohe DID+Bytes, keinen Kanalnamen

**Befund:** `Punkt::zeile()` (`src/anpassung.rs:351-354`) zeigt
`"{did} Auto {jetzt} Sicherung {gesichert} {zustand}"` ohne Namen. Für
TP-2.0-Anpassung gibt es den Namen längst
(`Anzeigenamen::kanal`, `src/db/anzeigenamen.rs:230-233`, genutzt in
`src/bin/gui/tp20_tab.rs:588-613`). Die moderne UDS-Anpassung
(`src/bin/gui/motor.rs:829-848`) hat dafür keine Entsprechung.

**Ansatz:** `Punkt::zeile()` bekommt einen Parameter:
`pub fn zeile(&self, name: Option<&str>) -> String`. `motor.rs` löst den
Namen vor der Anzeige auf (dort, wo `punkte` gerendert wird,
Zeile 835-848): aus `g: &anpassung::Geraet` (`teil`, `tx`) und der neuen
CAN-ID-Auflösung aus Lücke 4 (da `Geraet` keine Diagnoseadresse direkt
speichert, nur `tx`/`rx` als CAN-IDs und `tp20: Option<u8>`):

```
let adresse = if let Some(k) = g.tp20 { Some(Geraeteadresse::Tp20(k)) }
              else { db.diagnoseadresse_zur_can_id(&g.teil, g.tx)?.map(Geraeteadresse::Diagnose) };
let namen = adresse.map(|a| db.anzeigenamen_mit(&g.teil, a, &[], None)).transpose()?.unwrap_or_default();
// je Punkt: namen.kanal(p.did)
```

Gibt es keine eindeutige Adresse (Lücke 4 liefert `None`), bleibt die
Anzeige wie heute (kein Name) — keine Regression, nur eine Ergänzung.

**Korrektur nach dem Gesamt-Review:** Der ursprüngliche Entwurf verzichtete
hier bewusst auf einen Cache, mit einer falschen Code-Analogie
(`self.db.sollwert(...)`/`self.db.measuring(...)` existieren so nicht in
`motor.rs`). Tatsächlich cachen alle vergleichbaren GUI-Stellen einen
synchronen Datenbank-Nachschlag genau dieser Art — `tp20_tab.rs:597-612`
(`an_namen_fuer`/`an_wissen`), `reiter.rs:938ff` (`code_bits_aus_datenbank`,
„je Gerät einmal“ über `code_wissen`) und `werkzeuge.rs:359-366`
(`dtc_katalog`-Cache) — unabhängig davon, ob ein Hintergrundauftrag beteiligt
ist. Ein DB-Vollscan (`geraete()`) bei jedem Repaint ist in `motor.rs` daher
kein vertretbarer Stilbruch, sondern ein echtes Performance-Problem bei
größeren Datenbanken. Die Umsetzung cacht die aufgelösten Namen stattdessen
(je gewähltem Gerät neu aufgelöst, nicht je Frame), nach demselben Muster
wie die drei genannten Stellen.

### Lücke 3 — Codierungs-Vergleich nutzt nur lokale Labels, nicht die importierte DB

**Befund:** `backup::compare` (`src/backup.rs:238-267`) holt Bit-Namen nur
aus `db.coding(a)` (lokale Label-Dateien, Zeile 259). Die vollen DB-Namen
(`anzeigenamen::codier_labels()`) sind an anderer Stelle
(`src/bin/gui/reiter.rs`) längst verfügbar, fließen hier aber nicht ein.
`CodingEntry` (`src/backup.rs:25-38`) hat bereits `part: String` und
`address: Option<u16>` — beides für die Auflösung nötig und schon
vorhanden.

**Korrektur gegenüber einem ersten Entwurf:** `backup::compare(old, new,
db: &LabelDb)` bekommt überall ein `crate::labels::LabelDb` übergeben
(lokale Label-Dateien) — ein ganz anderer Typ als `crate::db::Db`
(SQLite, hat `.anzeigenamen()`). Keiner der fünf Aufrufer von `compare()`
(`konfigvergleich::text`, `akte.rs`, `retrofit::vergleich`,
`cli/codierung::coding_compare`, `bin/gui/codiersicherung.rs`) hält
aktuell einen offenen `db::Db`-Handle. `compare()`s Signatur bleibt
daher unverändert — kein neuer Parameter über fünf Aufrufstellen.

**Ansatz:** Ein neuer, privater Helfer in `backup.rs` öffnet die
Fahrzeug-Datenbank bei Bedarf kurzlebig, nach demselben Muster wie
`diagnosedaten::gemeldet_falls_vorhanden` (`src/db/diagnosedaten.rs:119-125`,
`Db::nur_lesen(&standard_pfad())`, leeres Ergebnis wenn die Datei fehlt):

```
fn db_coding_labels(part: &str, protocol: &str, address: u16) -> Vec<crate::labels::Coding> {
    let p = crate::db::standard_pfad();
    if !p.exists() { return Vec::new(); }
    let Ok(db) = crate::db::Db::nur_lesen(&p) else { return Vec::new(); };
    let adresse = if protocol == "TP 2.0" { Geraeteadresse::Tp20(address as u8) } else { Geraeteadresse::Diagnose(address) };
    db.anzeigenamen(part, adresse, &[]).map(|a| a.codier_labels()).unwrap_or_default()
}
```

Aufgerufen in `compare()` an Zeile 259, wenn `n.part` nicht leer und
`n.address` bekannt ist. Zusammenführen mit den lokalen Labels
(`db.coding(a)`): lokale Labels zuerst, DB-Labels ergänzen nur
Schlüssel (Byte/Bit), die die lokalen nicht abdecken — gleiche Priorität
wie überall sonst in `anzeigenamen.rs` dokumentiert (eigene Texte zuerst,
nie einen vorhandenen Namen ersetzen). Die genaue Merge-Reihenfolge muss
die Planung gegen die Matching-Semantik von `codiertexte::Texte::name`
prüfen (erster oder letzter Treffer gewinnt) und ggf. die Reihenfolge der
beiden Slices entsprechend wählen.

### Lücke 4 — CAN-ID fließt nicht in die allgemeine Diagnoseadress-Auflösung ein

**Befund:** Die `ecu`-Tabelle hat `can_tx`/`can_rx`
(`src/db/paket.rs:365-368`), aber es gibt keine allgemein nutzbare
Funktion, die daraus — unabhängig von einem Scan — die Diagnoseadresse zu
einer Teilenummer ableitet. Das einzige bestehende CAN-ID→Adresse-Mapping
ist der Spezialfall `adresse_ableiten` in `src/db/datenabdeckung.rs:179-194`
(nur für Geräte ohne Adresse im Scan, liefert bei Mehrdeutigkeit mehrere
Adressen zur Anzeige — für diesen Zweck ungeeignet, da Lücke 2 eine
einzelne, sichere Adresse braucht, bevor sie `anzeigenamen_mit` aufruft).

**Vereinfacht gegenüber einem ersten Entwurf:** Keine Änderung an
`Db::anzeigenamen_an`/`anzeigenamen_mit`/`geraete()` nötig. Deren
Mehrdeutigkeits-Logik (Zeile 420-427) vergleicht gegen die vom Aufrufer
bereits übergebene(n) Adresse(n) (`adressen`); übergibt der Aufrufer
schon eine einzelne, konkrete Adresse (`Geraeteadresse::Diagnose(a)`),
bleibt `adressen = [a]` und es kann gar nicht mehrdeutig werden. Lücke 4
muss die Adresse also nur **vor** dem Aufruf von `anzeigenamen_mit`
auflösen, nicht innerhalb von dessen Logik.

**Ansatz:** Neue, eigenständige Funktion
`Db::diagnoseadresse_zur_can_id(&self, teilenummer: &str, can_tx: u16) -> Result<Option<u16>>`
in `src/db/anzeigenamen.rs`, nach dem Vorbild von `adresse_ableiten`s
CAN-ID-Zweig (`datenabdeckung.rs:187-191`), aber enger gefasst — beide
Bedingungen zusammen, nicht nur `can_tx`:

```
SELECT DISTINCT diagnostic_address FROM ecu
WHERE can_tx = ?1 AND diagnostic_address IS NOT NULL
  AND upper(replace(replace(software_number,' ',''),'-','')) = ?2
```

Liefert `Some(adresse)` nur, wenn genau ein distinktes Ergebnis zurückkommt,
sonst `None` (kein Treffer oder mehrdeutig — gleiche Zurückhaltung wie der
Rest des Moduls, keine Erfindung). Keine Änderung an `geraete()` oder an
öffentlichen Signaturen von `anzeigenamen`/`anzeigenamen_mit` — reine
Ergänzung einer neuen, von allem Bestehenden unabhängigen Funktion.

`diagnoseadresse_zur_can_id` ist die direkte Grundlage für Lücke 2
(`motor.rs` kennt `g.tx`, aber keine Diagnoseadresse).

## Reihenfolge

Lücke 4 zuerst (liefert `diagnoseadresse_zur_can_id`, Baustein für
Lücke 2). Dann 1, 2, 3 — unabhängig voneinander.

## Abnahme

Erfundene Testdaten (`DEMO_*`-Stil), eigene `VAG_DATA_DIR`-/XDG-Testordner
(`Db::im_speicher()`), bestehende Simulation. Je Lücke mindestens ein
Regressionstest auf der betroffenen Ebene (DB-Funktion, Report-Text/PDF,
oder Vergleichsfunktion). Volle Suite + Clippy am Ende grün.

## Abschlussbericht

Am Ende der Umsetzung: vollständige Status-Tabelle je Datenfeld (Status,
Datei:Zeile-Beleg, Grund bei offenen Fällen) als Chat-Nachricht, basierend
auf den bereits durchgeführten Recherchen plus den vier behobenen Lücken.
