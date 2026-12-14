# Benutzer und Rollen – Umsetzungsplan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Konten mit Stufen (Lesen & Werkstatt / Codieren / Flashen) einführen. Jeder schreibende Zugriff ans Auto braucht eine Freigabe. Ohne Freigabe sperrt ein Sicherheitsnetz an den Bus-Engstellen und protokolliert den Versuch.

**Architecture:** Neues Bibliotheksmodul `src/rechte/` mit folgenden Teilen:
- Konten (`benutzer.toml`)
- prozessweite Sitzung (wer ist angemeldet, wirksame Stufe)
- thread-lokale `Freigabe` (RAII), die eine `Aktion` an einem Steuergerät erlaubt und beim Ende ins Protokoll `eingriffe.jsonl` schreibt
- `netz_pruefen()`, aufgerufen in `Uds::request`, `Kwp::request` und `KwpK::anfrage`: Lese-Liste frei, alles andere nur mit passender aktiver Freigabe

Oberfläche und Kommandozeile holen Freigaben in dem Thread, der sendet.

**Tech Stack:** Rust 2021, eframe/egui 0.28, serde/toml/serde_json, neu: `argon2` (PIN-Hash), `getrandom` (Salz; schon als Abhängigkeit im Baum).

**Spec:** `docs/superpowers/specs/2026-12-14-benutzer-rollen-design.md`

## Global Constraints

- Alle sichtbaren Texte über `tr!`/`trn!`, englische Übersetzung in `lang/en.toml`.
- Das Wort „VCDS“ und Namen fremder Diagnoseprogramme kommen nirgends vor: weder in Texten noch im Code, im Changelog oder in Release-Notizen.
- `cargo` immer als `~/.cargo/bin/cargo … -j 2` (der Rechner friert sonst ein).
- Tests und Testläufe gegen die Simulation nur mit `VAG_DATA_DIR=/tmp/claude-1000/s/555740051888/scratchpad/daten` bzw. eigenem `XDG_DATA_HOME`/`XDG_CONFIG_HOME`, nie mit dem echten Datenordner.
- Stufen: 1 = „Lesen & Werkstatt“, 2 = „Codieren“, 3 = „Flashen“. „Verwalten“ ist ein Haken am Konto, keine Stufe.
- PIN nur für Konten ab Stufe 2. Leerlauf-Herabstufung nach Standard 15 Minuten (einstellbar). Während eine Freigabe aktiv ist, wird nie herabgestuft.
- In der Simulation (`Backend::Demo`, `SocketCan` mit `iface` beginnend mit `vcan`) ist alles bis Stufe 2 erlaubt. Diese Vorgänge kommen nicht ins Fahrzeugprotokoll.
- Flashen ist immer gesperrt (`FLASH_ABLAUF_VORHANDEN: bool = false`), auch in der Simulation.
- Die Kommandozeile arbeitet ohne Konten: am echten Auto nur Stufe 1, gegen die Simulation bis Stufe 2. Sie wird aus allen Paketen genommen.
- `kwp::darf_senden` (Probelauf-Sperre) bleibt unverändert zusätzlich bestehen.
- Neue Version 1.10.0.

## Review Focus

1. **Paralleler Hintergrund-Thread** (Tester Present, Spannungswächter, Messwerte) sendet, während im GUI-Thread eine Freigabe aktiv ist: Er darf dadurch nicht schreiben, weil Freigaben thread-lokal sind. Test in Task 2: `freigabe_gilt_nicht_in_anderem_thread`.
2. **Herabstufen durch Leerlauf während des Codierens:** Die Stufe bleibt, bis die Freigabe endet. Test in Task 2: `leerlauf_stuft_nicht_waehrend_freigabe`.
3. **`benutzer.toml` beschädigt oder von Hand geändert** (Stufe 9, leerer Name, Stufe 2 ohne PIN-Hash): Nichts darf in Stufe 2 landen. Das Laden schlägt mit verständlichem Fehler fehl, und die Oberfläche bietet „Neu einrichten“ an. Test in Task 1: `kaputte_kontendatei_gibt_keine_rechte`.
4. **Freigabe für Simulation geholt, gesendet wird aber über eine echte Verbindung** (Verbindung im selben Thread gewechselt): Die Anfrage wird gesperrt. Test in Task 3: `sim_freigabe_gilt_nicht_am_echten_auto`.
5. **Protokoll nicht schreibbar** (Ordner schreibgeschützt, Platte voll): Der Eingriff wird *nicht* gesendet, denn der Nachweis ist Pflicht. Test in Task 2: `ohne_protokoll_keine_freigabe`.

