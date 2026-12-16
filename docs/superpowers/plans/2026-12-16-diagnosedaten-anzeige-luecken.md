# Diagnosedaten-Anzeige: verbleibende Lücken schließen Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Die vier bestätigten Lücken zwischen Datenbank-Import und Anzeige
schließen (Fehlerbericht ohne Alternativtexte/Kombinationen, moderne
UDS-Anpassung ohne Kanalname, Codier-Vergleich ohne DB-Namen, CAN-ID fließt
nicht in die Diagnoseadress-Auflösung ein), je mit Regressionstest.

**Architecture:** Vier unabhängig testbare Ergänzungen an bestehenden,
bereits funktionierenden Auflösungspfaden. Keine neue Abstraktion, keine
Änderung an Schreibfunktionen. Aufgabe 1 liefert eine neue, eigenständige
DB-Funktion, die Aufgabe 2 als Baustein nutzt; Aufgabe 3 und 4 sind
unabhängig.

**Tech Stack:** Rust, rusqlite, egui (GUI), bestehende Testinfrastruktur
(`Db::im_speicher()`, `VAG_DATA_DIR`-Überschreibung, `Backend::Demo`).

**Spec:** `docs/superpowers/specs/2026-12-16-diagnosedaten-anzeige-luecken-design.md`

## Global Constraints

- cargo liegt unter `~/.cargo/bin/cargo`, nicht im PATH — jeder Cargo-Aufruf
  als `~/.cargo/bin/cargo … -j 2`.
- Keine echten VAG-Kennungen in Testdaten — nur erfundene Werte im
  `DEMO_*`-Stil.
- Tests laufen nie gegen den echten Datenordner — `Db::im_speicher()` oder
  `VAG_DATA_DIR`-Überschreibung auf ein Temp-Verzeichnis (bestehendes Muster,
  z. B. `src/report.rs`-Test `abdeckung_und_nachholen_im_simulator`).
- Keine Änderung an Schreibfunktionen oder bestehenden Freigaben
  (`rechte::Aktion`).
- Keine Änderung an Pfaden außerhalb der vier Lücken.
- Volle Suite (`cargo test -j 2`) und Clippy
  (`cargo clippy -j 2 --all-targets -- -D warnings`) am Ende grün.

## Review Focus

1. Lücke 4: `can_tx` passt zu zwei verschiedenen Adressen derselben
   Teilenummer (mehrdeutig) — darf nie eine Adresse erfinden.
2. Lücke 4: `can_tx` passt, aber zu einer anderen Teilenummer — darf diese
   nicht fälschlich zurückgeben.
3. Lücke 2: Keine passende Adresse ermittelbar (z. B. Fahrzeug-Datenbank
   fehlt) — Anzeige bleibt wie heute (kein Name), kein Absturz.
4. Lücke 1: TP-2.0-Fehler bekommen nie eine Fehlerkombination (nur UDS mit
   bekannter Fehlerart, siehe `src/db/diagnosedaten.rs:218-222`) — auch
   wenn ein Alternativtext zufällig wie ein UDS-Code aussieht.
5. Lücke 3: `n.address` ist `None` (ältere Sicherung ohne Adresse) —
   Verhalten bleibt wie heute (nur lokale Labels, kein Absturz).

Jede Zeile bekommt unten einen Test in der jeweils zuständigen Aufgabe.

---

### Task 1: Diagnoseadresse zu Teilenummer + Anfrage-CAN-ID (Lücke 4)

**Files:**
- Modify: `src/db/anzeigenamen.rs`

**Interfaces:**
- Produces: `pub fn diagnoseadresse_zur_can_id(&self, teilenummer: &str, can_tx: u16) -> Result<Option<u16>>`
  auf `Db` (neue Methode im `impl Db`-Block dieser Datei, z. B. direkt vor
  oder nach `diagnoseadressen_fuer`). `Some(adresse)` nur, wenn genau ein
  distinktes Ergebnis zur Kombination (Teilenummer normalisiert, `can_tx`)
  existiert; sonst `None` — keine Erfindung bei Mehrdeutigkeit oder keinem
  Treffer.

- [ ] **Step 1: Write the failing test**

In `mod tests` (ab Zeile 710), ergänzen:

