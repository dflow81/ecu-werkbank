# SQLite-Quellenimport Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ECUWerkbank-Sicherungs-ZIPs über „Datei importieren…" übernehmbar
machen, einen externen SQLite-Diagnosekatalog schreibgeschützt registrieren/
durchsuchen/anzeigen, und den ASAM-Resolver um Treffer aus diesem Katalog
erweitern.

**Architecture:** Drei unabhängige Bausteine auf bestehenden, getesteten
Mechanismen: ZIP-Import nutzt den vorhandenen Sicherungsbrowser
(`src/db/umzug.rs`, `src/bin/gui/fahrzeuge.rs`) von einer zweiten Stelle aus;
der externe Katalog wird nie kopiert, nur als lokaler Metadaten-Zeiger
registriert (`Importart::Katalog`, bestehender `QuellArt::Manual`) und bei
Bedarf per eigener, schreibgeschützter `rusqlite::Connection` live
abgefragt; der ASAM-Resolver (`src/db/asam_katalog.rs`) bekommt zusätzliche
`AsamKandidat`-Werte aus dieser Verbindung, bevor seine bestehende
Mehrdeutigkeits-/Bestätigungslogik läuft.

**Tech Stack:** Rust, rusqlite (bundled SQLite), eframe/egui-GUI,
`miniz_oxide` für evtl. Gzip-Blobs (kein neuer Crate).

**Spec:** `docs/superpowers/specs/2027-01-01-sqlite-quellenimport-design.md`
(argumentiert aus `logs/neu/claude-code-ecuwerkbank-sqlite-quellenimport.md`,
dort Punkt 4 ausdrücklich nicht Teil dieses Plans).

## Global Constraints

- Katalogzeilen werden **nie** kopiert, auch nicht teilweise (Anti-Ziel der
  Spec) — jede Katalog-Abfrage läuft live gegen die registrierte,
  schreibgeschützte Datei.
- Eine Katalog-Quelle ist **immer** `local_only` (`nur_lokal = true`,
  `UPDATE data_source SET local_only = 1`), unabhängig vom Aufrufer.
- Kein neuer `QuellArt`-Wert — `data_source.source_type` hat eine
  `CHECK`-Bedingung (`schema_001.sql:10`). Katalog-Quellen nutzen
  `QuellArt::Manual` als `art`; die eigentliche Unterscheidung läuft über
  die neue, migrationsfrei erweiterbare `Importart::Katalog`
  (`import_kind` hat keine `CHECK`-Bedingung, `schema_009.sql`).
- Kein Umbau von `Db::fremde_quellen`/`quelle_uebernehmen_aus`/
  `quelle_kopieren` (`src/db/umzug.rs`) und kein Verschieben des
  bestehenden Sicherungsbrowsers aus Konfiguration.
- Suche im externen Katalog paginiert per **Keyset** (`id > ?`), nie per
  `OFFSET` — Grund: 6,09 Mio. Zeilen in `zeile`.
- Eine gemischte Dateiauswahl (ZIP + andere Formate) bei „Datei
  importieren…" wird abgelehnt, nicht aufgeteilt.
- Tests gegen die beiden echten, nicht im Repo liegenden Dateien
  (`logs/neu/ecu-werkbank-sicherung-diagnosequellen.zip`,
  `logs/neu/testdaten-diagnosekatalog.sqlite3`) lesen ihren Pfad aus der
  Umgebungsvariable `VAG_WERKBANK_TESTDATEN` und überspringen sich selbst
  (mit `eprintln!`-Meldung, Rückgabe `Ok(())`) wenn sie fehlt oder die
  Datei nicht existiert — kein `#[ignore]`.

## Review Focus

- **Gemischte ZIP/Nicht-ZIP-Auswahl:** Eine einzelne `pick_files()`-Auswahl
  mit einer `.zip` und einer `.toml` darf nicht still eine der beiden
  Dateien verwerfen — sie muss mit der Ablehnungsmeldung komplett
  zurückgewiesen werden, bevor irgendein bestehender Code-Pfad (Vorschau
  oder ZIP-Ansicht) anläuft.
- **Verschobener externer Katalog:** Erneutes Registrieren mit demselben
  Namen, aber geändertem Pfad, muss die alte `data_source`-Zeile ersetzen
  (gleiche `id`), nicht eine zweite, parallele Zeile anlegen — sonst zeigt
  die Quellen-Liste zwei Einträge für dieselbe Katalogdatei.
- **Leere/mehrdeutige ASAM-Kennung aus dem externen Katalog:** Fehlt
  `"ASAM-Kennung"` im `rod_status.belege`-JSON für einen `export_id`, darf
  dieser Kandidat nie über eine leere Kennung automatisch zu `z.name`
  passen (gleiche Regel wie beim bestehenden lokalen Resolver, der eine
  leere `asam_kennung` ausdrücklich nie als Treffer zählen lässt).
- **Fehlerhafte Katalog-Datei registrieren:** Eine `.sqlite3`-Datei ohne
  die erwarteten Tabellen (`zeile`/`export`/`rod_status`/`suche`) muss mit
  einer klaren Fehlermeldung abgelehnt werden, nicht mit einem rohen
  SQLite-Fehler oder — schlimmer — einer scheinbar erfolgreichen
  Registrierung ohne nutzbaren Inhalt.
- **Quelle bleibt wirklich lokal:** Ein Regressionstest muss beweisen, dass
  eine registrierte Katalog-Quelle weder im Export (`Quelle::ist_teilbar`)
  noch über die bestehenden HTTP-API-Ausschlussabfragen
  (`src/db/api.rs:78,86`) auftaucht — nicht nur, dass `nur_lokal == true`
  gesetzt ist, sondern dass die tatsächlichen Abfragen sie ausschließen.

---

## Task 1: `Importart::Katalog`

**Files:**
- Modify: `src/db/mod.rs` (`Importart`-Enum und `impl Importart`, ca. Zeile 68-104)
- Test: `src/db/mod.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Produces: `Importart::Katalog`, `.sql()` → `"KATALOG"`, `Importart::aus_sql("KATALOG")` → `Importart::Katalog`, `ersetzt(self, alt)` → `self == alt` (wie `Textkatalog`).

- [ ] **Step 1: Fehlschlagenden Test schreiben**

```rust
#[test]
fn importart_katalog_rundreise_und_ersetzt_nur_gleiche_art() {
    assert_eq!(Importart::aus_sql(Importart::Katalog.sql()), Importart::Katalog);
    assert!(Importart::Katalog.ersetzt(Importart::Katalog));
    assert!(!Importart::Katalog.ersetzt(Importart::Sonstige));
    assert!(!Importart::Sonstige.ersetzt(Importart::Katalog));
}
```

- [ ] **Step 2: Test laufen lassen, Fehlschlag bestätigen**

Run: `cargo test --lib importart_katalog_rundreise_und_ersetzt_nur_gleiche_art`
Expected: FAIL — `Katalog` existiert nicht.

- [ ] **Step 3: `Importart::Katalog` ergänzen**

Neue Variante im Enum, `.sql()` liefert `"KATALOG"`, `aus_sql` erkennt
`"KATALOG"`, `ersetzt` bleibt `self == alt || (self == Paket && alt ==
Sonstige)` — `Katalog` nimmt an der Paket-Sonderregel nicht teil.

- [ ] **Step 4: Test laufen lassen, Erfolg bestätigen**

Run: `cargo test --lib importart_katalog_rundreise_und_ersetzt_nur_gleiche_art`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/db/mod.rs
git commit -m "db: Importart::Katalog für externe Diagnosekataloge"
```