---

### Task 1: Konten, Stufen, Aktionen

**Files:**
- Create: `src/rechte/mod.rs`, `src/rechte/konten.rs`
- Modify: `src/lib.rs` (`pub mod rechte;`), `Cargo.toml` (`argon2 = "0.5"`)

**Interfaces – Produces:**
- `#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Debug)] pub enum Stufe { Lesen = 1, Codieren = 2, Flashen = 3 }` mit `pub fn name(self) -> String` (tr!-Texte „Lesen & Werkstatt“, „Codieren“, „Flashen“)
- `pub enum Aktion { FehlerLoeschen, ServiceReset, Stellglied, Grundeinstellung, Codieren, Anpassen, SteuergeraetLogin, SpeicherLesen, Experte, ServiceAnlernen, Neustart, Flashen }`
  - `pub fn mindeststufe(self) -> Stufe`: die ersten vier → Lesen, Flashen → Flashen, Rest → Codieren
  - `pub fn name(self) -> String`
- `pub struct Konto { pub name: String, pub stufe: Stufe, pub verwalten: bool, pin_hash: Option<String> }` mit `pub fn hat_pin(&self) -> bool`, `pub fn pin_pruefen(&self, pin: &str) -> bool`
- `pub struct Konten { konten: Vec<Konto> }`:
  - `laden(pfad) -> Result<Option<Konten>>` (None = Datei fehlt → Ersteinrichtung)
  - `speichern(&self, pfad) -> Result<()>` (atomar: temporäre Datei + rename)
  - `erstes_anlegen(name, pin) -> Result<Konten>` (Verwalter, Stufe Codieren)
  - `anlegen(&mut self, name, stufe, verwalten, pin: Option<&str>) -> Result<()>`
  - `stufe_setzen`, `verwalten_setzen`, `pin_setzen`, `loeschen`, `liste() -> &[Konto]`, `finden(name) -> Option<&Konto>`
- `pub fn konten_pfad() -> PathBuf` = `history::data_dir().join("benutzer.toml")`

- [ ] **Step 1: Tests schreiben** (in `konten.rs`, `#[cfg(test)]`, Dateien im tempdir):
  - `erstes_konto_ist_verwalter_mit_codieren`
  - `pin_wird_gehasht_nie_klartext`: die Datei enthält die PIN `"4711"` nicht, `pin_pruefen("4711")` ist true, `pin_pruefen("0000")` false
  - `ab_codieren_pin_pflicht`: `anlegen("x", Codieren, false, None)` ist Err. `stufe_setzen` auf Codieren bei einem Konto ohne PIN ist Err.
  - `letzter_verwalter_bleibt`: den einzigen Verwalter löschen oder ihm `verwalten=false` setzen ist Err
  - `namen_eindeutig_und_nicht_leer` (Vergleich ohne Groß-/Kleinschreibung, getrimmt)
  - `pin_mindestens_4_zeichen`
  - `kaputte_kontendatei_gibt_keine_rechte`: Stufe 9, Stufe ≥2 ohne pin_hash, kein Verwalter, leere Liste → `laden` ist Err
  - `aktion_mindeststufen` (Tabelle wie oben)
- [ ] **Step 2:** `~/.cargo/bin/cargo test -j 2 --lib rechte::` → FAIL (Modul fehlt)
- [ ] **Step 3:** Implementieren. Hash: Argon2id mit Standardparametern, PHC-String in `pin_hash`, Salz über `argon2::password_hash::SaltString::generate(&mut OsRng)`.
- [ ] **Step 4:** Dieselben Tests → PASS
- [ ] **Step 5:** Commit `Rechte: Konten, Stufen und Aktionen`

