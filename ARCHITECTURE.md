# Architektur von ECUWerkbank

Stand: 18.11.2026 (Version 0.2.0 + Entwicklungsstand). Diese Datei beschreibt, wie das
Programm aufgebaut ist, wie die Daten zum Steuergerät kommen und wo man es erweitert.
Für eigene Beiträge siehe [CONTRIBUTING.md](CONTRIBUTING.md), für Erweiterungen
[PLUGIN_DEVELOPMENT.md](PLUGIN_DEVELOPMENT.md).

## Überblick

Ein Rust-Projekt, zwei Programme, eine gemeinsame Bibliothek:

| Teil | Datei | Aufgabe |
|---|---|---|
| Bibliothek `ecu_werkbank` | `src/lib.rs` + ~70 Module | Protokolle, Funktionen, Datenhaltung |
| CLI `ecu-werkbank` | `src/main.rs` (Befehle, Verteilung), `src/cli/*.rs` (Ausführung je Bereich) | ~120 Befehle (clap), dünne Schicht über der Bibliothek |
| GUI `ecu-werkbank-gui` | `src/bin/gui.rs` + `src/bin/gui/*.rs` | egui/eframe-Oberfläche |
| Prüf-Steuergerät `mockecu` | `src/bin/mockecu.rs` | UDS-Gegenstelle auf `vcan0` |

Abhängigkeiten sind bewusst wenige: `clap`, `anyhow`, `serde`/`toml`, `libc`,
`serial2`, `eframe`/`egui_plot`, `rfd`. PDF, ZIP, PCAP, DBC und HTTP sind selbst geschrieben.

## Schichten

```mermaid
flowchart TB
    subgraph Oberflaeche[Oberfläche]
        CLI[CLI src/main.rs]
        GUI[GUI src/bin/gui*]
        WEB[Handy-Anzeige src/web.rs]
    end
    subgraph Funktionen[Funktionen]
        F1[report / check / autotest / usedcar]
        F2[backup / anpassung / login / service / km]
        F3[kwp_grund / grundeinstellung / motorcheck / rekorder]
        F4[canlog / learn / spurexport / dbc]
    end
    subgraph Protokolle[Diagnoseprotokolle]
        UDS[uds.rs ISO 14229]
        KWP[kwp.rs KWP2000 / VW]
        OBD[obd.rs SAE J1979]
    end
    subgraph Transport[Transport]
        T[transport.rs Backend + Trait Transport]
        ISOTP[isotp.rs ISO 15765-2]
        TP20[tp20.rs VW TP 2.0]
        ELM[elm327.rs]
        SIM[sim.rs Simulation]
    end
    subgraph Hardware
        CAN[can.rs SocketCAN]
        SER[Seriell / TCP]
    end
    subgraph Daten[Daten]
        LBL[labels.rs eigene TOML-Labels]
        VEH[vehicle.rs / history.rs Fahrzeugordner]
        I18N[i18n.rs + lang/*.toml]
    end
    CLI --> Funktionen
    GUI --> Funktionen
    GUI --> WEB
    Funktionen --> Protokolle
    Funktionen --> Daten
    UDS --> T
    OBD --> T
    KWP --> TP20
    T --> ISOTP --> CAN
    T --> ELM --> SER
    T --> SIM
    TP20 --> CAN
    TP20 --> SIM
```

## Kommunikationswege