---

## Task 2: Externen Katalog registrieren (nie kopieren)

**Files:**
- Create: `src/db/katalog_extern.rs`
- Modify: `src/db/mod.rs` (Modul einhängen, `pub mod katalog_extern;`)
- Test: `src/db/katalog_extern.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Consumes: `Db::quelle_fuer_import(QuellArt, Importart, &str, &str, &str, &str) -> Result<i64>` (`src/db/mod.rs:493`, `pub(crate)` — dieses Modul liegt unter `src/db/`, darf es aufrufen), `Db::con` ist `pub(crate)`.
- Produces: `Db::katalog_registrieren(&self, pfad: &Path, name: &str) -> Result<i64>`. Fehlerfall: `Err` mit deutschem Klartext, wenn `pfad` keine gültige SQLite-Datei ist oder eine Pflichttabelle fehlt.

- [ ] **Step 1: Test-Fixture bauen und fehlschlagenden Test schreiben**

Kein `tempfile`-Crate im Projekt (`grep tempfile Cargo.toml` bestätigt das)
— wie die übrigen Tests (z. B. `src/favoriten.rs:94`) einen eigenen
Unterordner unter `std::env::temp_dir()` verwenden, eindeutig über
Prozess-ID und eine laufende Nummer, am Testende aufgeräumt:

```rust
fn testverzeichnis(marke: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static ZAEHLER: AtomicU32 = AtomicU32::new(0);
    let n = ZAEHLER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("vag-{marke}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
```

(Ein Test, der `testverzeichnis` aufruft, räumt seinen Ordner am Ende nicht
zwingend selbst auf — anders als `VAG_DATA_DIR`-Tests, die denselben festen
Pfad wiederverwenden, ist hier jeder Aufruf schon eindeutig; ein
verbleibender Ordner unter `std::env::temp_dir()` stört spätere Läufe
nicht.)

Ein winziges SQLite-Fixture im Test (per `rusqlite::Connection::open(&pfad)`
in dieses Verzeichnis) mit genau den vier Pflichttabellen, leer:

```rust
fn fixture(dir: &Path) -> PathBuf {
    let pfad = dir.join("katalog.sqlite3");
    let con = rusqlite::Connection::open(&pfad).unwrap();
    con.execute_batch(
        "CREATE TABLE zeile (id INTEGER PRIMARY KEY, export_id INTEGER, abschnitt TEXT, nummer TEXT, kennung TEXT, rohtext TEXT, felder TEXT);
         CREATE TABLE export (id INTEGER PRIMARY KEY, datei TEXT, bereich TEXT, name TEXT, format TEXT, datensatz_id TEXT);
         CREATE TABLE rod_status (export_id INTEGER, abschnitt TEXT, status TEXT, belege TEXT);
         CREATE VIRTUAL TABLE suche USING fts5(rohtext, content='zeile', content_rowid='id');",
    ).unwrap();
    pfad
}

#[test]
fn registriert_katalog_als_nur_lokale_manual_quelle() {
    let dir = testverzeichnis("katalog");
    let pfad = fixture(&dir);
    let db = Db::im_speicher().unwrap();
    let id = db.katalog_registrieren(&pfad, "Testdaten-Diagnosekatalog").unwrap();
    let q = db.quellen().unwrap().into_iter().find(|q| q.id == id).unwrap();
    assert_eq!(q.art, QuellArt::Manual);
    assert_eq!(q.import, Importart::Katalog);
    assert!(q.nur_lokal);
    assert_eq!(q.herkunft, pfad.display().to_string());
}
```

- [ ] **Step 2: Test laufen lassen, Fehlschlag bestätigen**

Run: `cargo test --lib registriert_katalog_als_nur_lokale_manual_quelle`
Expected: FAIL — `katalog_registrieren` existiert nicht.

- [ ] **Step 3: `Db::katalog_registrieren` implementieren**

```rust
pub fn katalog_registrieren(&self, pfad: &Path, name: &str) -> Result<i64> {
    let con = Connection::open_with_flags(pfad, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| crate::tr!("{a} öffnen", a = pfad.display()))?;
    for tabelle in ["zeile", "export", "rod_status", "suche"] {
        let vorhanden: i64 = con.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = ?1", [tabelle], |r| r.get(0))?;
        if vorhanden == 0 {
            bail!(crate::tr!("{a} ist kein ECUWerkbank-Diagnosekatalog (Tabelle „{b}“ fehlt).", a = pfad.display(), b = tabelle));
        }
    }
    let id = self.quelle_fuer_import(QuellArt::Manual, Importart::Katalog, name, "", &crate::tr!("nur lokal, nicht weitergeben"), &pfad.display().to_string())?;
    self.con.execute("UPDATE data_source SET local_only = 1 WHERE id = ?1", params![id])?;
    Ok(id)
}
```

Datei-Modul-Doku (Kopfkommentar) erklärt kurz: nie kopieren, schreibgeschützt,
`local_only` immer erzwungen.

- [ ] **Step 4: Test laufen lassen, Erfolg bestätigen**

Run: `cargo test --lib registriert_katalog_als_nur_lokale_manual_quelle`
Expected: PASS

- [ ] **Step 5: Zweiter Test — verschobene Datei ersetzt, statt zu verdoppeln**

```rust
#[test]
fn erneute_registrierung_mit_gleichem_namen_ersetzt_statt_verdoppelt() {
    let dir = testverzeichnis("katalog");
    let alt = fixture(&dir);
    let db = Db::im_speicher().unwrap();
    let id1 = db.katalog_registrieren(&alt, "Testdaten-Diagnosekatalog").unwrap();
    let neu_ort = dir.join("verschoben").join("katalog.sqlite3");
    std::fs::create_dir_all(neu_ort.parent().unwrap()).unwrap();
    std::fs::rename(&alt, &neu_ort).unwrap();
    let id2 = db.katalog_registrieren(&neu_ort, "Testdaten-Diagnosekatalog").unwrap();
    assert_eq!(id1, id2);
    let q = db.quellen().unwrap();
    assert_eq!(q.iter().filter(|q| q.import == Importart::Katalog).count(), 1);
    assert_eq!(q.iter().find(|q| q.id == id2).unwrap().herkunft, neu_ort.display().to_string());
}
```

Watch it fail first (Run: `cargo test --lib erneute_registrierung_mit_gleichem_namen_ersetzt_statt_verdoppelt`, erwartet: schlägt fehl, falls Schritt 3 die `quelle_fuer_import`-Ersetzungslogik noch nicht richtig nutzt — sollte bei korrekter Implementierung aus Schritt 3 direkt bestehen, da `quelle_fuer_import` das Ersetzen schon nach `source_type`+`source_name` erledigt; lief der Test zuerst grün, ist das kein TDD-Verstoß, sondern ein Beleg dafür, dass Schritt 3 den vorhandenen Mechanismus schon richtig nutzt — in dem Fall trotzdem Step 2 oben zuerst scheitern lassen, wie spezifiziert).

- [ ] **Step 6: Dritter Test — ungültige Datei klar abgelehnt**

```rust
#[test]
fn lehnt_datei_ohne_katalog_tabellen_ab() {
    let dir = testverzeichnis("katalog");
    let pfad = dir.join("leer.sqlite3");
    rusqlite::Connection::open(&pfad).unwrap();
    let db = Db::im_speicher().unwrap();
    let e = db.katalog_registrieren(&pfad, "x").unwrap_err();
    assert!(format!("{e:#}").contains("zeile"));
}
```

- [ ] **Step 7: Alle drei Tests grün, dann Commit**

Run: `cargo test --lib katalog_extern`
Expected: 3 passed

```bash
git add src/db/katalog_extern.rs src/db/mod.rs
git commit -m "db: externen Diagnosekatalog registrieren, ohne ihn zu kopieren"
```

---

## Task 3: Registrierung in der GUI + Anzeige in der Quellen-Liste

**Files:**
- Modify: `src/bin/gui/datenbank_tab.rs` (Quellen-Grid ca. Zeile 328-375; neuer Block danach)
- Test: `src/bin/gui/datenbank_tab.rs` oder ein neuer kleiner, UI-loser Test in `src/db/katalog_extern.rs` für die Live-Zeilenzahl (siehe Step 2)

**Interfaces:**
- Consumes: `Db::katalog_registrieren` (Task 2), `Quelle{id, art, name, import, nur_lokal, herkunft, ...}` (`src/db/mod.rs:165`).
- Produces: `katalog_extern::zeilenzahl(pfad: &Path) -> Result<u64>` (live `SELECT COUNT(*) FROM zeile`), genutzt auch von Task 4/5.

- [ ] **Step 1: Knopf „🔗 Externen Katalog registrieren…" direkt unter dem Quellen-Grid (nach Zeile ~375, vor „Inhalt ansehen und bearbeiten")**

```rust
ui.horizontal_wrapped(|ui| {
    if ui.button(tr!("🔗 Externen Katalog registrieren…")).on_hover_text(tr!("Öffnet eine externe ECUWerkbank-Diagnosekatalog-Datei (.sqlite3) schreibgeschützt — die Daten bleiben dort, nur ein Zeiger wird gespeichert.")).clicked() {
        if let Some(p) = rfd::FileDialog::new().add_filter(tr!("Diagnosekatalog"), &["sqlite3", "sqlite", "db"]).pick_file() {
            let name = p.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            self.dbs.katalog_name_vorschlag = name;
            self.dbs.katalog_pfad_vorschlag = Some(p);
        }
    }
});
if let Some(p) = self.dbs.katalog_pfad_vorschlag.clone() {
    ui.horizontal_wrapped(|ui| {
        ui.label(tr!("Name:"));
        ui.add(egui::TextEdit::singleline(&mut self.dbs.katalog_name_vorschlag).desired_width(220.0));
        if ui.button(tr!("Registrieren")).clicked() {
            let name = self.dbs.katalog_name_vorschlag.clone();
            self.status = match mit_db(|d| d.katalog_registrieren(&p, &name)) {
                Ok(_) => tr!("Katalog registriert."),
                Err(e) => format!("{e:#}"),
            };
            self.dbs.katalog_pfad_vorschlag = None;
            self.dbs_zaehler_neu();
        }
        if ui.button(tr!("Abbrechen")).clicked() {
            self.dbs.katalog_pfad_vorschlag = None;
        }
    });
}
```

Zwei neue Felder in der `DbZustand`/`self.dbs`-Struktur (dort, wo die
übrigen `dbs.*`-Felder stehen): `katalog_pfad_vorschlag: Option<PathBuf>`,
`katalog_name_vorschlag: String`.

- [ ] **Step 2: Quellen-Grid-Zeile für eine Katalog-Quelle anpassen (Zeile 339, 346)**

Art-Spalte: `if q.import == db::Importart::Katalog { ui.monospace("KATALOG") } else { ui.monospace(q.art.text()) }`.
Einträge-Spalte: für `q.import == Importart::Katalog`, `katalog_extern::zeilenzahl(Path::new(&q.herkunft))` aufrufen (Fehler → `tr!("nicht erreichbar")` statt Absturz, da die Datei verschoben/fehlend sein kann) statt `q.zeilen.to_string()`.

`katalog_extern::zeilenzahl`:
```rust
pub fn zeilenzahl(pfad: &Path) -> Result<u64> {
    let con = Connection::open_with_flags(pfad, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    Ok(con.query_row("SELECT COUNT(*) FROM zeile", [], |r| r.get::<_, i64>(0))? as u64)
}
```
— kein Hintergrundauftrag nötig, läuft nur beim Zeichnen der Quellen-Liste (max. alle 2 s, siehe bestehende `uebersicht`-Drosselung Zeile 309); bei einer 6-Mio.-Zeilen-Tabelle ist `COUNT(*)` auf einer schreibgeschützten lokalen Datei schnell genug für diesen Takt — falls ein Test mit der echten Datei etwas anderes zeigt, hier nachbessern.

- [ ] **Step 3: Test für `zeilenzahl`**

```rust
#[test]
fn zeilenzahl_zaehlt_echte_tabelle() {
    let dir = testverzeichnis("katalog");
    let pfad = fixture(&dir); // aus Task 2
    let con = rusqlite::Connection::open(&pfad).unwrap();
    con.execute("INSERT INTO zeile (export_id, abschnitt, nummer, kennung, rohtext, felder) VALUES (1,'A','1','K','Text','[]')", []).unwrap();
    assert_eq!(zeilenzahl(&pfad).unwrap(), 1);
}
```

Watch it fail (Funktion fehlt), dann implementieren, dann grün.

- [ ] **Step 4: `cargo test --bin ecu-werkbank-gui` und `cargo test --lib` grün, Commit**

```bash
git add src/bin/gui/datenbank_tab.rs src/db/katalog_extern.rs
git commit -m "gui: externen Katalog registrieren, Quellen-Liste zeigt ihn passend an"
```

---

## Task 4: Katalog durchsuchen — Keyset-Paginierung und Filter

**Files:**
- Modify: `src/db/katalog_extern.rs`
- Test: gleiche Datei

**Interfaces:**
- Consumes: nichts Neues aus anderen Tasks.
- Produces:
  ```rust
  #[derive(Debug, Clone, Default)]
  pub struct KatalogFilter { pub freitext: String, pub datei: String, pub kennung: String, pub abschnitt: String, pub status: String }
  #[derive(Debug, Clone)]
  pub struct KatalogZeile { pub id: i64, pub export_id: i64, pub abschnitt: String, pub nummer: String, pub kennung: String, pub rohtext: String }
  pub fn suche(pfad: &Path, filter: &KatalogFilter, nach_id: i64, grenze: u32) -> Result<Vec<KatalogZeile>>;
  ```
  Genutzt von Task 5 (GUI).

- [ ] **Step 1: Fixture um Inhalt erweitern und fehlschlagenden Test für Keyset-Paginierung schreiben**

Fixture-Helfer (gemeinsam mit Task 2/3 nutzbar — in `#[cfg(test)]` an den
Dateianfang der Testmodule ziehen, nicht duplizieren) bekommt einen
Parameter für Testzeilen:

```rust
#[test]
fn suche_paginiert_per_keyset_ohne_offset() {
    let dir = testverzeichnis("katalog");
    let pfad = fixture_mit_zeilen(&dir, &[
        (1, "FFMUX", "1", "020969", "erste"),
        (1, "FFMUX", "2", "019512", "zweite"),
        (1, "FFMUX", "3", "018288", "dritte"),
    ]);
    let filter = KatalogFilter::default();
    let seite1 = suche(&pfad, &filter, 0, 2).unwrap();
    assert_eq!(seite1.iter().map(|z| &z.kennung).collect::<Vec<_>>(), vec!["020969", "019512"]);
    let seite2 = suche(&pfad, &filter, seite1.last().unwrap().id, 2).unwrap();
    assert_eq!(seite2.iter().map(|z| &z.kennung).collect::<Vec<_>>(), vec!["018288"]);
}
```

- [ ] **Step 2: Fehlschlag bestätigen, dann `suche` implementieren**

```rust
pub fn suche(pfad: &Path, filter: &KatalogFilter, nach_id: i64, grenze: u32) -> Result<Vec<KatalogZeile>> {
    let con = Connection::open_with_flags(pfad, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    let mut sql = String::from(
        "SELECT z.id, z.export_id, z.abschnitt, z.nummer, z.kennung, z.rohtext FROM zeile z"
    );
    let mut bedingungen = vec!["z.id > ?1".to_string()];
    let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(nach_id)];
    if !filter.freitext.is_empty() {
        sql.push_str(" JOIN suche s ON s.rowid = z.id");
        bedingungen.push(format!("s.rohtext MATCH ?{}", args.len() + 1));
        args.push(Box::new(filter.freitext.clone()));
    }
    if !filter.datei.is_empty() {
        sql.push_str(" JOIN export e ON e.id = z.export_id");
        bedingungen.push(format!("e.datei = ?{}", args.len() + 1));
        args.push(Box::new(filter.datei.clone()));
    }
    if !filter.kennung.is_empty() {
        bedingungen.push(format!("z.kennung = ?{}", args.len() + 1));
        args.push(Box::new(filter.kennung.clone()));
    }
    if !filter.abschnitt.is_empty() {
        bedingungen.push(format!("z.abschnitt = ?{}", args.len() + 1));
        args.push(Box::new(filter.abschnitt.clone()));
    }
    if !filter.status.is_empty() {
        sql.push_str(" JOIN rod_status rs ON rs.export_id = z.export_id AND rs.abschnitt = z.abschnitt");
        bedingungen.push(format!("rs.status = ?{}", args.len() + 1));
        args.push(Box::new(filter.status.clone()));
    }
    sql.push_str(&format!(" WHERE {} ORDER BY z.id LIMIT {}", bedingungen.join(" AND "), grenze));
    let mut st = con.prepare(&sql)?;
    let params: Vec<&dyn rusqlite::ToSql> = args.iter().map(|b| b.as_ref()).collect();
    let v = st.query_map(params.as_slice(), |r| Ok(KatalogZeile { id: r.get(0)?, export_id: r.get(1)?, abschnitt: r.get(2)?, nummer: r.get(3)?, kennung: r.get(4)?, rohtext: r.get(5)? }))?.collect::<rusqlite::Result<_>>()?;
    Ok(v)
}
```

Genaue Query-Bau-Technik (String-Verkettung der `JOIN`/`WHERE`-Teile) ist
ein Vorschlag, kein Zwang — jede Umsetzung, die dieselben Filter korrekt
UND-verknüpft und per `id > ?` statt `OFFSET` paginiert, erfüllt den Test.

- [ ] **Step 3: Test grün**

Run: `cargo test --lib suche_paginiert_per_keyset_ohne_offset`
Expected: PASS

- [ ] **Step 4: Je ein Test für Datei-, Kennung-, Abschnitt-, Status-Filter und für Freitext (FTS5-`MATCH`)**

Je ein kleiner Test mit zwei-drei Fixture-Zeilen, die sich nur im
gefilterten Feld unterscheiden — beweist, dass der Filter tatsächlich
einschränkt, nicht nur, dass die Funktion nicht abstürzt.

- [ ] **Step 5: Alle Tests grün, Commit**

```bash
git add src/db/katalog_extern.rs
git commit -m "db: externen Katalog nach Datei/Kennung/Abschnitt/Status/Freitext durchsuchen, Keyset-Paginierung"
```

---

## Task 5: Katalog-Suche/-Ansicht in der GUI

**Files:**
- Modify: `src/bin/gui/datenbank_tab.rs` (neuer Abschnitt, Vorlage: „📚 Textkatalog durchsuchen", Zeile 474-504)
- Modify: `src/db/katalog_extern.rs` (`zeile_details`, `export_details` — siehe unten)

**Interfaces:**
- Consumes: `katalog_extern::suche`/`KatalogFilter`/`KatalogZeile` (Task 4), `katalog_extern::zeilenzahl` (Task 3).
- Produces:
  ```rust
  pub struct KatalogExportDetails { pub export: (i64, String, String, String, String, String), pub zeilen: Vec<KatalogZeile>, pub status: Vec<(String, String)>, pub aliase: Vec<String> }
  pub fn export_details(pfad: &Path, export_id: i64) -> Result<KatalogExportDetails>;
  ```

- [ ] **Step 1: Fehlschlagenden Test für `export_details` schreiben**

Fixture mit einem `export`-Datensatz, zwei `zeile`-Zeilen, einer
`rod_status`-Zeile und einem `rod_alias`-Eintrag, die auf ihn zeigen:

```rust
#[test]
fn export_details_liefert_zeilen_status_und_aliase() {
    let dir = testverzeichnis("katalog");
    let pfad = fixture(&dir);
    let con = rusqlite::Connection::open(&pfad).unwrap();
    con.execute_batch(
        "CREATE TABLE rod_alias (alias TEXT, ziel_export_id INTEGER);
         INSERT INTO export (id, datei, bereich, name, format, datensatz_id) VALUES (1, 'FFMUX.csv', '.', 'FFMUX', 'ROD-Stapelexport', '5');
         INSERT INTO zeile (export_id, abschnitt, nummer, kennung, rohtext, felder) VALUES (1,'FFMUX','5','98291','Text','[]');
         INSERT INTO rod_status (export_id, abschnitt, status, belege) VALUES (1,'FFMUX','Klartext vorhanden','{}');
         INSERT INTO rod_alias (alias, ziel_export_id) VALUES ('FFMUX.rod', 1);"
    ).unwrap();
    let d = export_details(&pfad, 1).unwrap();
    assert_eq!(d.zeilen.len(), 1);
    assert_eq!(d.status, vec![("FFMUX".to_string(), "Klartext vorhanden".to_string())]);
    assert_eq!(d.aliase, vec!["FFMUX.rod".to_string()]);
}
```

- [ ] **Step 2: Fehlschlag bestätigen, dann implementieren**

Drei einfache `SELECT`-Abfragen nach `export_id`. Keine Paginierung nötig
(ein einzelner `export`-Datensatz hat laut Recherche nie mehr als ein paar
hundert `zeile`-Einträge, nicht Millionen — das betrifft nur die globale
Katalogsuche aus Task 4).

- [ ] **Step 3: Test grün**

- [ ] **Step 4: Fehlschlagenden Test für die automatische Klartext/Einheit-Auflösung (`katalogbezug`-View) schreiben**

```rust
#[test]
fn katalogbezug_liefert_klartext_und_einheit_mit_trefferquote() {
    let dir = testverzeichnis("katalog");
    let pfad = fixture_mit_katalogbezug(&dir); // neuer Fixture-Helfer: export "RF" mit zeile(abschnitt="FFMUX", nummer="5", felder-JSON mit Feld 12 = "98291", Feld 8 = "9"), export "TTText-DRV" mit zeile(kennung="098291", rohtext="Spannung Klemme 30"), export "Unit-DRV" mit zeile(kennung="9", rohtext="V"), dazu eine katalogregel (export_id=RF, abschnitt=FFMUX, feld=12, ziel_export_id=TTText-DRV, werte=20813, treffer=20813) und eine zweite für Feld 8 → Unit-DRV
    let treffer = katalog_extern::katalogbezug(&pfad, /* export_id von RF */ 1, "FFMUX", "5").unwrap();
    let feld12 = treffer.iter().find(|t| t.feld == 12).unwrap();
    assert_eq!(feld12.klartext, "Spannung Klemme 30");
    assert_eq!(feld12.trefferquote, (20813, 20813));
    let feld8 = treffer.iter().find(|t| t.feld == 8).unwrap();
    assert_eq!(feld8.klartext, "V");
}
```

`KatalogBezugTreffer { pub feld: i64, pub klartext: String, pub trefferquote: (i64, i64) }`.
Numerischer Kennung-Abgleich muss führende Nullen ignorieren (`98291` aus
dem Feldwert gegen `098291` aus `zeile.kennung` der Zieltabelle) —
`CAST(... AS INTEGER)`-Vergleich in SQL, oder in Rust nach dem Lesen
parsen; beides erfüllt den Test, solange führende Nullen keinen
Unterschied machen.

- [ ] **Step 5: Fehlschlag bestätigen, dann implementieren, Test grün**

Eine Abfrage über `katalogregel`/`katalogtreffer`/`zeile`/`export` (die im
externen Katalog schon vorhandene View `katalogbezug` kann als Vorlage
dienen, ist aber nicht zwingend direkt nutzbar — sie setzt eine bestimmte
`kopfzeile`/`rohspalte`-JSON-Struktur in `export` voraus, die das Fixture
oben vereinfacht; gegen die **echte** Datei in Task 9 verifizieren, ob die
View direkt wiederverwendet werden kann oder die eigene Abfrage nötig
bleibt).

- [ ] **Step 6: GUI-Abschnitt „🗂 Externen Diagnosekatalog durchsuchen" (nur sichtbar, wenn eine `Importart::Katalog`-Quelle registriert ist) nach dem Textkatalog-Block (nach Zeile 504)**

Layout nach Vorbild des Textkatalog-Blocks: Freitext-Feld + vier
Filterfelder (Datei/Kennung/Abschnitt/Status als `ComboBox` mit den drei
bekannten Status-Werten plus „alle"), „Suchen"-Knopf, Ergebnisliste
(`egui::ScrollArea`, max. 300 Zeilen wie der Textkatalog-Block), „weiter"-
Knopf der `nach_id` auf die letzte angezeigte `id` setzt (Keyset). Klick
auf eine Zeile öffnet `export_details` für ihre `export_id` in einem
Detailbereich darunter: Abschnitte mit Status (offen/vorhanden), Aliase,
und je Zeile — über `katalogbezug` (Step 4/5) — **nur als Hinweis, nie als
sicherer Wert**, der aufgelöste Klartext mit seiner Trefferquote
(„{treffer} von {werte}"), sofern vorhanden.

- [ ] **Step 7: `cargo test --lib` und `cargo test --bin ecu-werkbank-gui` grün, Commit**

```bash
git add src/bin/gui/datenbank_tab.rs src/db/katalog_extern.rs
git commit -m "gui: externen Diagnosekatalog durchsuchen und eine ROD-Fassung ansehen"
```

---

## Task 6: ZIP-Import in „Datei importieren…" erkennen

**Files:**
- Modify: `src/bin/gui/datenbank_tab.rs` (`db_dateien_importieren`, Zeile 172; Dateifilter Zeile 416-419)
- Modify: `src/bin/gui.rs` oder wo `App`-Felder für eine Warteschlange am sinnvollsten liegen (siehe Step 3)
- Test: reiner Logik-Test ohne GUI für die Mixed-Selection-Erkennung (siehe Step 1)

**Interfaces:**
- Consumes: `ecu_werkbank::datensicherung::inhalt` (`src/datensicherung.rs:623`), `App::sicherung_ansehen` (`src/bin/gui/fahrzeuge.rs:348`, `pub(super)`).
- Produces: `fn zip_auswahl_art(dateien: &[PathBuf]) -> ZipAuswahl` mit `enum ZipAuswahl { KeineZip, NurZip(Vec<PathBuf>), Gemischt }` — reine, GUI-lose Funktion, einfach zu testen.

- [ ] **Step 1: Fehlschlagenden Test für `zip_auswahl_art` schreiben**

```rust
#[test]
fn erkennt_reine_zip_gemischte_und_keine_zip_auswahl() {
    let zip = |n: &str| PathBuf::from(n).with_extension("zip");
    let other = |n: &str| PathBuf::from(n).with_extension("toml");
    assert_eq!(zip_auswahl_art(&[other("a")]), ZipAuswahl::KeineZip);
    assert!(matches!(zip_auswahl_art(&[zip("a"), zip("b")]), ZipAuswahl::NurZip(v) if v.len() == 2));
    assert_eq!(zip_auswahl_art(&[zip("a"), other("b")]), ZipAuswahl::Gemischt);
}
```

(`ZipAuswahl` braucht `PartialEq`/`Debug` für den ersten Vergleich, oder
den ersten Fall ebenfalls per `matches!` prüfen.)

- [ ] **Step 2: Fehlschlag bestätigen, dann implementieren**

Endungsvergleich ohne Groß-/Kleinschreibung (`.extension().and_then(|e|
e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("zip"))`).

- [ ] **Step 3: In `db_dateien_importieren` einhängen (Anfang der Funktion, vor Zeile 176)**

```rust
match zip_auswahl_art(&dateien) {
    ZipAuswahl::Gemischt => {
        self.status = tr!("ZIP-Sicherungen bitte einzeln auswählen, nicht zusammen mit anderen Dateien.");
        return;
    }
    ZipAuswahl::NurZip(mut zips) => {
        self.tab = Tab::Datenbank;
        let erstes = zips.remove(0);
        self.dbs.zip_warteschlange = zips;
        self.sicherung_ansehen(erstes);
        return;
    }
    ZipAuswahl::KeineZip => {}
}
```

Neues Feld `zip_warteschlange: Vec<PathBuf>` in `self.dbs` (`DbZustand`).
Dateifilter (Zeile 416-419) bekommt `"zip"` zusätzlich zu den bestehenden
Endungen, damit der Dialog ZIPs überhaupt anzeigt.

- [ ] **Step 4: Warteschlange abarbeiten, wenn die aktuelle ZIP-Ansicht geschlossen wird**

In `fahrzeuge.rs`s `ui_sicherung_inhalt` (wird in Task 7 ohnehin
angefasst): wenn „✖ schließen" geklickt wird UND `self.dbs.zip_warteschlange`
nicht leer ist, statt nur `self.ds_inhalt = None` zu setzen, das erste
Element der Warteschlange entfernen und `self.sicherung_ansehen(naechste)`
aufrufen.

- [ ] **Step 5: `cargo test --lib`/`--bin ecu-werkbank-gui` grün, Commit**

```bash
git add src/bin/gui/datenbank_tab.rs src/bin/gui/fahrzeuge.rs
git commit -m "gui: ECUWerkbank-Sicherungs-ZIPs über Datei importieren erkennen"
```

---

## Task 7: Sicherungsbrowser — Mehrfachauswahl und Versions-Vorauswahl

**Files:**
- Modify: `src/bin/gui/fahrzeuge.rs` (`ui_sicherung_inhalt`, Zeile 363-472; `fn` → `pub(super) fn`)
- Test: ein reiner Logik-Test für die Versions-Vorauswahl (siehe Step 1), kein GUI-Test nötig

**Interfaces:**
- Consumes: `ecu_werkbank::update::version_teile(&str) -> Option<(u32,u32,u32)>` (`src/update.rs:133`), `ds::QuellStand` (`Neu`/`Konflikt(Quelle)`/`Gleich`, aus `src/db/umzug.rs`).
- Produces: `fn aktuelle_version_vorauswahl<'a>(quellen: &'a [ds::QuelleEintrag]) -> Vec<&'a ds::QuelleEintrag>` (oder der tatsächliche Typ der Liste, wie `inh.quellen` ihn liefert — Typ an Ort und Stelle aus `fahrzeuge.rs` übernehmen) — wählt je Namensgruppe aus den `Neu`-Einträgen den mit der höchsten Version.

- [ ] **Step 1: Fehlschlagenden Test für die Versions-Vorauswahl schreiben**

Den echten Typ der Quellen-Liste (`inh.quellen: Option<Vec<T>>` aus
`ecu_werkbank::datensicherung::SicherungsInhalt`) in `src/datensicherung.rs`
nachschlagen und im Test exakt diesen Typ mit zwei-drei Exemplaren gleichen
Namens, unterschiedlicher Version bauen (z. B. über
`ecu_werkbank::db::umzug::QuellStand`/die Quelle aus `db::Quelle`, wie sie
dieser Typ hält). Erwartung: Version „4" wird vor „3" vorausgewählt; ein
nicht parsbares Versionspaar wählt nichts aus (leere Liste für diese
Gruppe).

- [ ] **Step 2: Fehlschlag bestätigen, dann implementieren**

Gruppieren nach `name`, je Gruppe nur `Neu`-Einträge betrachten (nie
`Konflikt`/`Gleich` — die werden nie automatisch vorausgewählt, siehe
Design), Version zuerst mit `version_teile` vergleichen, sonst als
reine Dezimalzahl (`str::parse::<u64>`), sonst keine Vorauswahl für diese
Gruppe.

- [ ] **Step 3: Test grün**

- [ ] **Step 4: In `ui_sicherung_inhalt` einbauen — Checkbox je Quelle + Sammel-Übernahme-Knopf**

Zustand: neues Feld `self.ds_auswahl: std::collections::HashSet<i64>`
(Quellen-`id`), beim ersten Rendern einer neuen `ds_inhalt`-Ansicht mit dem
Ergebnis von `aktuelle_version_vorauswahl` vorbelegt. Je Zeile (Ersatz für
die bestehenden Einzel-„↩ übernehmen"/„⇄ ersetzen"-Knöpfe, Zeile 427-443):
Checkbox (nur für `Neu`/`Konflikt`, nicht für `Gleich`), dahinter weiter
die bestehende einzelne Aktion (nicht entfernen — manche Nutzer wollen
weiter gezielt eine einzelne Quelle sofort übernehmen). Zusätzlich ein
Knopf „Ausgewählte übernehmen ({n})" unterhalb der Liste: verarbeitet die
Checkbox-Auswahl nacheinander — beim Klick wird nur die erste
noch nicht übernommene ausgewählte Quelle an `sicherung_quelle_uebernehmen`
übergeben; `datensicherung_tick` (bereits vorhanden) bekommt nach
erfolgreichem Abschluss eines Auftrags die nächste ausgewählte `id`
(`self.ds_auswahl` minus bereits erledigte) automatisch angestoßen — am
einfachsten über ein neues Feld `self.ds_auswahl_rest: Vec<i64>`, das bei
jedem Tick, wenn `ds_quelle_job` gerade frei wurde und `ds_auswahl_rest`
nicht leer ist, das nächste Element nimmt.

- [ ] **Step 5: `cargo test --lib`/`--bin ecu-werkbank-gui` grün, Commit**

```bash
git add src/bin/gui/fahrzeuge.rs
git commit -m "gui: Sicherungsbrowser mit Mehrfachauswahl und Vorauswahl der aktuellen Version"
```

---

## Task 8: ASAM-Resolver um den externen Katalog erweitern

**Files:**
- Modify: `src/db/asam_katalog.rs` (`Db::asam_katalog_kandidaten`, Zeile 227-318)
- Create (oder in `katalog_extern.rs` ergänzen): Helfer zum Lesen externer Kandidaten
- Test: `src/db/asam_katalog.rs`

**Interfaces:**
- Consumes: `katalog_extern`-Modul (Task 2/4), registrierte Katalog-Quelle über `Db::quellen()` gefiltert auf `import == Importart::Katalog`.
- Produces: `katalog_extern::externe_asam_kandidaten(pfad: &Path, quelle_id: i64, quelle: &str, quelle_version: &str, basisname: &str) -> Result<Vec<AsamKandidat>>` — liefert `AsamKandidat`-Werte direkt (kein neuer Typ, siehe Design-Korrektur unten).

**Design-Präzisierung aus der echten Katalogdatei (per Python/sqlite3
geprüft, nicht geraten):**
- `AsamKandidat.asam_kennung` kommt NICHT aus `export.name` (das ist nur
  der Dateiname ohne Endung, z. B. „TTText2-DRV"), sondern aus dem
  JSON-Feld `"ASAM-Kennung"` in `rod_status.belege` — real geprüft: sowohl
  `TTText-DRV` (`datensatz_id "361645"`) als auch `TTText2-DRV`
  (`datensatz_id "53922933"`) tragen dort `"ASAM-Kennung":"TTText"`. Fehlt
  das Feld für einen `export_id` (keine `rod_status`-Zeile, oder JSON ohne
  dieses Feld), bleibt `asam_kennung` leer — wie beim lokalen Resolver
  zählt eine leere Kennung nie automatisch als Treffer.
- Sowohl `AsamKandidat.sammlung` als auch `AsamKandidat.datensatz_id`
  bekommen `export.datensatz_id` — der externe Katalog hat keine zweite,
  von der lokalen „Sammlung" (einer ASAM-Versions-artigen Zeichenkette)
  unabhängige Kennzahl. Das ist bewusst **kein** Äquivalent zur lokalen
  „Sammlung": der bestehende Versions-Einengungsschritt (`k.sammlung ==
  z.version`) wird dadurch bei externen Kandidaten so gut wie nie greifen
  (unterschiedliche Formate, `z.version` ist eine ASAM-Versionszeichenkette,
  `export.datensatz_id` eine interne Installations-ID) — das ist
  **beabsichtigt und sicher**: zwei externe Kandidaten mit derselben
  `asam_kennung` (wie TTText-DRV/TTText2-DRV) bleiben dann `Mehrdeutig`
  und laufen über die bestehende manuelle Bestätigung/Fingerprint-Prüfung
  — nie eine stillschweigende Annahme.
- `vorhanden`/`offen`: aus allen `rod_status`-Zeilen desselben `export_id`
  ableiten — `status IN ('Klartext vorhanden','Klartext im Export
  vorhanden')` → `vorhanden`-Liste (Abschnittsname), `status = 'Inhalt
  offen'` → `offen`-Liste.
- Namensauflösung (Basisname → Kandidat): erst `rod_alias.alias =
  basisname` → `ziel_export_id`; kein Treffer → `export.name =
  basisname.strip_suffix(".rod").unwrap_or(basisname)` (derselbe
  „Ersatzbeleg ohne .rod-Endung"-Gedanke wie beim lokalen Resolver).

- [ ] **Step 1: Fehlschlagenden Test für `externe_asam_kandidaten` schreiben**

Fixture mit zwei `export`-Zeilen (wie `TTText-DRV`/`TTText2-DRV`, gleiche
`ASAM-Kennung` im `rod_status.belege`-JSON, unterschiedliche
`datensatz_id`), je einer `rod_status`-Zeile „Klartext vorhanden" bzw.
„Inhalt offen" für Abschnitt `TXT`, und einem `rod_alias`-Eintrag, der auf
die erste zeigt:

```rust
#[test]
fn liefert_kandidat_mit_asam_kennung_aus_rod_status_und_offenem_abschnitt() {
    let dir = testverzeichnis("katalog");
    let pfad = fixture_katalogkandidaten(&dir); // neuer Fixture-Helfer: export_id 1 = "TTText-DRV" (datensatz_id "361645", rod_alias "TTText-DRV.rod", TXT "Klartext vorhanden"), export_id 2 = "TTText2-DRV" (datensatz_id "53922933", kein rod_alias, TXT "Inhalt offen"), beide mit `"ASAM-Kennung":"TTText"` im jeweiligen rod_status.belege
    let k1 = katalog_extern::externe_asam_kandidaten(&pfad, 99, "Mein Katalog", "", "TTText-DRV.rod").unwrap();
    assert_eq!(k1.len(), 1);
    assert_eq!(k1[0].asam_kennung, "TTText");
    assert_eq!(k1[0].sammlung, "361645");
    assert_eq!(k1[0].datensatz_id, "361645");
    assert_eq!(k1[0].vorhanden, vec!["TXT".to_string()]);

    // kein rod_alias für "TTText2-DRV.rod" — Fallback über den Dateinamen ohne .rod-Endung == export.name
    let k2 = katalog_extern::externe_asam_kandidaten(&pfad, 99, "Mein Katalog", "", "TTText2-DRV.rod").unwrap();
    assert_eq!(k2.len(), 1);
    assert_eq!(k2[0].offen, vec!["TXT".to_string()]);
}
```

Die eigentliche Mehrdeutigkeitsprobe (zwei *verschiedene* Basisnamen, die
beide auf Kandidaten mit `asam_kennung == "TTText"` führen, müssen beide
in der zusammengeführten Liste landen, wenn `Db::asam_katalog_kandidaten`
mit `z.name == "TTText"` aufgerufen wird) ist Step 5.

- [ ] **Step 2: Fehlschlag bestätigen, dann implementieren**

Drei Abfragen (Alias→Export, sonst Name→Export, dann `rod_status` für die
gefundene `export_id`), `rod_status.belege` mit `serde_json` parsen (ist
schon Abhängigkeit, `serde_json = "1.0.154"`), Feld `"ASAM-Kennung"`
herausziehen.

- [ ] **Step 3: Test(s) grün**

- [ ] **Step 4: In `Db::asam_katalog_kandidaten` einhängen (vor Zeile 253, `if kandidaten.is_empty()`)**

```rust
if let Some(katalog) = self.quellen()?.into_iter().find(|q| q.import == Importart::Katalog) {
    let extern_kandidaten = katalog_extern::externe_asam_kandidaten(Path::new(&katalog.herkunft), katalog.id, &katalog.name, &katalog.version, basisname)?;
    kandidaten.extend(extern_kandidaten);
}
```

Direkt nach der bestehenden `for (source_id, eintrag) in
self.asam_eintraege_fuer(basisname)?`-Schleife, **vor** dem
Leer-Check und vor dem Namens-/Versionsfilter — damit lokale und externe
Kandidaten denselben, einzigen Filter-/Mehrdeutigkeits-Durchlauf
durchlaufen, wie in der Spec entschieden. Eine fehlende/nicht erreichbare
Katalogdatei (verschoben, gelöscht) darf den Resolver nicht scheitern
lassen — `externe_asam_kandidaten` liefert bei Verbindungsfehler `Ok(vec![])`,
nicht `Err`, damit die lokale Auflösung weiter funktioniert (nur extern
nichts beisteuert).

- [ ] **Step 5: Regressionstest — Mehrdeutigkeit über zwei Basisnamen mit gleicher Kennung**

```rust
#[test]
fn asam_katalog_kandidaten_mischt_lokale_und_externe_treffer_und_bleibt_mehrdeutig_bei_gleicher_kennung() {
    // Katalog registrieren (Task 2), Fixture mit TTText-DRV/TTText2-DRV (Step 1),
    // AsamZuordnung{name: "TTText", version: "", rod: "irrelevant.rod"} — da der
    // Resolver nicht über `rod`, sondern über den schon im Katalog gefundenen
    // Dateinamen sucht, hier den tatsächlichen Aufrufweg aus Step 4 prüfen:
    // z.rod muss auf einen der beiden Basisnamen zeigen, NICHT auf "TTText" selbst
    // (das ist die Kennung, nicht der Dateiname) — ggf. diesen Test nach Lesen von
    // Step 4 auf den tatsächlichen Aufrufpfad anpassen.
}
```

Dieser letzte Test braucht beim Schreiben eine Entscheidung, die die
Planung bewusst offen lässt: läuft `asam_katalog_kandidaten` für einen
*externen* Dateinamen (`basisname` zeigt direkt auf einen externen
Kandidaten, kein lokaler Textkatalog-Eintrag mit diesem Dateinamen
vorhanden) korrekt durch, obwohl `self.asam_eintraege_fuer(basisname)`
dann eine leere lokale Liste liefert? Ja — das ist im obigen Step-4-Patch
bereits berücksichtigt (`kandidaten.extend(...)` nach der lokalen
Schleife, der anschließende `if kandidaten.is_empty()`-Check wirkt erst
danach). Der Test beweist das.

- [ ] **Step 6: `cargo test --lib` grün, Commit**

```bash
git add src/db/asam_katalog.rs src/db/katalog_extern.rs
git commit -m "db: ASAM-Resolver bezieht Treffer aus dem registrierten externen Katalog mit ein"
```

---

## Task 9: Abnahme gegen die echten Dateien

**Files:**
- Create: `src/db/katalog_extern.rs` (weitere Tests, gated) oder ein neues `tests/`-Integrationstestmodul, falls das Projekt externe Integrationstests dort sammelt (`grep -rn "mod tests" tests/ 2>/dev/null` prüfen — sonst wie die übrigen `VAG_*`-gated Tests direkt im jeweiligen Unit-Testmodul lassen)
- Modify: nichts Produktives — reine Tests

**Interfaces:**
- Consumes: alle vorherigen Tasks.
- Produces: nichts Neues — bestätigt nur, dass alles zusammen funktioniert.

- [ ] **Step 1: Skip-Helfer schreiben**

```rust
fn testdaten_ordner() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var("VAG_WERKBANK_TESTDATEN").ok()?);
    p.exists().then_some(p)
}
macro_rules! braucht_testdaten {
    () => {
        let Some(ordner) = testdaten_ordner() else {
            eprintln!("VAG_WERKBANK_TESTDATEN nicht gesetzt oder Ordner fehlt — Test übersprungen.");
            return Ok(());
        };
    };
}
```

- [ ] **Step 2: Test — externen Katalog registrieren und die vier geklärten Abnahme-Beispiele prüfen**

Ein Test (`#[test] fn echte_katalogdatei_rf_ffmux_5_und_ttext_beispiele() -> anyhow::Result<()>`),
der `ordner.join("testdaten-diagnosekatalog.sqlite3")` registriert und:
- über `katalog_extern::suche`/`export_details` den `export`-Datensatz mit
  `name = "FFMUX"`-artigem Bezug (genauer: über die `RF`-Tabellenkürzel-
  Zuordnung aus `testdaten-zusammenhaenge.md` — den `export`-Datensatz mit
  `abschnitt = 'FFMUX'`, `nummer = '5'` in `zeile` finden und sein Feld 12
  (`kennung`-Abgleich über `felder`-JSON, führende Nullen ignorierend
  gegen `TTText-DRV`) auf „Spannung Klemme 30" auflösen lässt — über
  `katalog_extern::katalogbezug` aus Task 5 Step 4/5, direkt gegen die
  echte Datei aufgerufen (nicht gegen die View `katalogbezug` der
  Katalogdatei selbst, die eine eigene `kopfzeile`/`rohspalte`-Struktur
  voraussetzt, siehe Hinweis dort),
- `TTText2-DRV`s `TXT`-Abschnitt als „Inhalt offen" zeigt,
- die ASAM-Resolver-Erweiterung aus Task 8 für `AsamZuordnung{name:
  "TTText", ...}` beide (`TTText-DRV`/`TTText2-DRV`) als `Mehrdeutig`
  liefert.

- [ ] **Step 3: Test — Paket Version 4 + Converter-Quelle übernehmen, Version 3 als Vergleich**

Test, der `ordner.join("ecu-werkbank-sicherung-diagnosequellen.zip")` über
`Db::fremde_quellen`/`quelle_uebernehmen_aus` (direkt, ohne GUI) in eine
`Db::im_speicher()`-Testdatenbank holt: „ECUWerkbank Komplettdaten VAG"
Version 4 und „Converter – Testdaten-Belege und Nachträge" übernehmen,
danach ein Gerät + einen Beleg daraus sichtbar machen (welche konkrete
Abfrage dafür die richtige ist, ergibt sich erst beim Lesen des echten
ZIP-Inhalts — hier nachschlagen, nicht raten); Version 3 separat in eine
zweite Testdatenbank laden, prüfen, dass sie nicht automatisch vor Version
4 gewählt wird (Task 7s `aktuelle_version_vorauswahl` direkt gegen die
echte Quellenliste aus dem ZIP aufrufen).

- [ ] **Step 4: Regressionstest — lokale Quellen nie in Export/HTTP-API**

Test, der nach dem Registrieren des externen Katalogs `Quelle::ist_teilbar()`
prüft UND die bestehenden Ausschlussabfragen aus `src/db/api.rs:78,86`
(`LOKALE_QUELLEN`/`TEILBAR`) direkt gegen die Testdatenbank ausführt —
die Katalog-Quelle darf in keiner der beiden Abfragen auftauchen.

- [ ] **Step 5: Mit gesetzter Umgebungsvariable lokal laufen lassen, Ergebnis im Abschlussbericht (Task 10) festhalten**

Run: `VAG_WERKBANK_TESTDATEN="logs/neu" cargo test --lib -- --nocapture`
Expected: alle vier Tests PASS (oder, wo ein Detail erst beim Lesen der
echten Datei feststeht, nach einer kleinen, durch den realen Befund
begründeten Anpassung PASS — keine erfundenen Erwartungswerte).

- [ ] **Step 6: Ohne die Variable laufen lassen (Normalfall/CI), beweisen, dass nichts rot wird**

Run: `cargo test --lib`
Expected: dieselben vier Tests laufen durch (Skip-Meldung auf stderr), kein Fehlschlag.

- [ ] **Step 7: Commit**

```bash
git add src/db/katalog_extern.rs src/db/asam_katalog.rs
git commit -m "tests: Abnahme gegen die echten ECUWerkbank-Sicherungs-/Katalogdateien (VAG_WERKBANK_TESTDATEN)"
```

---

## Task 10: Abschlussbericht

**Files:** keine (reine Chat-Nachricht am Ende, kein neues Dokument im Repo — wie im Vorbild-Design `2026-12-16-diagnosedaten-anzeige-luecken-design.md`).

- [ ] **Step 1: Vollständige Suite + Clippy**

Run: `cargo test -j 2 --lib`, `cargo test -j 2 --bin ecu-werkbank-gui`, `cargo clippy -j 2 --all-targets`
Expected: alle grün/clean.

- [ ] **Step 2: Bericht zusammenstellen**

Tabelle: welche der drei Bausteine erreichbar sind (mit GUI-Fundstelle),
welche Tests liefen (inkl. der `VAG_WERKBANK_TESTDATEN`-Tests — lokal
ausgeführt oder übersprungen, beides angeben), und eine Einschätzung, ab
wann der TOML-Direktimport (Punkt 4 der Spec, hier nicht umgesetzt)
entbehrlich wäre — basierend darauf, welche Datenarten jetzt über den
SQLite-Weg dieselben Ergebnisse liefern wie der bisherige Import, und
welche (falls welche) noch nicht.

- [ ] **Step 3: Nachricht an den Nutzer, keine Datei**
