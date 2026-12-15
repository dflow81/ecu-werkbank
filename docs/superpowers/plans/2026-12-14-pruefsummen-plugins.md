# Prüfsummen-Plugins Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task.

**Goal:** Ein generisches, getestetes Prüfsummen-Werkzeug für Dateien (BIN), mit Familie-Profilen
als Plugin-Daten statt fest eingebauter Formeln.

**Architecture:** Neues Modul `src/pruefsumme.rs` (Algorithmen + Profile), Plugin-Erweiterung in
`src/plugins.rs` (`[[pruefsumme]]`), CLI-Befehle in `src/cli/pruefsumme.rs`.

**Tech Stack:** Rust, serde/toml (schon vorhanden), kein neues Crate nötig.

**Spec:** docs/superpowers/specs/2026-12-14-pruefsummen-plugins-design.md

## Global Constraints

- cargo ist NICHT im PATH: immer `~/.cargo/bin/cargo … -j 2`.
- Kein Wort für das alte Fremdprogramm irgendwo (neutral formulieren).
- Kein mitgeliefertes Profil für eine echte VAG-Familie (siehe Design, Anti-Ziele).
- Alle nutzersichtbaren Texte über `tr!`/`trn!`; `lang/en.toml` am Ende synchron halten.
- Deutsche Bezeichner/Kommentare; `anyhow::Result`.
- TDD: Testvektoren aus öffentlichen CRC-Standards (CRC-16/ARC, CRC-32/ISO-HDLC).

## Review Focus

1. Prüfsumme-Bereich außerhalb der Datei (zu kurz) → klarer Fehler, kein Panic.
2. Summe-Position überlappt mit einem geprüften Bereich → ausgeschlossen (Konvention: Summenbytes
   nie Teil ihrer eigenen Berechnung).
3. Mehrere Bereiche mit Lücken dazwischen → nur die angegebenen Bereiche fließen ein.
4. Unbekannter Algorithmus-Name im Plugin → verständliche Ablehnung beim Laden, nicht erst beim Rechnen.
5. `korrigieren` auf einer bereits korrekten Datei → keine Änderung, Ergebnis sagt das.

---

### Task 1: Algorithmen-Kern

**Files:**
- Create: `src/pruefsumme.rs`

**Interfaces:**
- Produces: `pub enum Algorithmus { Crc16 { poly: u16, init: u16, refin: bool, refout: bool, xorout: u16 }, Crc32 { poly: u32, init: u32, refin: bool, refout: bool, xorout: u32 }, Additiv { breite: u8 }, Xor }`,
  `pub fn berechnen(algo: &Algorithmus, bytes: &[u8]) -> u64`.

- [ ] **Step 1: Failing tests** gegen öffentliche Testvektoren:
  `crc16_arc_bekannter_vektor` (CRC-16/ARC: poly=0x8005, init=0x0000, refin=true, refout=true,
  xorout=0x0000; Testvektor „123456789“ → check 0xBB3D),
  `crc32_iso_hdlc_bekannter_vektor` (CRC-32/ISO-HDLC: poly=0x04C11DB7, init=0xFFFFFFFF, refin=true,
  refout=true, xorout=0xFFFFFFFF; „123456789“ → check 0xCBF43926),
  `additiv_und_xor_einfach` (eigene kleine Werte, Handrechnung).
- [ ] **Step 2–4:** RED, implementieren (Bit-für-Bit oder Tabellenverfahren, beides ok), GREEN.
- [ ] **Step 5: Commit** „Prüfsummen: Algorithmen-Kern (CRC16/32, additiv, XOR)“.

### Task 2: Profil und Dateiprüfung/-korrektur

**Files:**
- Modify: `src/pruefsumme.rs`

**Interfaces:**
- Consumes: Task 1 `Algorithmus`, `berechnen`.
- Produces: `pub struct Profil { pub name: String, pub bereiche: Vec<(u32,u32)>, pub algorithmus: Algorithmus, pub summe_bei: u32, pub breite: u8, pub big_endian: bool }`,
  `pub struct Befund { pub ok: bool, pub erwartet: u64, pub gefunden: u64 }`,
  `pub fn pruefen(bild: &[u8], p: &Profil) -> Result<Befund>`,
  `pub fn korrigieren(bild: &mut [u8], p: &Profil) -> Result<bool>` (true = geändert).