---

### Task 2: Sitzung, Freigabe, Protokoll

**Files:**
- Create: `src/rechte/sitzung.rs`, `src/rechte/freigabe.rs`, `src/rechte/protokoll.rs`
- Modify: `src/transport.rs` (`ist_simulation`, Verbindungs-Merker)

**Interfaces – Consumes:** Task 1. **Produces:**
- `transport::Backend::ist_simulation(&self) -> bool` (Demo oder `SocketCan{iface}` mit Präfix `vcan`)
- In `Backend::open_id`, `open_tp20`, `tunnel_io`: `rechte::verbindung_merken(self.ist_simulation())` (thread-lokal; der Standard vor dem ersten Öffnen ist „echt“)
- Sitzung (prozessweit, `Mutex`):
  - `rechte::anmelden(konto: &Konto)` (PIN-Prüfung macht der Aufrufer)
  - `rechte::kommandozeile()` (Name „Kommandozeile“, Stufe Lesen; der Standard, wenn sich niemand anmeldet)
  - `rechte::angemeldet() -> (String, Stufe /*Konto*/, Stufe /*wirksam*/)`
  - `rechte::anheben(pin) -> Result<()>`
  - `rechte::leerlauf(seit: Duration, grenze: Duration)` (stuft auf Lesen herab, außer eine Freigabe ist irgendwo aktiv; Zähler `AKTIVE_FREIGABEN: AtomicUsize`)
- `rechte::darf(aktion, sim: bool) -> bool`. Gilt für die Anzeige in der Oberfläche.
  - Flashen: immer false, solange `FLASH_ABLAUF_VORHANDEN == false`
  - sim: true bis Codieren
  - sonst: wirksame Stufe ≥ Mindeststufe
- `rechte::fahrzeug_setzen(key: Option<String>)`: Schlüssel wie bei `vehicle::dir`
- `pub struct Ziel { pub adresse: String, pub teilenummer: Option<String> }`
- `pub struct Freigabe` (`!Send`):
  - `Freigabe::holen(aktion, ziel: Ziel, sim: bool) -> Result<Freigabe>` (prüft `darf`; legt außerhalb der Simulation den Protokolleintrag an und gibt Err, wenn das Schreiben scheitert)
  - `.werte(alt: &str, neu: &str)`, `.ergebnis(text: &str)`, `.mit_login()` (erlaubt 0x27 in dieser Freigabe)
  - Drop schreibt die Ergebniszeile (Standard „abgebrochen“)
  - `pub fn test_freigabe(aktion) -> Freigabe` nur mit `#[cfg(any(test, feature = "testhilfe"))]`: ohne Stufen- und Protokollprüfung, für Mock-Tests
- Protokoll:
  - mit Fahrzeug: `…/fahrzeuge/<key>/eingriffe.jsonl`
  - ohne Fahrzeug: `<data_dir>/eingriffe-ohne-fahrzeug.jsonl`
  - eine JSON-Zeile je Ereignis: `{zeit, name, stufe, aktion, ziel, teilenummer, alt, neu, ergebnis, art}` mit `art ∈ {"eingriff","gesperrt"}`
  - `rechte::protokoll_lesen(key: &str) -> Result<Vec<Eintrag>>`
  - Datei mit `OpenOptions::append`, danach `sync_data`

- [ ] **Step 1: Tests schreiben** (in den Modulen; die Sitzung hat eine thread-lokale Test-Überschreibung `#[cfg(test)] fn test_sitzung(name, stufe) -> Wache`, damit parallele Tests sich nicht stören):
  - `lese_konto_darf_nicht_codieren_ausser_simulation`
  - `flashen_nie_auch_simulation`
  - `freigabe_schreibt_eintrag_mit_name_und_ergebnis`: die Zeile enthält `"name":"Meister"`, `"aktion":"Codieren"`, `"ergebnis":"ok"`
  - `simulation_schreibt_kein_protokoll`
  - `ohne_fahrzeug_sammelprotokoll`
  - `ohne_protokoll_keine_freigabe`: data_dir ist eine Datei statt eines Ordners → `holen` ist Err
  - `freigabe_gilt_nicht_in_anderem_thread`: in Thread A holen, Thread B fragt `aktive_freigabe()` → None
  - `leerlauf_stuft_herab` und `leerlauf_stuft_nicht_waehrend_freigabe`
  - `vcan_und_demo_sind_simulation_can0_nicht`