| Weg | Kette | Wofür | Hinweise |
|---|---|---|---|
| UDS über SocketCAN | `uds.rs` → `transport::Backend::open` → `isotp.rs` → `can.rs` | Autos ab ~2008 | Standardweg, volle Geschwindigkeit |
| UDS über ELM327 | `uds.rs` → `elm327.rs` (AT-Befehle, seriell/TCP) | billige Adapter | kein TP 2.0; Flusssteuerung per `ATFCSH/ATFCSD` |
| KWP2000 über TP 2.0 | `kwp.rs` → `tp20.rs` (Kanalaufbau 0x200, Blockgröße, ACK) → `can.rs` | VW-Konzern ~2004–2012 | nur SocketCAN oder Simulation |
| OBD-II | `obd.rs` → `transport` | alle Marken | Modi 01–0A |
| Simulation | `sim.rs` (`DemoUds`, `DemoCanIo`) | Tests, Handbuch-Bilder, Vorführung | Modelle „Demo“ und „Golf 6“ (`-t demo`, `-t golf6`) |
| Mitschnitt | `can.rs` → candump-Text → `canlog.rs` / `learn.rs` / `spurexport.rs` / `dbc.rs` | Abläufe lernen, Wireshark | nur lesen |

Wer gerade den Bus benutzt, merkt sich `bus.rs` (damit die Fahrzeug-Erkennung im
Hintergrund nicht dazwischenfunkt).

### Ablauf einer UDS-Anfrage

1. `Backend::open(tx, rx)` öffnet eine ISO-TP-Verbindung (Punkt-zu-Punkt).
2. `Uds::request(sid, daten)` sendet, wartet, behandelt:
   - `0x7F … 0x78` (Antwort folgt): weiter warten, höchstens 60 s
   - `0x7F … 0x21` (besetzt): bis zu 5× wiederholen
   - verspätete fremde Antworten: überspringen
3. Positive Antwort ohne SID zurück, sonst Fehler mit NRC-Klartext.

### Ablauf einer TP-2.0-Sitzung

1. `kwp::open_session` → `Backend::open_tp20(adresse)`: Kanalaufbau über 0x200,
   Antwort mit den Kanal-IDs, Parameter (Blockgröße, Zeiten).
2. Sitzung `0x10 0x89`, dann KWP-Dienste (`0x1A`, `0x18`, `0x21`, `0x22`, `0x31` …).
3. Kanal schließen (`0xA8`). „Vorübergehend nicht verfügbar“ wird mit Wartezeiten wiederholt.

## Module nach Aufgabe

| Gruppe | Module |
|---|---|
| Hardware/Transport | `can`, `isotp`, `tp20`, `elm327`, `transport`, `bus`, `connect`, `erkennung` |
| Protokolle | `uds`, `kwp`, `obd`, `login` |
| Rechte | `rechte` (`konten`, `sitzung`, `freigabe`, `netz`, `protokoll`) |
| Diagnose | `report`, `check`, `autotest`, `swinfo`, `verbauliste`, `systems`, `profil`, `fremd`, `readiness`, `guide`, `dtc_db`, `fehlergeruest` |
| Codierung/Anpassung | `backup`, `anpassung`, `codiertexte`, `kennungstexte`, `service`, `km`, `retrofit`, `kwp_grund`, `grundeinstellung` |
| Messen | `motorcheck`, `rekorder`, `mixture`, `dpf`, `battery`, `control`, `csvlog`, `chart`, `limits`, `trend`, `favoriten`, `messwerttexte`, `mwvorschlag` |
| CAN-Analyse | `canlog`, `auffaelligkeiten`, `learn`, `spurexport`, `dbc`, `canmonitor` |
| Daten/Ablage | `db` (Fahrzeug-Datenbank, SQLite), `labels`, `vehicle`, `history`, `datensicherung`, `notfall`, `zip`, `kalender`, `kosten`, `akte`, `wissen`, `fehlertexte`, `scanprotokoll` (Import von Auto-Scan-Texten) |
| Ausgabe | `pdf`, `web`, `i18n` |
| Test | `sim`, `bin/mockecu` |

## Datenablage