```rust
#[test]
fn diagnoseadresse_zur_can_id_eindeutig_mehrdeutig_kein_treffer() {
    let db = Db::im_speicher().unwrap();
    let p = Datenpaket::aus_text(
        "[quelle]\nname = \"Test\"\n[[hersteller]]\nname = \"Volkswagen\"\n\
         [[hersteller.steuergeraet]]\nadresse = 1\nname = \"SG1\"\nteilenummer = \"DEMO_TEIL\"\ntx = 1792\n\
         [[hersteller.steuergeraet]]\nadresse = 2\nname = \"SG2\"\nteilenummer = \"DEMO_TEIL\"\ntx = 1808\n\
         [[hersteller.steuergeraet]]\nadresse = 4\nname = \"SG1b\"\nteilenummer = \"DEMO_TEIL\"\ntx = 1792\n\
         [[hersteller.steuergeraet]]\nadresse = 5\nname = \"SG-Anders\"\nteilenummer = \"DEMO_ANDERE\"\ntx = 1808\n",
        false,
    )
    .unwrap();
    db.paket_importieren(&p, QuellArt::User).unwrap();
    // mehrdeutig: dieselbe Teilenummer + dieselbe CAN-ID an zwei Adressen (1 und 4)
    assert_eq!(db.diagnoseadresse_zur_can_id("DEMO_TEIL", 1792).unwrap(), None);
    // eindeutig: andere CAN-ID derselben Teilenummer passt nur zu SG2 — nicht verwechselt
    // mit SG-Anders, das dieselbe CAN-ID, aber eine andere Teilenummer hat (Adresse 5)
    assert_eq!(db.diagnoseadresse_zur_can_id("DEMO_TEIL", 1808).unwrap(), Some(2));
    assert_eq!(db.diagnoseadresse_zur_can_id("DEMO_ANDERE", 1808).unwrap(), Some(5));
    // kein Treffer: CAN-ID kommt gar nicht vor
    assert_eq!(db.diagnoseadresse_zur_can_id("DEMO_TEIL", 9999).unwrap(), None);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `~/.cargo/bin/cargo test -j 2 --lib db::anzeigenamen::tests::diagnoseadresse_zur_can_id_eindeutig_mehrdeutig_kein_treffer`
Expected: FAIL (compile error — Methode existiert nicht)

- [ ] **Step 3: Implement `diagnoseadresse_zur_can_id` in `src/db/anzeigenamen.rs`**

```rust
/// Diagnoseadresse zu Teilenummer + Anfrage-CAN-ID (`can_tx`), wenn genau
/// ein Gerät beides zusammen hat — sonst `None` (kein Treffer oder
/// mehrdeutig, keine Erfindung, gleiche Zurückhaltung wie der Rest dieses
/// Moduls). Für Abnehmer, die nur die CAN-ID kennen, keine Diagnoseadresse
/// (z. B. [`crate::anpassung::Geraet`] ohne Live-Scan).
pub fn diagnoseadresse_zur_can_id(&self, teilenummer: &str, can_tx: u16) -> Result<Option<u16>> {
    let gesucht = norm(teilenummer);
    let mut st = self.con.prepare(
        "SELECT DISTINCT diagnostic_address FROM ecu
         WHERE can_tx = ?1 AND diagnostic_address IS NOT NULL
           AND upper(replace(replace(software_number, ' ', ''), '-', '')) = ?2",
    )?;
    let v: Vec<u16> = st.query_map(params![can_tx, gesucht], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(match v.as_slice() {
        [a] => Some(*a),
        _ => None,
    })
}
```

- [ ] **Step 4: Run test to verify it passes**

Run: `~/.cargo/bin/cargo test -j 2 --lib db::anzeigenamen::tests::diagnoseadresse_zur_can_id_eindeutig_mehrdeutig_kein_treffer`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/db/anzeigenamen.rs
git commit -m "Diagnoseadresse zu Teilenummer + Anfrage-CAN-ID auflösen"
```

---

### Task 2: Moderne UDS-Anpassung zeigt den Kanalnamen (Lücke 2)

**Files:**
- Modify: `src/anpassung.rs:343-355` (`Punkt`/`Punkt::zeile`)
- Modify: `src/bin/gui/motor.rs:829-848` (Render-Stelle der Anpassungs-Punkte)

**Interfaces:**
- Consumes: `Db::diagnoseadresse_zur_can_id` (Task 1), `Db::anzeigenamen_mit`
  und `Anzeigenamen::kanal` (beide bestehend, unverändert),
  `anpassung::Geraet { teil, tx, tp20, .. }` (bestehend).
- Produces: `Punkt::zeile(&self, name: Option<&str>) -> String` (geänderte
  Signatur — bisher `zeile(&self)`).

- [ ] **Step 1: Write the failing test**

In `src/anpassung.rs`, `mod tests` (ab Zeile 702):

```rust
#[test]
fn zeile_zeigt_namen_wenn_bekannt() {
    let p = Punkt { did: 0x1234, gesichert: vec![0x01], jetzt: Some(vec![0x02]), zustand: Zustand::Anders };
    assert!(p.zeile(None).contains("1234"));
    assert!(!p.zeile(None).contains("Standheizung"));
    assert!(p.zeile(Some("Standheizung")).contains("Standheizung"));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `~/.cargo/bin/cargo test -j 2 --lib anpassung::tests::zeile_zeigt_namen_wenn_bekannt`
Expected: FAIL (compile error — falsche Argumentzahl)

- [ ] **Step 3: Implement geänderte `Punkt::zeile` in `src/anpassung.rs:351-354`**

```rust
pub fn zeile(&self, name: Option<&str>) -> String {
    let jetzt = self.jetzt.as_deref().map(crate::backup::hex).unwrap_or_else(|| "—".into());
    let n = name.map(|n| format!("  {n}")).unwrap_or_default();
    tr!("{a}{n}  Auto {b}  Sicherung {c}  {d}", a = format!("{:#06X}", self.did), n = n, b = jetzt, c = crate::backup::hex(&self.gesichert), d = self.zustand.text())
}
```

- [ ] **Step 4: Run test to verify it passes**

Run: `~/.cargo/bin/cargo test -j 2 --lib anpassung::tests::zeile_zeigt_namen_wenn_bekannt`
Expected: PASS

- [ ] **Step 5: Anpassungskanalnamen in `src/bin/gui/motor.rs` auflösen und an beide Aufrufstellen übergeben**

Vor der Schleife über `punkte` (unmittelbar vor Zeile 835, dort wo
`punkte`/`g` schon im Scope sind — `g` kommt aus Zeile 761
`let g = s.geraete[m.anp_geraet].clone();`):

```rust
let namen = {
    let p = ecu_werkbank::db::standard_pfad();
    p.exists()
        .then(|| ecu_werkbank::db::Db::nur_lesen(&p).ok())
        .flatten()
        .and_then(|db| {
            let adresse = g
                .tp20
                .map(ecu_werkbank::db::anzeigenamen::Geraeteadresse::Tp20)
                .or_else(|| db.diagnoseadresse_zur_can_id(&g.teil, g.tx).ok().flatten().map(ecu_werkbank::db::anzeigenamen::Geraeteadresse::Diagnose));
            adresse.and_then(|a| db.anzeigenamen_mit(&g.teil, a, &[], None).ok())
        })
};
```

Ersetze `p.zeile()` an Zeile 838 und 846 durch
`p.zeile(namen.as_ref().and_then(|n| n.kanal(p.did)))`.

- [ ] **Step 6: Build prüfen**

Run: `~/.cargo/bin/cargo check -j 2 --bin ecu-werkbank-gui`
Expected: baut ohne Fehler (keine Testzeile — egui-Renderpfad, siehe Review
Focus Punkt 3: `namen` wird `None`, wenn die Datenbank fehlt oder keine
Adresse ermittelbar ist, `kanal()` liefert dann ebenfalls `None` — bestehendes
Verhalten bleibt erhalten).

- [ ] **Step 7: Commit**

```bash
git add src/anpassung.rs src/bin/gui/motor.rs
git commit -m "Moderne UDS-Anpassung: Kanalname aus der Fahrzeug-Datenbank anzeigen"
```

---

### Task 3: Fehlerspeicherbericht zeigt Alternativtexte/Fehlerkombinationen (Lücke 1)

**Files:**
- Modify: `src/report.rs`

**Interfaces:**
- Consumes: `crate::db::diagnosedaten::gemeldet_falls_vorhanden` (bestehend).
- Produces: neues Feld `DtcEntry.zusatz: Vec<String>`; neue private
  Funktion `fn dtc_zusatz(codes: &[String], uds_art: Option<u8>) -> Vec<String>`.

- [ ] **Step 1: Write the failing tests**

In `mod tests` (ab Zeile 1215), ergänzen:

```rust
#[test]
fn dtc_zusatz_codes_und_uds_art() {
    let _g = crate::history::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("vag-dtc-zusatz-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::env::set_var("VAG_DATA_DIR", &d);
    let db = crate::db::Db::oeffnen(&crate::db::standard_pfad()).unwrap();
    let q = db.quelle_anlegen(crate::db::QuellArt::User, "Test", "1", "frei", "Test").unwrap();
    db.con.execute("INSERT INTO dtc_alternative VALUES (?1, 'DEMO001', 'Alternativtext DEMO')", [q]).unwrap();
    db.con.execute("INSERT INTO dtc_combination VALUES (?1, 'P0001', 43, 2)", [q]).unwrap();
    drop(db);

    let z = dtc_zusatz(&["DEMO001".into()], None);
    assert!(z.iter().any(|s| s.contains("Alternativtext DEMO")), "{z:?}");
    // Fehlerkombination nur bei passender UDS-Fehlerart — ohne Art keine Zeile
    assert!(dtc_zusatz(&["P0001".into()], None).is_empty());
    assert!(!dtc_zusatz(&["P0001".into()], Some(43)).is_empty());

    std::env::remove_var("VAG_DATA_DIR");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn zusatz_erscheint_im_text_und_pdf() {
    let mut r = sample(1);
    r.modules[0].dtcs.as_mut().unwrap()[0].zusatz = vec!["Alternativtext DEMO001: Text".into()];
    assert!(r.to_text().contains("Alternativtext DEMO001"));
    assert!(r.to_pdf().starts_with(b"%PDF"));
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `~/.cargo/bin/cargo test -j 2 --lib report::tests::dtc_zusatz_codes_und_uds_art report::tests::zusatz_erscheint_im_text_und_pdf`
Expected: FAIL (compile error — `zusatz`-Feld und `dtc_zusatz` existieren
nicht)

- [ ] **Step 3: `DtcEntry` um `zusatz` ergänzen**

In `src/report.rs:15-30`, Feld ergänzen:

```rust
    /// Alternativtexte/Fehlerkombinationen aus dem Katalog — dieselbe Quelle
    /// wie die Live-Anzeige (`bin/gui/werkzeuge.rs`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zusatz: Vec<String>,
```

Alle vier bestehenden literalen `DtcEntry { .. }`-Konstruktionen ergänzen um
`zusatz: vec![]` (Zeile ~397, ~423, ~1254 im Test `alt_nur_als_code_wenn_genormt`,
~1341 im Test-Helfer `sample`) — bei den beiden Produktionsstellen (397,
423) wird `zusatz` im nächsten Schritt durch den echten Aufruf ersetzt,
nicht leer gelassen.

- [ ] **Step 4: `dtc_zusatz` implementieren und in `uds_modul`/`tp20_modul` verdrahten**

Neue Funktion, z. B. direkt vor `uds_modul`:

```rust
/// Zusatz-Hinweise (Alternativtexte/Fehlerkombinationen) zu einem gemeldeten
/// Fehler — dieselbe Funktion wie die Live-Anzeige
/// (`bin/gui/werkzeuge.rs::ui_dtc_zeile`).
fn dtc_zusatz(codes: &[String], uds_art: Option<u8>) -> Vec<String> {
    crate::db::diagnosedaten::gemeldet_falls_vorhanden(codes, uds_art).zusatz_zeilen()
}
```

In `uds_modul` (Zeile ~390-398), bei der `DtcEntry`-Konstruktion:

```rust
let code = d.code();
let alt = d.sae().or_else(|| crate::dtc_db::fehlerart_kurz(d.fehlerart()));
let codes: Vec<String> = std::iter::once(code.clone()).chain(alt.clone()).collect();
DtcEntry {
    text: db.dtc_description_geraet(&code, wissen.as_ref()).unwrap_or("").to_string(),
    zusatz: dtc_zusatz(&codes, Some(d.fehlerart())),
    code,
    alt,
    status: uds_status_text(d.status),
    umgebung: snaps.get(i).cloned().unwrap_or_default(),
    frueher: vec![],
}
```

In `tp20_modul` (Zeile ~419-423):

```rust
let alt = d.obd_code(Some(f.address));
let codes: Vec<String> = std::iter::once(d.vag_code()).chain(alt.clone()).collect();
let text = db.kwp_dtc_text(&d.vag_code(), alt.as_deref(), wissen.as_ref()).unwrap_or("").to_string();
DtcEntry { code: d.vag_code(), alt, text, status: d.status_text(), umgebung, zusatz: dtc_zusatz(&codes, None), frueher: vec![] }
```

(TP 2.0 bekommt immer `uds_art = None` — siehe Review Focus Punkt 4.)

- [ ] **Step 5: In `to_text()` und im PDF-Renderer rendern**

In `to_text()` (ca. Zeile 884-893), nach der `frueher`-Schleife:

```rust
for z in &e.zusatz {
    r += &format!("        {z}\n");
}
```

Im PDF-Renderer (ca. Zeile 1102-1116), nach der `frueher`-Schleife, analog
(eigener, neutraler Grauton, kein Warnhinweis):

```rust
for z in &e.zusatz {
    for line in pdf::wrap(z, text_w + status_w, 8.0, Font::Regular) {
        l.ensure(11.0);
        l.doc.text_rgb(dcols[1], l.y, 8.0, Font::Regular, &line, (0.35, 0.35, 0.35));
        l.y -= 11.0;
    }
}
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `~/.cargo/bin/cargo test -j 2 --lib report::`
Expected: PASS (alle Tests in `report.rs`, inklusive der beiden neuen)

- [ ] **Step 7: Commit**

```bash
git add src/report.rs
git commit -m "Fehlerspeicherbericht: Alternativtexte und Fehlerkombinationen aus dem Katalog anzeigen"
```

---

### Task 4: Codierungs-Vergleich nutzt die importierte Fahrzeug-Datenbank (Lücke 3)

**Files:**
- Modify: `src/backup.rs`

**Interfaces:**
- Consumes: `crate::db::Db::nur_lesen`, `crate::db::standard_pfad`,
  `Db::anzeigenamen` und `Anzeigenamen::codier_labels` (alle bestehend).
- Produces: neue private Funktion
  `fn db_coding_labels(part: &str, protocol: &str, address: u16) -> Vec<crate::labels::Coding>`
  in `src/backup.rs`. `compare()`s Signatur bleibt unverändert.

- [ ] **Step 1: Write the failing test**

In `mod tests` (ab Zeile 332), ergänzen (orientiert an
`restore_mit_login_auf_geschuetzter_did`, Zeile 396-421, für den Aufbau
eines `CodingEntry`):

```rust
#[test]
fn compare_ergaenzt_db_namen_wenn_lokale_labels_leer() {
    let _s = crate::sim::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("vag-coding-db-namen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::env::set_var("VAG_DATA_DIR", &d);
    let db = crate::db::Db::oeffnen(&crate::db::standard_pfad()).unwrap();
    let p = crate::db::paket::Datenpaket::aus_text(
        "[quelle]\nname = \"Test\"\n[[hersteller]]\nname = \"Volkswagen\"\n\
         [[hersteller.steuergeraet]]\nadresse = 1\nname = \"SG\"\nteilenummer = \"DEMO_TEIL\"\n\
         codierung = [{ byte = 0, bit = 1, name = \"DB-Name\" }]\n",
        false,
    )
    .unwrap();
    db.paket_importieren(&p, crate::db::QuellArt::User).unwrap();
    drop(db);

    let entry = |hex: &str| CodingEntry {
        protocol: "UDS".into(),
        address: Some(1),
        name: String::new(),
        tx: 0x7E0,
        rx: 0x7E8,
        did: Some(0x0600),
        part: "DEMO_TEIL".into(),
        data_hex: hex.into(),
        note: String::new(),
    };
    let backup_eins = |e: CodingEntry| CodingBackup { created: String::new(), timestamp: 0, vin: None, transport: String::new(), vehicle: String::new(), entries: vec![e] };
    let old = backup_eins(entry("00"));
    let new = backup_eins(entry("02"));
    let diff = compare(&old, &new, &LabelDb::default());
    assert_eq!(diff.len(), 1);
    assert_eq!(diff[0].bits.len(), 1);
    assert_eq!(diff[0].bits[0].4, "DB-Name", "{:?}", diff[0].bits);

    // ältere Sicherung ohne Adresse: unverändertes Verhalten (nur lokale
    // Labels, hier leer — Name bleibt leer statt abzustürzen)
    let ohne_adresse = |hex: &str| CodingEntry { address: None, ..entry(hex) };
    let old2 = backup_eins(ohne_adresse("00"));
    let new2 = backup_eins(ohne_adresse("02"));
    let diff2 = compare(&old2, &new2, &LabelDb::default());
    assert_eq!(diff2.len(), 1);
    assert_eq!(diff2[0].bits[0].4, "");

    std::env::remove_var("VAG_DATA_DIR");
    let _ = std::fs::remove_dir_all(&d);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `~/.cargo/bin/cargo test -j 2 --lib backup::tests::compare_ergaenzt_db_namen_wenn_lokale_labels_leer`
Expected: FAIL (Name ist leer statt `"DB-Name"`, da nur lokale Labels
verwendet werden — Review Focus Punkt 5 bleibt dabei unverändert korrekt,
weil `n.address` hier `Some` ist)

- [ ] **Step 3: `db_coding_labels` implementieren und in `compare()` einmischen**

Neue Funktion, z. B. direkt vor `compare()`:

```rust
/// DB-Codierlabels zusätzlich zu den lokalen (`LabelDb::coding`), wenn
/// Teilenummer und Adresse bekannt sind. Öffnet die Fahrzeug-Datenbank bei
/// Bedarf kurzlebig (wie `diagnosedaten::gemeldet_falls_vorhanden`); leer,
/// wenn es sie nicht gibt oder die Teilenummer fehlt.
fn db_coding_labels(part: &str, protocol: &str, address: u16) -> Vec<crate::labels::Coding> {
    if part.is_empty() {
        return Vec::new();
    }
    let p = crate::db::standard_pfad();
    if !p.exists() {
        return Vec::new();
    }
    let Ok(db) = crate::db::Db::nur_lesen(&p) else { return Vec::new() };
    let adresse = if protocol == "TP 2.0" {
        crate::db::anzeigenamen::Geraeteadresse::Tp20(address as u8)
    } else {
        crate::db::anzeigenamen::Geraeteadresse::Diagnose(address)
    };
    db.anzeigenamen(part, adresse, &[]).map(|a| a.codier_labels()).unwrap_or_default()
}
```

In `compare()`, Zeile 259 ersetzen:

```rust
let local = n.address.and_then(|a| db.coding(a)).unwrap_or(&[]);
let mut labels = local.to_vec();
if let Some(a) = n.address {
    labels.extend(db_coding_labels(&n.part, &n.protocol, a));
}
```

(`codiertexte::Texte::name` nimmt bei gleichem Byte/Bit den ersten Treffer
der Liste — lokale Labels zuerst in `labels` heißt lokale Namen gewinnen
immer, DB-Namen ergänzen nur fehlende Schlüssel; siehe
`src/codiertexte.rs:141-149`.)

- [ ] **Step 4: Run test to verify it passes**

Run: `~/.cargo/bin/cargo test -j 2 --lib backup::tests::compare_ergaenzt_db_namen_wenn_lokale_labels_leer`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add src/backup.rs
git commit -m "Codierungs-Vergleich: Bit-Namen zusätzlich aus der importierten Fahrzeug-Datenbank"
```

---

## Abschlussbericht (nach Task 4, kein eigener Task)

Nach dem letzten Task: vollständige Status-Tabelle je Datenfeld (Status,
Datei:Zeile-Beleg, Grund bei offenen Fällen) als Chat-Nachricht an den
Nutzer, basierend auf den drei Recherche-Agenten aus der Brainstorming-Phase
plus den vier jetzt behobenen Lücken. Kein zusätzliches Dokument im Repo
(siehe Design, Abschnitt „Abschlussbericht“).