- [ ] **Step 1: Failing tests**: `pruefen_erkennt_falsche_summe`, `pruefen_erkennt_richtige_summe`,
  `korrigieren_schreibt_richtige_summe_und_meldet_aenderung`,
  `korrigieren_auf_bereits_korrekter_datei_aendert_nichts` (Review-Focus 5),
  `bereich_ausserhalb_der_datei_gibt_fehler` (Review-Focus 1),
  `mehrere_bereiche_mit_luecke_fliessen_beide_ein` (Review-Focus 3).
- [ ] **Step 2–4:** RED, implementieren (Bereiche nacheinander in den Algorithmus einspeisen;
  Summenbytes an `summe_bei` werden nie in die Berechnung einbezogen, auch wenn ein `bereiche`-Eintrag
  sie überlappt — Review-Focus 2: Überlappung beim Einspeisen aussparen), GREEN.
- [ ] **Step 5: Commit** „Prüfsummen: Profil, Prüfen und Korrigieren“.

### Task 3: Plugin-Anbindung

**Files:**
- Modify: `src/plugins.rs`

**Interfaces:**
- Consumes: Task 2 `Profil`, `Algorithmus`.
- Produces: `[[pruefsumme]]`-Abschnitt in `plugin.toml` (serde, `deny_unknown_fields`, Feldnamen wie
  `Profil`, `algorithmus` als getaggtes enum z. B. `typ = "crc16"` + Parameter), geladen in
  `Plugin` als `pub pruefsummen: Vec<Profil>`. Unbekannter `typ` → Ladefehler mit Text, der den
  unbekannten Namen nennt (Review-Focus 4).

- [ ] **Step 1: Failing tests**: `plugin_mit_pruefsumme_profil_laedt`,
  `unbekannter_algorithmus_name_wird_beim_laden_abgelehnt` (Review-Focus 4).
- [ ] **Step 2–4:** RED, implementieren (Muster: `DecoderRoh`/`Decoder`-Paar in `plugins.rs` als
  Vorlage für Roh-TOML → geprüfter Typ), GREEN.
- [ ] **Step 5: Commit** „Prüfsummen: Plugin-Profile laden“.

### Task 4: Kommandozeile

**Files:**
- Create: `src/cli/pruefsumme.rs`
- Modify: `src/main.rs` (`Command::Pruefsumme { aktion: PruefsummeAktion }` mit `Pruefen`/`Korrigieren`,
  je `{ datei: PathBuf, profil: String }`; Wiring wie die anderen `src/cli/*`-Module.)

**Interfaces:**
- Consumes: Task 2/3 `pruefen`, `korrigieren`, `Plugin::pruefsummen`.

- [ ] **Step 1: Failing tests** (`tests/pruefsumme_cli.rs`): `pruefsumme_pruefen_zeigt_befund`,
  `pruefsumme_korrigieren_schreibt_datei`, `unbekanntes_profil_gibt_fehler`.
- [ ] **Step 2–4:** RED, implementieren, GREEN.
- [ ] **Step 5: Commit** „Prüfsummen: Kommandozeile“.

### Task 5: Übersetzung und Doku

**Files:**
- Modify: `lang/en.toml`, `README.md`, `README.en.md`, `CHANGELOG.md`

- [ ] **Step 1:** `lang/en.toml` auf 100 % (`sprache --vorlage en`, neue Texte übersetzen).
- [ ] **Step 2:** README DE/EN kurzer Abschnitt „Prüfsummen“ (Zweck, dass keine VAG-Profile
  mitgeliefert werden, Beispiel-CLI). CHANGELOG-Eintrag.
- [ ] **Step 3:** `cargo test -j 2` komplett grün, `cargo clippy -j 2 --all-targets -- -D warnings`
  sauber, Diff-Prüfung auf den alten Fremdprogramm-Namen: 0 Treffer (siehe Vorgehen in der
  Flashen-Abnahme).
- [ ] **Step 4: Commit** „Prüfsummen: Übersetzung und Doku“.