- [ ] **Step 2:** `cargo test -j 2 --lib rechte::` → FAIL
- [ ] **Step 3:** Implementieren
- [ ] **Step 4:** → PASS
- [ ] **Step 5:** Commit `Rechte: Sitzung, Freigabe und Eingriffsprotokoll`

---

### Task 3: Sicherheitsnetz an den Engstellen

**Files:**
- Create: `src/rechte/netz.rs`
- Modify:
  - `src/uds.rs` (`Uds::request`, vor `self.tp.send`)
  - `src/kwp.rs` (`Kwp::request`, vor `self.link.send`)
  - `src/ktunnel.rs` (`KwpK::anfrage`)
  - `src/diagnosepaket.rs` (`uds_nur_lesen`/`kwp_nur_lesen` nach `rechte::netz` verschieben und von dort re-exportieren)
  - alle Tests, die mit Mock-Transport schreiben und nun gesperrt werden (`test_freigabe` holen)

**Interfaces – Produces:**
- `pub enum Protokoll { Uds, Kwp }`
- `pub fn netz_pruefen(p: Protokoll, req: &[u8], tx: Option<u16>) -> Result<()>`:
  - Lese-Liste → Ok
  - sonst eine aktive Freigabe dieses Threads, deren Aktion den Dienst erlaubt
  - die Freigabe wurde mit `sim=true` geholt, die thread-lokale Verbindung ist aber echt → gesperrt
  - wenn gesperrt: Eintrag `art:"gesperrt"` und `Err(Gesperrt)` mit Text „Gesperrt: {Dienst} braucht eine Freigabe ({Aktion}/{Stufe})“

**Lese-Liste:**
- UDS/OBD:
  - `10 01`, `10 03`
  - `19 …`
  - `22` + gerade Anzahl Bytes
  - `3E 00`/`3E 80`
  - OBD-Modi `01–03`, `05–0A`
- KWP: `kwp_nur_lesen` plus Anpassung *lesen*, wie es `kwp::anpassung_lesen` sendet: `31 B8 01 03`, `31 BA 01 03`, `31 B9 01 03 <kanal>` (genau 4 Datenbytes). Mit Wert (`31 B9 01 03 hi lo`) ist es Schreiben.

**Dienste je Aktion** (SID-Ebene, ergänzt um Login nur mit `.mit_login()`):

| Aktion | UDS | KWP |
|---|---|---|
| FehlerLoeschen | 14, OBD 04 | 14 |
| ServiceReset | 2E, 10 xx (nicht 02) | 2E, 3B |
| Stellglied | 2F, 31 | 30, 31 |
| Grundeinstellung | 31, 10 xx (nicht 02) | 31, 10 |
| Codieren, Anpassen | 2E, 10 xx (nicht 02), 11 | 3B, 2E, 31, 10 |
| SteuergeraetLogin | 27 | 27 |
| SpeicherLesen | 23 | 23 |
| Experte | 31, 2F, 10 xx (nicht 02) | – |
| Neustart | 11 | 11 |
| Flashen | 10 02, 34–37, 3D, 31, 11 | 34–37 |

- [ ] **Step 1: Tests schreiben** (`netz.rs`):
  - `lesen_ohne_freigabe`
  - `schreiben_ohne_freigabe_gesperrt_und_protokolliert`
  - `freigabe_falsche_aktion_gesperrt` (FehlerLoeschen-Freigabe, Anfrage `2E …`)
  - `login_nur_mit_mit_login`
  - `programmiersitzung_immer_flashen`
  - `kwp_anpassung_lesen_frei_schreiben_nicht`
  - `sim_freigabe_gilt_nicht_am_echten_auto`
  - Integration über Mock-Transport: `Uds::new(&mock).write_data_by_id(...)` ohne Freigabe → `ist Gesperrt`, Mock hat **nichts** empfangen