- **Datenordner** (`~/.local/share/ecu-werkbank`, über `VAG_DATA_DIR` änderbar): enthält die
  **Fahrzeug-Datenbank** `fahrzeugdaten.sqlite` und die Dokumente. Alle Daten (Fahrzeuge,
  Scans, Codier-/Anpassungs-/Software-Sicherungen, Trends, Profile, Einstellungen) liegen in
  der Datenbank, Tabelle `ablage`, Schlüssel = früherer Pfad (`src/ablage.rs` — gleiche
  Aufrufe wie `std::fs`; Pfade außerhalb des Datenordners gehen weiter aufs Dateisystem).
  Dokumente (PDF, CSV, Mitschnitte) bleiben Dateien je Fahrzeugordner. Sprache und eigene
  Sprachdateien bleiben Dateien (werden auch ohne Datenbank gebraucht), ebenso die Konten
  `benutzer.toml` (bei vergessener PIN löscht man sie) und die Eingriffsprotokolle
  `fahrzeuge/<Schlüssel>/eingriffe.jsonl`. Beim ersten Start
  werden alte Daten-Dateien übernommen und nach `vor-datenbank/` verschoben. Sicherungen
  und ZIP-Exporte schreiben die Einträge wieder als lesbare TOML-Dateien.
- **Eigene Labels und Texte**: in der Fahrzeug-Datenbank (Quelle „Eigene Labels“, Tabelle `eigener_text`). Der frühere Label-Ordner (`~/.config/…/labels`) und die Text-Dateien werden einmal übernommen (`db::labels`, `db::eigen`) und danach nicht mehr gelesen. Nie fremde Label-Dateien.
- **Fahrzeug-Datenbank** (`<Datenordner>/fahrzeugdaten.sqlite`): Schema in `src/db/schema_NNN.sql`, Migration beim Öffnen mit Kopie vorher; jede Zeile mit Quelle und Lizenz. Siehe ROADMAP „Plan: Fahrzeug-Datenbank“.
- **Sprachen**: `lang/<code>.toml` eingebaut, eigene im Datenordner unter `sprachen/`.

## Sicherheitsprinzipien im Code

- Schreiben nur mit ausdrücklicher Bestätigung (`--ja` bzw. Häkchen in der GUI).
- Vorher sichern, nachher neu lesen (Codierung, Anpassung, Kurzcodierung).
- Schreibwege, die noch nicht per Mitschnitt am Auto bestätigt sind, laufen am echten
  Auto nur als **Probelauf** (`kwp::LANGCODIERUNG_GEPRUEFT` usw.).
- Kilometerstand wird nie geschrieben (`km.rs`, Test `kilometerstand_nie_schreiben`).
- Siehe [SECURITY_REVIEW.md](SECURITY_REVIEW.md).

## Rechte: Konten, Freigabe, Sicherheitsnetz

- **Konten** (`rechte::konten`, Datei `<Datenordner>/benutzer.toml`): Name, Stufe (`Lesen` <
  `Codieren` < `Flashen`), Haken `verwalten`, PIN-Hash (Argon2id, Pflicht ab `Codieren`).
  Eine kaputte Datei gibt keine Rechte (die GUI bietet „Neu einrichten“).
- **Sitzung** (`rechte::sitzung`, prozessweit): angemeldetes Konto, wirksame Stufe (fällt nach
  Leerlauf auf `Lesen`, nie während einer Freigabe), aktives Fahrzeug. Die Kommandozeile meldet
  „Kommandozeile“ mit Stufe `Lesen` an. `darf(aktion, sim)`: `Flashen` nie (noch kein Ablauf),
  Simulation (Demo, `vcan*`) bis `Codieren`, sonst wirksame Stufe ≥ `Aktion::mindeststufe()`.
- **Freigabe** (`rechte::freigabe`, RAII, `!Send`): wer schreibt, holt sie im sendenden Thread
  (`Freigabe::holen` / `mit_freigabe`). Holen prüft `darf` und schreibt die Zeile „begonnen“ ins
  Eingriffsprotokoll — scheitert das, wird nicht geschrieben. `Drop` schreibt das Ergebnis.
  Bibliotheksfunktionen, die schreiben, halten ihre Freigabe selbst (öffentliche Funktion =
  Hülle, alter Rumpf `*_ohne_freigabe`).