- [ ] **Step 2:** `cargo test -j 2 --lib` → neue Tests FAIL
- [ ] **Step 3:** Implementieren und in den drei Engstellen aufrufen
- [ ] **Step 4:** `cargo test -j 2 --lib`. Jeder jetzt gesperrte bestehende Test bekommt am Anfang `let _f = rechte::test_freigabe(Aktion::…)` mit der fachlich passenden Aktion. Es werden keine Tests gelöscht. → alle PASS
- [ ] **Step 5: Rohsender-Architekturtest** `rohsender_nur_bekannte` in `netz.rs`
  - liest per `include_str!` bzw. `std::fs` alle `src/**/*.rs`
  - findet Aufrufe von `.write_frame(` sowie `CanIo`-`write(` außerhalb dieser Dateien: `can.rs`, `isotp.rs`, `tp20.rs`, `ktunnel.rs`, `usbcan.rs`, `elm327.rs`, `j2534.rs`, `doip.rs`, `replay.rs`, `fremd.rs`, `uds.rs` (`vag_sweep`), `bussperre.rs`
  - Treffer anderswo → FAIL mit Dateiname
  - die Liste mit je einem Kommentar „lesend nach Bauart: …“ versehen
- [ ] **Step 6:** Commit `Rechte: Sicherheitsnetz an UDS, KWP und K-Tunnel`

---

### Task 4: Freigaben in Bibliothek und Kommandozeile

**Files – Modify (alle schreibenden Aufrufstellen):**
- `src/service.rs` (522, 569 → ServiceReset; `aus_suche`/`in_datenbank` → `rechte::darf(ServiceAnlernen, false)` sonst Err)
- `src/backup.rs:295` (Codieren)
- `src/control.rs:257–318` (Stellglied; Routine → Grundeinstellung)
- `src/repair.rs:24,32` (FehlerLoeschen)
- `src/obd.rs:79` (FehlerLoeschen)
- `src/fremd.rs:513` (FehlerLoeschen)
- `src/login.rs:273–313` (SteuergeraetLogin)
- `src/kwp.rs` (`kurzcodierung_schreiben`, `langcodierung_schreiben` → Codieren; `anpassung_schreiben` → Anpassen; 1348ff → Grundeinstellung)
- `src/anpassung.rs` (Zurückschreiben → Anpassen)
- `src/speicher.rs` (SpeicherLesen)
- `src/main.rs` (2789 → Codieren, 2817/2845 → Experte, 3456 → FehlerLoeschen, 3473 → Neustart)
- `src/cli/*.rs` (`tp20.rs:84` → FehlerLoeschen usw.)

**Regel:**
- Funktionen, die ein `&Backend` haben, holen die Freigabe selbst mit `be.ist_simulation()`.
- Funktionen, die nur `&Uds`/`&mut Kwp` bekommen, holen sie nicht. Das tut ihr Aufrufer, und ihre Doku sagt: „braucht eine aktive Freigabe `X`“.
- `Ziel.adresse`: UDS als `"0x7E0"`, TP 2.0 als `"01"` (Hex-Adresse), Teilenummer, falls zur Hand.
- `main.rs`: beim Start `rechte::kommandozeile()`.
- `Freigabe.werte(alt, neu)` dort setzen, wo alt und neu bekannt sind (Codierung, Anpassung, Service).

- [ ] **Step 1: Tests schreiben**
  - `tests/rechte_cli.rs` (Integration, `VAG_DATA_DIR` im tempdir):
    - `ecu-werkbank -t demo` Fehler löschen → Exit 0
    - `-t demo` Codierung schreiben → Exit 0 (Simulation bis Codieren)
    - `-t demo` UDS-Download (`0x34`, falls ein CLI-Befehl dafür existiert; sonst Bibliotheks-Test mit Demo-Backend) → gesperrt
  - Bibliotheks-Tests:
    - `service_anlernen_braucht_codieren`
    - `anpassung_zurueckschreiben_protokolliert_alt_neu` (Sitzung Codieren, Demo → kein Protokoll; mit `test_sitzung` + echter-Verbindung-Merker und Mock → Eintrag)
- [ ] **Step 2:** → FAIL
- [ ] **Step 3:** Implementieren
- [ ] **Step 4:** `cargo test -j 2` (ganz) → PASS. Danach `./pc-test.sh` gegen `vcan0` (gilt als Simulation) → wie vorher grün.
- [ ] **Step 5:** Commit `Rechte: Freigaben an allen schreibenden Stellen, Kommandozeile Stufe 1`

---

### Task 5: Oberfläche – Anmeldung, Leiste, Leerlauf, Kontenverwaltung

**Files:**
- Create: `src/bin/gui/benutzer.rs`
- Modify: `src/bin/gui.rs` (`App`-Felder, `update()` vor allen Panels, obere Leiste Z. 1171ff, `Tab::Benutzer`, Reiterliste ~Z. 2190)

**Verhalten:**
- **Keine Kontendatei:** Vollbild „Ersteinrichtung“ mit Name, PIN und PIN wiederholen → `Konten::erstes_anlegen`, speichern, anmelden.
- **Kontendatei kaputt:** Fehlermeldung und Knopf „Neu einrichten“. Der Knopf benennt die alte Datei in `benutzer.toml.kaputt-<zeit>` um, löscht sie also nicht.
- **Sonst:** Anmeldefenster mit Namensliste. Ein Klick genügt für Konten ohne PIN, sonst PIN-Feld. Solange niemand angemeldet ist, ist der Rest der Oberfläche nicht bedienbar.
- **Obere Leiste**, rechts: `👤 Name · Stufe`, „Benutzer wechseln“, bei herabgestufter wirksamer Stufe `🔓 Codieren` (PIN-Dialog → `rechte::anheben`). Bei Simulation steht zusätzlich die Marke „Simulation – alles bis Codieren erlaubt“.
- **Leerlauf:** `ctx.input(|i| i.events.is_empty() && i.pointer.delta() == Vec2::ZERO)`. Der letzte Eingabezeitpunkt wird in `App` gemerkt, und jedes Bild ruft `rechte::leerlauf(...)` auf. Die Grenze steht in den vorhandenen GUI-Einstellungen (Minuten, Standard 15).
- **Reiter „👥 Benutzer“** (nur für Verwalter sichtbar):
  - Liste mit Stufe/Verwalten
  - Anlegen, Stufe ändern, PIN zurücksetzen, Löschen
  - Fehler aus `Konten` als Text
  - Stufe Flashen wählbar, mit dem Hinweis „noch ohne Funktion“
- **Fahrzeug:** Wo die GUI heute das aktuelle Fahrzeug/den Fahrzeugordner setzt, zusätzlich `rechte::fahrzeug_setzen(Some(key))`.

- [ ] **Step 1: Test schreiben** (`benutzer.rs`, reine Logik ohne egui): `anmeldung_zustand` mit den Zuständen Ersteinrichtung / Kaputt / Auswahl / Angemeldet aus `Konten::laden`-Ergebnissen
- [ ] **Step 2:** FAIL → **Step 3:** implementieren → **Step 4:** PASS, `cargo build -j 2 --bin ecu-werkbank-gui`
- [ ] **Step 5:** Sichtprüfung mit dem run-Skill bzw. `VAG_DATA_DIR=<scratchpad> ./target/debug/ecu-werkbank-gui`: Ersteinrichtung, zweites Konto (Lesen), Wechsel, 🔓, Leerlauf (Grenze testweise 1 min)
- [ ] **Step 6:** Commit `Oberfläche: Anmeldung, Benutzerleiste, Leerlauf, Kontenverwaltung`

---

### Task 6: Oberfläche – Knöpfe nach Stufe, Freigaben in GUI-Threads

**Files – Modify:**
- `src/bin/gui/kern.rs` (846/852/975 FehlerLoeschen; 1023/1024 Experte)
- `tp20_tab.rs` (156 FehlerLoeschen; Kurz- und Langcodierung, Anpassung)
- `codiersicherung.rs`
- `hintergrund.rs:555` (ServiceReset, nur Demo)
- die Reiter Service, ServiceAnzeige, Sicherheit (Login), Software (Speicher lesen), Grundeinstellung, Stellglied (`control`), Batterie (falls schreibend)