- **Sicherheitsnetz** (`rechte::netz`): `Uds::request`, `Kwp::request`, `Tp20::send`,
  `KwpK::anfrage` und die geprüfte ISO-TP-Verbindung aus `Backend::open_id` rufen
  `netz_pruefen` vor jedem Senden. Erlaubt ist die Lese-Liste (fail-closed) oder ein Dienst, den
  eine aktive Freigabe dieses Threads abdeckt (Tabelle je Aktion; 0x27 nur mit Login; Flash-Dienste
  nur für `Flashen`). Sonst: Eintrag „Gesperrt“ und Fehler, nichts gesendet. Wer roh auf den Bus
  schreiben darf, steht in `ROHSENDER`; der Test `rohsender_nur_bekannte` hält die Liste aktuell.
- **Eingriffsprotokoll** (`rechte::protokoll`): JSON-Zeilen je Fahrzeug, nur angehängt, mit
  `sync_data`. Zwei Zeilen je Eingriff (gleiche `id`), `zusammenfassen` macht daraus einen
  Eintrag für Historie, Reparaturbericht und Fahrzeugakte. Simulation wird nicht protokolliert.

## GUI und Bus: Hintergrund-Arbeiter

Die GUI spricht nie direkt aus dem Zeichen-Thread mit dem Auto. Kurze Aufträge
(Fehler lesen, Codierung, Identifikation, Live-Takte) laufen über **einen**
Arbeiter-Thread (`src/bin/gui/hintergrund.rs`, `App::im_hintergrund`), der sie
der Reihe nach erledigt — nie zwei gleichzeitig auf dem Bus. Ein Auftrag
liefert eine Funktion zurück, die danach im Zeichen-Thread die Anzeige
aktualisiert. Gleiche Aufträge werden nicht doppelt angenommen (Doppelklick),
ein Absturz im Auftrag beendet den Arbeiter nicht. Lange Abläufe mit
Fortschritt (Suche, Blockscan, Stellglieddiagnose, Batterietest, PDF) haben
eigene Threads mit Kanal. Offene TP-2.0-Kanäle (`tp20::Channel`) sind `Send`
und wandern für Live-Messungen mit in den Auftrag.

Ausnahmen: die Demo-Bildschirmfotos (`VAG_TAB=…`) füllen manche Seiten beim
Start direkt — nur Simulation.

## Technische Schulden

| Stelle | Problem | Vorschlag |
|---|---|---|
| `src/main.rs` (≈2 700 Zeilen) | Ausführung schon in `src/cli/` verteilt; Befehlsliste (`enum Command`) und Verteilung (`match`) noch in einer Datei | Befehlsgruppen als Unterbefehle (`ecu-werkbank tp20 …`) — ändert die Bedienung, darum später |
| `src/bin/gui.rs` `struct App` (≈317 Felder) | ein großer Zustand für alle Seiten | je Seite eine eigene Zustands-Struktur |
| NRC-Tabellen | dreifach: `uds.rs`, `kwp.rs`, `canlog.rs` | eine gemeinsame Tabelle |
| Steuergeräte-Wissen | verteilt auf `systems.rs`, `kwp::tp20_name`, `profil.rs`, `sim.rs` | Daten-Ordner je Hersteller (siehe ROADMAP, Punkt „Herstellerdaten“) |
| `unwrap()` außerhalb von Tests (≈300) | meist Mutex/Format, wenige echte Risiken | nach und nach durch `?`/`unwrap_or_else` ersetzen |
| `canlog::Decoder` | liest ganze Datei in den Speicher | für sehr große Mitschnitte zeilenweise lesen |

## Leistung

- **TP-2.0-Suche** über alle 127 Adressen ≈ 8 s; mit Gateway-Verbauliste oder Profil nur die verbauten Kanäle.
- **ELM327**: jede Anfrage mehrere AT-Runden; für Live-Werte deutlich langsamer als SocketCAN.
- **Blockierende GUI-Aufrufe** (siehe oben) sind die spürbarste Bremse.
- **Simulation** hält einen globalen Mutex — für Tests mit `TEST_LOCK` nacheinander.