**Interfaces – Produces:**
- `App::knopf_mit_stufe(&self, ui, aktion: Aktion, button: egui::Button) -> egui::Response`
  - aktiv nur, wenn `rechte::darf(aktion, self.backend().ist_simulation())`
  - sonst ausgegraut, Hover-Text „Braucht Stufe {stufe} – 🔓 oben rechts“

**Regel:** Freigaben, die der Aufrufer holen muss (siehe Task 4), holt der Hintergrund-Thread selbst, direkt vor dem Senden. Nie im GUI-Thread holen und an einen anderen Thread geben (`!Send` verhindert das).

- [ ] **Step 1:** Mit `grep` alle Knöpfe suchen, die zu einer Aktion aus Task 4 führen, und als Checkliste in die Commit-Nachricht übernehmen
- [ ] **Step 2:** Umbauen
- [ ] **Step 3:** Sichtprüfung als Lese-Konto
  - am Demo-Fahrzeug ist alles aktiv
  - mit Transport `socketcan`/`can0` (ohne Adapter) sind die Schreibknöpfe ausgegraut
  - der freie Experten-Bereich ist bei Lese-Konten auch am echten Auto gesperrt, ein Katalog-Stellglied nicht
- [ ] **Step 4:** `cargo test -j 2` → PASS
- [ ] **Step 5:** Commit `Oberfläche: Schreibknöpfe nach Stufe, Freigaben im sendenden Thread`

---

### Task 7: Protokoll anzeigen

**Files – Modify:** `src/bin/gui/historie.rs`, `src/repair.rs` (Reparaturbericht-PDF), `src/akte.rs` (Fahrzeugakte)

**Verhalten:**
- **Historie:** neuer Abschnitt „Eingriffe“, neueste zuerst, mit Zeit, Name, Aktion, Steuergerät, alt → neu, Ergebnis. Gesperrte Versuche sind rot markiert.
- **Reparaturbericht:** Eingriffe im Zeitraum zwischen dem Vorher- und dem Nachher-Scan.
- **Fahrzeugakte:** alle Eingriffe.

- [ ] **Step 1: Tests:**
  - `akte_enthaelt_eingriffe` (PDF-Text enthält Name und Aktion)
  - `bericht_nur_eingriffe_im_zeitraum`
- [ ] **Step 2:** FAIL → **Step 3:** implementieren → **Step 4:** PASS
- [ ] **Step 5:** Commit `Eingriffsprotokoll in Historie, Reparaturbericht und Fahrzeugakte`

---

### Task 8: Pakete, Dokumentation, Version

**Files – Modify:**
- Pakete ohne Kommandozeile: `packaging/build-deb.sh`, `build-appimage.sh` (Z. 9, 32, 69), `build-windows.sh`, `build-mac.sh`, `.github/workflows/*.yml` (nur, soweit dort Paketinhalte stehen; `mockecu` bleibt, wo es heute dabei ist)
- `ROADMAP.md` (Punkt 59 wieder aufgenommen ✅; Punkt 37 und „Plan: Flashing“: Voraussetzung 0 = Stufe Flashen + Freigabe `Flashen`)
- `CHANGELOG.md`, `README.md`/`README.en.md`, `ARCHITECTURE.md` (Abschnitt Rechte/Netz)
- `docs/handbuch/inhalt_de.py`/`inhalt_en.py` (Kapitel „Benutzer und Stufen“)
- `lang/en.toml` (alle neuen Texte)
- `Cargo.toml` Version 1.10.0

- [ ] **Step 1:** Ändern
- [ ] **Step 2:** `cargo test -j 2` → PASS. Den vorhandenen Übersetzungs-Vollständigkeitstest laufen lassen, falls es einen gibt (`grep -rn "en.toml" src tests`).
- [ ] **Step 3:** `bash -n packaging/*.sh` → keine Fehler
- [ ] **Step 4:** Commit `Version 1.10.0: Benutzer und Stufen; Pakete ohne Kommandozeile`
