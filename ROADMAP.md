# Roadmap

Stand: 18.11.2026. Vergleich mit den bekannten Werkstatt- und Hersteller-Programmen
(ODIS, ISTA+, E-Sys, Xentry, Autel MaxiSys) — **nur nach dem, was diese
Programme öffentlich können**, nicht nach ihren Daten. ECUWerkbank übernimmt keine
Inhalte (Labels, Datenbanken, Flash-Dateien, Schlüssel) aus diesen Programmen.

**Grenzen eines offenen Projekts:** Hersteller-Programme leben von Daten, die nur der
Hersteller hat (Steuergeräte-Beschreibungen, Flash-Container, Online-Freischaltungen wie
SFD/FEC/Login-Server). Diese Lücke schließt ECUWerkbank über **eigene, offene Daten**:
Mitschnitte, eigene Labels, gelernte Abläufe — Schritt für Schritt und nachprüfbar.

Legende: Nutzen/Aufwand/Risiko = niedrig · mittel · hoch. Risiko = Gefahr für Auto oder Daten.
Status: ✅ erledigt · 🟡 teilweise · ⏳ offen

## Die 50 wichtigsten fehlenden Funktionen

| # | Funktion | Vorbild | Nutzen | Aufwand | Risiko | Priorität | Stufe | Status |
|---|---|---|---|---|---|---|---|---|
| 1 | UDS ECUReset (0x11) | alle | mittel | niedrig | niedrig | hoch | Quick Win | ✅ `ecu-reset` |
| 2 | UDS CommunicationControl / ControlDTCSetting (0x28/0x85) | ODIS, E-Sys | mittel | niedrig | mittel | hoch | Quick Win | ✅ Bausteine in `uds.rs` |
| 3 | UDS Download/Upload/TransferData/Exit (0x34–0x37) | ODIS, E-Sys, Xentry | hoch | niedrig | mittel | hoch | Quick Win | ✅ Bausteine in `uds.rs`; Flash-Ablauf siehe Punkt 37 |
| 4 | Fehleranzahl und erweiterte Fehlerdaten (0x19 01/06) | alle | mittel | niedrig | niedrig | hoch | Quick Win | ✅ |
| 5 | Vollständige NRC-Klartexte | alle | mittel | niedrig | niedrig | hoch | Quick Win | ✅ |
| 6 | Begrenztes Warten bei „Antwort folgt“ | – | mittel | niedrig | niedrig | hoch | Quick Win | ✅ 60 s |
| 7 | Mitschnitt als PCAP (Wireshark) / ASC | Autel, CANalyzer | mittel | niedrig | niedrig | hoch | Quick Win | ✅ `log-export` |
| 8 | DBC-Signale entschlüsseln | CANalyzer, SavvyCAN | hoch | niedrig | niedrig | hoch | Quick Win | ✅ `dbc-decode` |
| 9 | Codier-Helfer: Rückgängig / alles zurück | Werkstatt-Software, ODIS | mittel | niedrig | niedrig | hoch | Quick Win | ✅ |
| 10 | Handy-Anzeige mit Zugangsschlüssel | – | mittel | niedrig | niedrig | hoch | Quick Win | ✅ |
| 11 | TP 2.0: lange Codierung schreiben | Werkstatt-Software | hoch | mittel | hoch | hoch | 1.0 | ✅ Kennung 0x0600 (Bordnetz u. a.) und Gateway (0x9A) am Golf 6 selbst geschrieben (27.11.2026), mit Werkstattcode |
| 12 | TP 2.0: Anpassung schreiben | Werkstatt-Software | hoch | mittel | hoch | hoch | 1.0 | ✅ am Golf 6 selbst gespeichert (27.11.2026), mit Werkstattcode |
| 13 | TP 2.0: Einzelmesswerte (Funktion 09) | Werkstatt-Software | niedrig | niedrig | niedrig | mittel | 1.0 | ✅ Einzelmesswert: 🔍 an jedem Feld des Messwertblocks zeigt den Wert groß (Ampel, Sollbereich, läuft mit „Live“) |
| 14 | TP 2.0: Umgebungsbedingungen direkt | Werkstatt-Software | mittel | mittel | niedrig | mittel | 1.0 | ✅ Freeze-Frame `12 00 04 <Code>` (am Golf 6 mit Werkstattgerät-Mitschnitt geprüft): Status, Priorität, Häufigkeit, Verlernzähler, km, Datum/Zeit, weitere Messwerte; Rückfall 0x17 |
| 15 | UDS: Anpassungskanäle mit Namen + Schreiben ohne Login, wo erlaubt | Werkstatt-Software, ODIS | hoch | mittel | mittel | hoch | 1.0 | 🟡 lesen/sichern |
| 16 | UDS: Gateway-Verbauliste (neuere Gateways) | Werkstatt-Software, ODIS | hoch | mittel | niedrig | hoch | 1.0 | 🟡 ältere TP-2.0-Gateways ohne `1A 9F` (Polo 6R): Verbauliste über `22 04 A1` (Mitschnitt Werkstattgerät 05.12.2026, Format gegen den Scan geprüft); UDS-Gateway weiter offen — braucht ein Auto damit (Golf 7, Polo ab 2017) |
| 17 | Geführte Funktionen (Bremsbelag-Wechselstellung, Lenkwinkel-Grundeinstellung, Drosselklappe) | Werkstatt-Software, Autel | hoch | mittel | hoch | hoch | 1.0 | 🟡 Drosselklappe (TP 2.0) ✅ am Golf 6 selbst angelernt (27.11.2026, Ablauf aus eigenem Mitschnitt); Bremsbelag/Lenkwinkel offen |
| 18 | Service-Rückstellung für weitere Modelle | Autel, Werkstatt-Software | hoch | mittel | mittel | hoch | 1.0 | 🟡 lesen mitgeliefert für Polo 6R (6R0 920 860 J: km/Tage bis und seit Service) und Golf 6 (5K0 920 860 F: seit Service), aus eigenen Mitschnitten (`daten/community/vw/kombi-service.toml`); Rückstellwerte je Kombi-Teilenummer in der Fahrzeug-Datenbank (einmal am Auto lernen, dann für alle mit gleichem Kombi) |
| 19 | Batterie anlernen (BEM/Batteriewechsel) | Autel, ISTA+ | hoch | mittel | mittel | hoch | 1.0 | ⏳ Polo 6R (05.12.2026): Werkstattgerät zeigt weder im Gateway noch im Bordnetz Batterie-Anpassungen — dort gibt es nichts anzulernen |
| 20 | Herstellerdaten als Daten-Ordner (`manufacturers/<marke>/`) | alle | hoch | mittel | niedrig | hoch | 1.0 | ✅ abgelöst durch die Fahrzeug-Datenbank: Herstellerwissen als Datenpaket (TOML/JSON/CSV) je Quelle, Community-Daten in `daten/community/<hersteller>/`, ohne Neubau erweiterbar |
| 21 | Steuergerätebaum (Bus → Gateway → Steuergeräte) in der GUI | ODIS, ISTA+ | mittel | mittel | niedrig | mittel | 1.0 | ✅ aus der Gateway-Verbauliste, mit Abgleich zum letzten Scan (GUI + `gateway-verbauliste`); Bus 06 = Kombi-CAN, 14 = Gateway selbst (am Golf bestätigt) |
| 22 | Live-CAN-Monitor in der GUI (IDs, Rate, Änderungen) | SavvyCAN, Autel | hoch | mittel | niedrig | hoch | 1.0 | ✅ Werkzeuge → CAN-Monitor, mit Rauschfilter |
| 23 | DBC in der GUI (Signale live, ins Scope) | CANalyzer | hoch | mittel | niedrig | mittel | 1.0 | ✅ CAN-Monitor → 📈 → Live-Grafik |
| 24 | Mitschnitt abspielen (Replay auf vcan) | CANalyzer | mittel | niedrig | mittel | mittel | 1.0 | ✅ `replay` (lehnt echte Adapter ab); auf vcan0 geprüft 27.11.2026 |
| 25 | Bus-Arbeit der GUI im Hintergrund (kein Einfrieren) | – | hoch | mittel | niedrig | hoch | 1.0 | ✅ `gui/hintergrund.rs` |
| 26 | Linux-CI: Tests + Clippy + cargo audit bei jedem Push | – | hoch | niedrig | niedrig | hoch | 1.0 | ✅ `.github/workflows/pruefen.yml` |
| 27 | CLI in Gruppen-Dateien aufteilen | – | mittel | mittel | niedrig | mittel | 1.0 | ✅ `src/cli/` (7 Bereiche, main.rs 4 600 → 2 700 Zeilen); Befehlsliste bleibt in main.rs |
| 28 | Integrationstests über `vcan0` + `mockecu` | – | mittel | mittel | niedrig | mittel | 1.0 | ✅ `mockecu` auf vcan0: OBD, UDS, TP 2.0, Bericht, CAN FD, BMW-Adressierung geprüft 27.11.2026 |
| 29 | Codierung: Klartext-Assistent mit Abhängigkeiten (Bit A nur mit Bit B) | ODIS, E-Sys | hoch | mittel | mittel | mittel | 2.0 | ✅ `benoetigt`/`schliesst_aus` in Labels, Datenpaketen und Datenbank (Schema 2); Warnung im Codier-Helfer und in der CLI |
| 30 | Fahrzeug-Konfiguration als Ganzes vergleichen (vorher/nachher, zwei Autos) | E-Sys | mittel | niedrig | niedrig | mittel | 1.0 | ✅ `konfig-vergleich` (CLI) und GUI: Fahrzeug → Codier-Sicherung → „Ganze Konfiguration vergleichen“ |
| 31 | DoIP (Diagnose über Ethernet, neuere VW/BMW) | ODIS, ISTA+, E-Sys | hoch | hoch | mittel | mittel | 2.0 | 🟡 `doip.rs` (ISO 13400-2): Fahrzeugsuche per UDP, Routing Activation, Diagnose-Nachrichten mit Bestätigung, Alive-Check; Transport `-t doip --port <IP>`; gegen simuliertes Gateway getestet; **automatische Erkennung** CAN/DoIP (`erkennen`, `-t auto`, 🔎) über alle Netzwerkkarten — echtes DoIP-Fahrzeug offen |
| 32 | 29-Bit-CAN-IDs und CAN FD | Xentry, Autel | mittel | mittel | niedrig | mittel | 2.0 | 🟡 29 Bit: ISO-TP (SocketCAN), ELM327 (ATSP7), Simulation, Marken-Suche. CAN FD: ISO-TP mit 64-Byte-Frames, Längen-Escape und 32-Bit-Länge (ISO 15765-2:2016), eingeschaltet mit `VAG_CANFD=1` bei MTU 72; Zerlegung getestet — auf vcan geprüft ✅ 27.11.2026, Fahrzeugtest offen |
| 33 | K-Line (KWP1281/KWP2000 vor ~2004) | Werkstatt-Software | mittel | hoch | mittel | niedrig | 2.0 | 🟡 `kw1281.rs`: 5-Baud-Anmeldung (Break), Sync/Schlüsselwort, Blöcke mit Komplement-Quittung, Identifikation, Fehlerspeicher (Fehlerart als Protokoll `KW1281` in der Datenbank), Messwertgruppen; `kline --adresse 01` mit KKL-Kabel an `--port`; gegen simuliertes Steuergerät getestet — echtes Kabel/Auto offen. **K-Leitung im CAN-Tunnel des Gateways** (`ktunnel.rs`, KW1281 und KWP2000) am Polo 6R mit ABS und Lenkhilfe ✅ 26.11.2026 |
| 34 | J2534 Pass-Thru-Adapter (Windows) | ODIS, Xentry | hoch | hoch | mittel | mittel | 2.0 | 🟡 `j2534.rs` (Windows, J2534-1 04.04): Adapter aus der Registry, DLL laden, ISO-15765-Kanal mit Flow-Control-Filter; Transport `-t j2534 --port <Name/DLL>`, GUI-Auswahl; für Windows kompiliert — an einem echten Adapter nicht geprüft (nur 64-Bit-DLLs) |
| 35 | Weitere Marken: Basis-Diagnose Opel/Ford/Mercedes/BMW über UDS + OBD | Autel | hoch | hoch | mittel | mittel | 2.0 | 🟡 `fremd.rs` findet Steuergeräte mit 11 und 29 Bit (ISO 15765-4), löst die VW-Sammeladresse auf, OBD-Rückfall; Marke aus der Fahrgestellnummer (`marken.rs`) mit Hinweis je Marke. BMW/Mini-Adressierung (Tester 0x6F1, Adressbyte im ersten Datenbyte, ISO 15765-2 erweiterte Adressierung) in ISO-TP und Suche (nur SocketCAN), `mockecu` mit `VAG_MOCK_BMW=1`; an echten Fremdfahrzeugen noch nicht geprüft |
| 36 | ECU-Sicherung (Speicher auslesen, wo erlaubt) | Autel, Flash-Tools | mittel | mittel | mittel | mittel | 2.0 | 🟡 `speicher-lesen` (UDS 0x23, nur lesen): Bereich in Blöcken, Lücken mit Grund, Abbild .bin + Beschreibung; Simulation geprüft, echtes Steuergerät offen |
| 37 | Flash-Ablauf (siehe Abschnitt Flashing) | ODIS, E-Sys, Xentry | hoch | hoch | **hoch** | niedrig | Vision | ✅ Eigenes Flash-Modul (`src/flash/`): Flash-Plan aus BIN/HEX/S19 (mit `.flash.toml`) und aus unverschlüsselten ODX/PDX des Nutzers, Vorprüfungen, Ablauf nach ISO 14229 mit Abbruch/Wiederaufnahme, Software auslesen, Oberfläche (Reiter Flashen) und Kommandozeile (`flash plan`/`flash`); vollständig an einem simulierten Bootloader geprüft, echtes Steuergerät auf dem Tisch offen (Punkt 7) |
| 38 | Spannungsüberwachung während langer Abläufe | ODIS, ISTA+ | hoch | niedrig | niedrig | hoch | 1.0 | ✅ Prüfung vor jedem Schreiben (≥ 12,0 V) und Spannungswächter bei langen Abläufen (Anpassungen zurückschreiben: vor jedem weiteren Schreiben höchstens alle 10 s; Steuergerät stellt Wert: alle 10 s, sonst Kontrolle zurück) — beim Motor selbst keine Zwischenmessung (gleiche OBD-IDs / TP-2.0-Sperre) |
| 39 | REST-Schnittstelle (lokal, mit Schlüssel) | – | mittel | mittel | mittel | mittel | 2.0 | ✅ `ecu-werkbank api` (Datenbank, nur lesen); mit `--live` auch Live-Werte vom Auto (`/api/v1/live/obd?pids=0C,0D`, OBD-II, nur lesen) |
| 40 | Skripte (Lua oder Rhai, eingebettet) | – | mittel | mittel | mittel | niedrig | 2.0 | ✅ Rhai: `skript`, GUI Werkzeuge → Skripte; nur lesende Funktionen |
| 41 | Python-Anbindung (pyo3 oder REST) | – | mittel | mittel | niedrig | niedrig | Vision | 🟡 über REST, Beispiel `beispiele/api_abfrage.py` |
| 42 | Plugin-Schnittstelle für Fahrzeug-Funktionen | – | mittel | hoch | mittel | niedrig | Vision | 🟡 `plugins.rs`: Funktionen als Rhai-Skripte (nur lesen, wie Skripte), Decoder für UDS-Kennungen (Rechenzeit-Grenze, ohne Busfunktionen); `plugin start`, GUI Werkzeuge → Skripte |
| 43 | Fehler-Erklärung lokal (eigene Wissensbasis + Wahrscheinlichkeit aus eigener Historie) | Autel | mittel | mittel | niedrig | mittel | 2.0 | ✅ Fehlerbilder, Prüfpläne und Statistik aus der eigenen Historie (alle eigenen Fahrzeuge): wie oft aufgetreten, nach welcher Maßnahme weg (Anteil), wie oft wiedergekommen — im Prüfplan und an jedem Fehler in der GUI |
| 44 | Mitschnitt-Analyse mit Auffälligkeiten (Zeitüberschreitungen, NRC-Häufung) | – | mittel | niedrig | niedrig | mittel | 1.0 | ✅ `auffaelligkeiten.rs` im Prüfbericht (`decode-log`, GUI) |
| 45 | MDF4-/BLF-Export | CANalyzer | niedrig | hoch | niedrig | niedrig | Vision | ✅ 28.11.2026: MDF4 (`mdf.rs`, ASAM MDF 4.1; Live-Grafik „💾 Als MDF4“, `csv-mdf`; mit asammdf gegengelesen) und BLF (`spurexport.rs`, zlib-Behälter, CAN und CAN FD; `log-export --out x.blf`; mit python-can gegengelesen) |
| 46 | Dashboard / frei belegbare Instrumente | Autel | mittel | mittel | niedrig | mittel | 2.0 | ✅ Armaturen: Rundinstrument, große Zahl, Balken (Rechtsklick); Ansichten speichern/laden |
| 47 | Drag-and-Drop (Mitschnitte, Sicherungen, DBC ins Fenster ziehen) | – | niedrig | niedrig | niedrig | mittel | 1.0 | ✅ `gui/ablegen.rs` (Sicherungen nur mit Hinweis) |
| 48 | Responsive Layout (kleine Bildschirme, Tablet) | Autel | mittel | mittel | niedrig | mittel | 2.0 | ✅ bei 600×560 geprüft (Start, Fahrzeuge, Armaturen): alles bricht um, nichts abgeschnitten; Zoom mit Strg +/− |
| 49 | Berichte mit Firmenkopf / Kunde (Werkstattbetrieb) | Autel, ODIS | mittel | niedrig | niedrig | mittel | 1.0 | ✅ Firmenkopf in jeder PDF-Fußzeile (`firmenkopf`, GUI Fahrzeuge); Kunde über Kennzeichen/Notiz |
| 50 | Online-Funktionen der Hersteller (SFD, FEC, Online-Login) | ODIS, E-Sys | – | – | – | **nicht geplant** | – | ❌ nur mit Herstellerzugang, nicht offen nachbaubar |

## Erweiterung: Fahrzeug-Datenbank (Punkte 51–60)

Plan siehe unten „Plan: Fahrzeug-Datenbank“. Baut auf Punkt 20 (Herstellerdaten) auf und ersetzt ihn langfristig.

| # | Funktion | Vorbild | Nutzen | Aufwand | Risiko | Priorität | Stufe | Status |
|---|---|---|---|---|---|---|---|---|
| 51 | Datenbank-Kern: SQLite-Schema, Migrationen, Repository-Schicht | ODIS, ISTA+ | hoch | mittel | niedrig | hoch | 1.0 | ✅ `src/db/`, CLI `db` |
| 52 | Vorhandenes Wissen übernehmen (Labels, `systems.rs`, Profile, Fehlertexte) | – | hoch | mittel | niedrig | hoch | 1.0 | ✅ Adressliste + Labels übernehmbar; Fehlertexte aus der Datenbank überall sichtbar |
| 53 | Quellen- und Lizenzverwaltung je Datensatz (`data_source`) | – | hoch | niedrig | niedrig | hoch | 1.0 | ✅ `db quellen`, `db entfernen`, `darf_weitergeben` |
| 54 | Importer DBC, JSON, CSV, TOML | CANalyzer | hoch | mittel | niedrig | hoch | 1.0 | ✅ `db dbc/paket/csv/labels`, Export `db export` |
| 55 | Community-Daten als Textdateien im Repo, beim Start in die Datenbank | – | hoch | mittel | niedrig | mittel | 2.0 | ✅ `daten/community/`, `db eingebaut` |
| 56 | REST-Schnittstelle auf die Datenbank (lesen) | – | mittel | mittel | mittel | mittel | 2.0 | ✅ `db::api`; ODX/PDX-Zeilen werden nie ausgegeben |
| 57 | ODX-Import (selbst gekaufte Daten, bleiben lokal) | ODIS | hoch | hoch | mittel | mittel | 2.0 | 🟡 `db odx`: Steuergeräte, Fehler, 0x22-DIDs mit Umrechnung (IDENTICAL, LINEAR, SCALE-LINEAR mit gleichen Koeffizienten) und Einheit, Texttabellen als Wertetexte (11.12.2026), Codierbits aus 0x2E-Diensten (1 Bit, ganzes Byte, auch in STRUCTURE); nicht Abbildbares wird beim Import genannt; Teilenummer, Adresse und Anfrage-ID muss man nachtragen (ODX nennt sie nicht — aus Variantenmuster lesen, sobald eine echte Datei zum Prüfen da ist); mit echter Datei noch nicht geprüft |
| 58 | PDX-Import (ODX-Paket als ZIP) | ODIS | mittel | mittel | mittel | niedrig | 2.0 | ✅ `db odx` erkennt PDX (gespeichert/deflate) |
| 59 | Rollen und Rechte (lesen, codieren, flashen, verwalten) | ODIS | hoch | mittel | mittel | hoch | 1.10 | ✅ wieder aufgenommen (14.12.2026; am 18.11. gestrichen, jetzt für mehrere Nutzer und als Vorbereitung fürs Flashen): Konten am PC mit drei Stufen (Lesen & Werkstatt, Codieren, Flashen vorbereitet), Verwalten als Haken, PIN ab Codieren (Argon2), Rückstufung nach Leerlauf, Freigabe je Eingriff und Sicherheitsnetz an UDS, KWP, TP 2.0 und K-Tunnel, Eingriffsprotokoll je Fahrzeug (Historie, Reparaturbericht, Fahrzeugakte); Handy-Anzeige bleibt nur lesend |
| 60 | Plugin-Ordner `plugins/` (Hersteller, Importer, Decoder, Codierer, Flasher, Analyse) | – | mittel | hoch | mittel | niedrig | Vision | ✅ Ordner `<Datenordner>/plugins/<name>/plugin.toml`: Daten (Hersteller/Datenpakete/DBC über den normalen Import), Analyse-Funktionen, Decoder ✅; Codierer und Flasher werden bewusst abgelehnt (erst mit „Plan: Flashing“); eigene Importer-Formate ✅ (`[[importer]]`, Rhai → Datenpaket, 1.3.3) |
| 61 | Farben der PDF-Berichte einstellbar (Kopfbalken, Überschriften, Ampelfarben) — passend zum eigenen Firmenlogo | – | mittel | niedrig | niedrig | mittel | 2.0 | ✅ Hausfarbe im Firmenkopf (GUI-Farbwähler, „🎨 aus dem Logo“, `firmenkopf --farbe`): Titelbalken, Überschriften, Tabellenstreifen; bei heller Farbe dunkle Schrift. Ampelfarben bleiben bewusst fest (Bedeutung) |
| 62 | Scan-Abdeckung je Steuergerät („gelesen“, „Fehlerspeicher nicht lesbar“, „keine Antwort“), Wiederholung nur der offenen Geräte ergänzt den vorhandenen Scan | – | hoch | mittel | niedrig | hoch | 2.0 | ✅ Abdeckung in Bericht, PDF und Historie; „keine Antwort“ nur bei Steuergeräten aus dem Profil (die Verbauliste des Gateways nennt auch reine UDS-Kanäle); `report --nachholen` und Historie → „🔁 Offene erneut prüfen“ ergänzen den gespeicherten Scan, nur nach VIN-Prüfung; am Auto noch nicht geprüft |
| 63 | Sicherungsbrowser: Inhalt eines Archivs (Fahrzeuge, Dokumente, Datenquellen, Konflikte) vor dem Einspielen; einzelne Fahrzeuge erst in einen eigenen Datenordner | – | mittel | mittel | niedrig | mittel | 2.0 | ✅ GUI „🔍 Sicherung ansehen …“ und `datensicherung-inhalt`: je Fahrzeug neu/gleich/anders mit Dateinamen, eigene Texte, Labels, Datenquellen; einzelnes Fahrzeug einspielen (Vorhandenes bleibt) oder in eigenen Ordner außerhalb des Datenordners |
| 64 | Ereignismarker bei Probefahrten (Ruckeln, Warnlampe, Lastwechsel); zwei Fahrten am selben Ereignis ausrichten und vergleichen | – | hoch | mittel | niedrig | hoch | 2.0 | ✅ Marker in der Live-Grafik, auf dem Handy und im Terminal (Enter), Grenzwerte automatisch; CSV-Spalte „Ereignis“, Linien in Grafik und PDF; Fahrtvergleich in der GUI und `csv-vergleich` (A und B im selben Diagramm); im Auto noch nicht gefahren |
| 65 | Reparaturfall über mehrere Sitzungen (Vorher-Scan, Arbeiten, Probefahrt, Nachprüfung), nach Neustart fortsetzbar; Fahrzeug-Aktionen behalten die Identitätsprüfung | – | mittel | hoch | mittel | mittel | 2.0 | ✅ `reparaturfall.toml` im Fahrzeugordner (zieht bei Umbenennung mit); GUI setzt den Fall des aktiven Fahrzeugs nach Neustart/Wechsel fort, Probefahrt mit Notiz, Abbrechen; CLI `reparaturfall …`; Bericht mit Ablauf; Löschen/Nachprüfung prüfen weiter die VIN; am Auto noch nicht geprüft |
| 66 | Anonymisierter Diagnoseexport für Forum/Support; Vorschau, welche VINs, Kennzeichen, Notizen und Pfade entfernt werden | – | mittel | mittel | mittel | mittel | 2.0 | ✅ `anonym` und Historie → „🕶 Anonym teilen …“: VIN bis Stelle 11 (auch als Hex in Rohdaten), Kennzeichen in jeder Schreibweise, Notizen, Seriennummern/WFS-Nummern, Firmenkopf, E-Mail, Benutzer in Pfaden; Vorschau mit Anzahl; Textdateien ja, PDFs abgelehnt |
| 67 | Diagnose-Paket: offline am Auto alles für die spätere Auswertung sammeln (Scan, OBD, Software, Codierung, Kennungs-Suchlauf, Messwertblöcke, CAN-Mitschnitt, Protokoll), mit Auftragsdatei für gezielte Abfragen und Anweisungen | – | hoch | mittel | niedrig | hoch | 1.0 | ✅ `paket` und Werkzeuge → Testlauf → „📦 Diagnose-Paket“; Auftrag nur mit lesenden Diensten (vorher geprüft); Ordner + ZIP; Simulation geprüft, Auto offen (AUTOTESTS A26) |
| 68 | Virtuelles Auto aus einem Mitschnitt: Programm ohne Auto gegen echte Antworten prüfen; eingebauter Polo 6R | – | hoch | mittel | niedrig | hoch | 1.0 | ✅ `-t aufnahme:<Datei>`, `aufnahme … [--anonym]`, `-t polo6r`, GUI „Aufnahme laden…“; Lücken-Meldung; Regressionstests gegen den Polo (Verbauliste 04A1, Maske 0xAE, Lenkwinkelsensor, ABS/Lenkhilfe im Tunnel: Gespräch der Reihe nach) |

## Stufen

**Quick Wins (erledigt am 18.11.2026):** Punkte 1–10.

Alle Tests, die das Auto brauchen, stehen gesammelt in [AUTOTESTS.md](AUTOTESTS.md).

**Version 1.0 — „Golf 6 vollständig, zweites Auto geprüft“:**
11/12 am Auto bestätigen, 13–19, 20 (Herstellerdaten), 21–28, 30, 38, 44, 47, 49.
Prüfstein: Polo 6R und Golf 6 komplett ohne Werkstattgerät diagnostizierbar.

**Version 2.0 — „neuere Autos und andere Marken“:**
29, 31–36, 39, 40, 43, 46, 48.

**Langfristige Vision:** 37 (Flashen), 41, 42, 45, 60.

**Fahrzeug-Datenbank:** 51–54 zu 1.0, 55–58 zu 2.0, 59 in 1.10, 60 Vision.

## Plan: Herstellerdaten (Punkt 20)

Heute steckt Fahrzeugwissen in `systems.rs`, `kwp::tp20_name`, `profil.rs`, `grundeinstellung.rs`
und `labels/`. Ziel: ein Daten-Ordner je Hersteller, ohne neu zu bauen erweiterbar:

```
manufacturers/
  vw/        hersteller.toml   steuergeraete.toml   messwerte/   fehlertexte/   routinen.toml   codierung/
  audi/ seat/ skoda/           (erben von vw: erbt = "vw")
  bmw/ mercedes/ opel/ ford/   (zunächst nur OBD + gefundene UDS-Adressen)
```

- Inhalt nur aus eigenen Mitschnitten, offenen Normen und öffentlich freien Quellen — Herkunft je Eintrag (`quelle = "Mitschnitt Golf 6, 17.11.2026"`).
- Lesen über ein neues Modul `hersteller.rs`; die bisherigen Tabellen werden zu Standardwerten im Code und nach und nach in Dateien verschoben.
- Einzelheiten zum Dateiformat: [PLUGIN_DEVELOPMENT.md](PLUGIN_DEVELOPMENT.md).
- Langfristig werden diese Dateien zu Community-Daten der Fahrzeug-Datenbank (siehe unten, Punkte 51–60). Das Dateiformat bleibt dabei als Import erhalten.

## Plan: Flashing (Punkt 37)

Bewusst zuletzt — ein Fehler macht ein Steuergerät unbrauchbar. Voraussetzungen, bevor
überhaupt ein Byte geschrieben wird:

0. Nur Konten mit Stufe „Flashen“, jeder Ablauf mit Freigabe `Flashen` und Eintrag im
   Eingriffsprotokoll (Punkt 59, ✅ 1.10). Bis es einen Flash-Ablauf gibt, ist die Stufe
   gesperrt, und das Sicherheitsnetz lässt die Flash-Dienste (UDS 34–37, 3D, 28, 85,
   Programmiersitzung 10 02; KWP 34–37, 3D, 10 85) nicht durch.
1. Spannung laufend prüfen (≥ 12,5 V, Ladegerät Pflicht), Abbruch unter Grenzwert.
2. VIN, Teilenummer, Hardware- und Softwarestand gegen die Flash-Datei prüfen.
3. Vorher vollständige Sicherung (Codierung, Anpassungen, Identifikation).
4. Prüfsummen (CRC) der Datei und der übertragenen Blöcke; Blockzähler (in `uds::transfer_data` schon geprüft).
5. Wiederaufnahme nach Abbruch (Recovery: Bootloader-Sitzung erneut öffnen).
6. Freie/offene Flash-Dateien (z. B. selbst gebaute Firmware, BIN/HEX/S19) **und** unverschlüsselte Hersteller-Dateien,
   die der Nutzer selbst besitzt (ODX/PDX, inkl. vorherigem Auslesen der vorhandenen Software). Das Freischaltverfahren
   (SA2) kommt nur aus der Datei des Nutzers und wird nie mitgeliefert. **Nie** verschlüsselte Container (FRF o. Ä.)
   entschlüsseln, Signaturprüfungen umgehen oder die Online-Herstellerfreigabe (SVM/GeKo/SFD) nachbauen; das Projekt
   liefert keine Hersteller-Dateien oder -Verfahren mit.
7. Erst am Prüfstand (`vcan` + Simulation, dann ein Steuergerät auf dem Tisch), nie zuerst am Auto.

## Plan: Entwicklerplattform (Punkte 39–42)

1. **REST** auf Basis von `web.rs`: nur `127.0.0.1` als Standard, Schlüssel wie bei der Handy-Anzeige;
   lesen frei, schreiben nur mit Bestätigung im Programm.
2. **Skripte**: eingebettete Sprache (Rhai oder Lua über `mlua`) mit denselben Funktionen wie die CLI.
3. **Python**: über die REST-Schnittstelle (kein eigener Build nötig).

## Plan: Fahrzeug-Datenbank (Punkte 51–60)

**Ziel:** Fahrzeugwissen (Hersteller, Modelle, Steuergeräte, Kennungen, Fehler,
Codierung, Messwerte, CAN-Signale) liegt nicht mehr im Programmcode, sondern in einer
Datenbank. Der Programmkern kennt keinen Hersteller. Daten kommen aus offenen
Community-Dateien, eigenen Mitschnitten und — nur beim Nutzer — aus selbst gekauften
OEM-Daten (ODX/PDX).

### Grundsätze

- **Herstellerunabhängig, keine fest eingebauten OEM-Daten.** Das Projekt liefert nur offene Daten.
- **Offline:** alles lokal, kein Server nötig.
- **Jeder Datensatz kennt seine Quelle** (`source_id` → `data_source` mit Art, Version, Lizenz). Daraus folgt, was angezeigt, exportiert oder veröffentlicht werden darf.
- **Versionierbar:** Schema-Version mit Migrationen; Community-Daten in Git; jede Quelle mit Versionsnummer.
- **Mehrsprachig:** Texte in einer eigenen Tabelle je Sprache statt Spalten `title_de`, `title_en`.
- **Sicherheit vor Vollständigkeit:** Security Access nur als Beschreibung (Level, Länge von Seed/Key), **keine Schlüssel-Verfahren** von Herstellern. Flash-Container stehen in der Datenbank nur als Metadaten und Prüfsumme; Hersteller-Dateien und -Verfahren liefert das Projekt nie mit. Eigene unverschlüsselte Dateien (ODX/PDX) kann der Nutzer aber selbst beisteuern — verschlüsselte Container werden weiterhin nicht entschlüsselt (siehe „Plan: Flashing“).

### Datenmodell

```mermaid
erDiagram
    manufacturer ||--o{ vehicle_model : baut
    vehicle_model ||--o{ vehicle_variant : hat
    vehicle_variant }o--o{ ecu : "verbaut (vehicle_ecu)"
    manufacturer ||--o{ ecu : liefert
    ecu ||--o{ did : kennt
    ecu ||--o{ dtc : meldet
    ecu ||--o{ routine : bietet
    ecu ||--o{ coding_item : codiert
    ecu ||--o{ measurement : misst
    ecu ||--o{ security_access : schützt
    ecu ||--o{ flash_container : "Software-Stände"
    manufacturer ||--o{ can_message : sendet
    can_message ||--o{ can_signal : enthält
    data_source ||--o{ did : Quelle
    data_source ||--o{ dtc : Quelle
    data_source ||--o{ can_signal : Quelle
    text ||--o{ dtc : übersetzt
```

Tabellen wie im Vorschlag: `manufacturer`, `vehicle_model`, `vehicle_variant`, `ecu`,
`did`, `dtc`, `uds_service`, `diagnostic_session`, `security_access`, `routine`,
`coding_item`, `measurement`, `flash_container`, `can_message`, `can_signal`,
`data_source` (die Tabelle `permission` steht noch im Schema 1, wird aber nicht genutzt — die Konten von Punkt 59 stehen in `benutzer.toml`, nicht in der Datenbank). **Ergänzungen:**

| Ergänzung | Warum |
|---|---|
| `vehicle_ecu` (Variante ↔ Steuergerät, mit Diagnoseadresse) | Ein Steuergerät steckt in vielen Varianten; ohne Zwischentabelle doppelte Daten. |
| `text` (`schluessel`, `sprache`, `inhalt`) | Mehrsprachigkeit ohne Schema-Änderung je neuer Sprache. |
| `source_id` + `gueltig_ab_version` in jeder Wissenstabelle | Lizenz und Herkunft je Zeile; mehrere Quellen für dasselbe Steuergerät nebeneinander. |
| `protocol` als eigene Liste (UDS, KWP2000/TP 2.0, KWP1281, OBD) | Ältere VW-Steuergeräte (TP 2.0) haben Messwertblöcke statt DIDs; `measurement` bekommt dafür `block` und `feld`. |
| `uds_service`, `diagnostic_session` als Normdaten | Stammen aus ISO 14229, gehören keinem Hersteller; werden mit dem Programm ausgeliefert. |

### Technische Entscheidungen

| Entscheidung | Vorteil | Nachteil |
|---|---|---|
| **SQLite** (eingebettet, `rusqlite` mit `bundled`) statt PostgreSQL | eine Datei, offline, keine Installation, schnell beim Lesen, Sicherung = Datei kopieren | ein Schreiber zur Zeit (reicht für ein Desktop-Programm); für einen zentralen Community-Server später eigenes System |
| **Community-Daten als Textdateien** (TOML/JSON) im Repo, Datenbank als Zwischenspeicher | Änderungen prüfbar in Pull-Requests, Herkunft im Git-Verlauf, keine Binärdatei im Repo | beim Start oder Update einmal einlesen (wenige Sekunden) |
| **Eigene Nutzerdaten** in einer zweiten Datei (`nutzer.sqlite`) | Community-Update überschreibt nie eigene Daten; ODX-Importe bleiben getrennt und lokal | Abfragen über zwei Dateien (`ATTACH`) |
| **Migrationen** über `PRAGMA user_version` und nummerierte SQL-Dateien im Programm | einfach, ohne Zusatzwerkzeug, Test je Migration | nur vorwärts; vorher automatische Sicherung |
| **Repository- und Service-Schicht** als Rust-Module (`db/`, Traits je Bereich) | GUI, CLI und REST nutzen dieselben Funktionen; Tests mit Speicher-Datenbank | etwas mehr Code als direkte SQL-Aufrufe |
| **Importer als Rust-Trait**, zuerst fest eingebaut | sicher (kein fremder Code), schnell | neue Formate brauchen ein neues Programm, bis Punkt 60 kommt |
| **Plugins zuerst nur als Daten-Ordner**, fremder Code erst später (z. B. WASM in einer Sandbox) | fremder Code kann nichts ans Auto senden, was nicht bestätigt wird | Code-Plugins kommen spät |
| **Cache** im Speicher: nur das aktive Fahrzeug (Steuergeräte, Texte), gefüllt beim Wählen | schnelle Anzeige, wenig Speicher | erste Abfrage je Fahrzeug etwas langsamer |

### Größe und Leistung

Ausgelegt für 100 Hersteller, 10 000 Modelle, 100 000 DIDs und 1 000 000 CAN-Signale:

- 1 Mio. Signale × ca. 120 Byte sind etwa 120 MB in SQLite. Mit Index auf `can_message_id` und `(manufacturer_id, can_id)` dauert eine Abfrage weniger als 1 ms.
- **Gemessen am 18.11.2026** (Test `db::tests::grosse_datenmenge`, Release-Build): Import von 1 Mio. Signalen in 6,1 s, Abfrage aller Signale einer Botschaft 0,07 ms, Datei 133 MB.
- Volltextsuche (Fehlertexte, Namen) über SQLite **FTS5**.
- Import großer Dateien in **einer** Transaktion mit vorbereiteten Anweisungen: über 100 000 Zeilen pro Sekunde.
- `WAL`-Modus: Die GUI kann lesen, während ein Import schreibt.
- Die Datenbank wird nie vollständig in den Speicher geladen, nur das aktive Fahrzeug (siehe Cache).

### Import

| Format | Inhalt | Hinweis |
|---|---|---|
| DBC | CAN-Botschaften und -Signale | Leser vorhanden (`dbc.rs`) |
| JSON, CSV, TOML | alle Tabellen, festes Spaltenformat | auch für Community-Daten |
| ODX (ASAM MCD-2D, XML) | Steuergeräte, DIDs, Fehler, Routinen, Codierung | großer Aufwand; nur Daten, die der Nutzer rechtmäßig besitzt |
| PDX | ZIP mit ODX-Dateien | nach ODX |

Jeder Import legt einen `data_source`-Eintrag an (Art, Name, Version, Lizenz, Zeitpunkt)
und lässt sich als Ganzes wieder entfernen.

### Lizenzen

- `source_type`: `COMMUNITY`, `ODX`, `PDX`, `DBC`, `USER`, `MANUAL`.
- **COMMUNITY:** nur frei lizenzierte, nachprüfbare Daten (eigene Mitschnitte, Normen, freie Lizenzen mit Namensnennung). Sie werden mit dem Programm ausgeliefert.
- **ODX/PDX:** bleiben ausschließlich in der Nutzer-Datenbank. Sie werden nie exportiert, nie ins Repo übernommen und nie an die Community geschickt; das Programm verhindert es technisch über `source_type`. Ob die Nutzung erlaubt ist, regelt der Kaufvertrag des Nutzers.
- **Keine Daten aus Werkstatt-Programmen** (Label-Dateien, verschlüsselte Datenbanken), auch nicht über einen Importer.

### Sicherung

- Die Nutzer-Datenbank ist Teil der vorhandenen Datensicherung (ZIP). Kopiert wird über die SQLite-Backup-Schnittstelle, die auch im laufenden Betrieb eine stimmige Kopie liefert.
- Vor jeder Migration und jedem großen Import wird automatisch eine Kopie angelegt.
- Community-Daten lassen sich jederzeit aus dem Repo neu aufbauen.

### Schnittstelle (REST, mit Punkt 39)

Nur `127.0.0.1`, Schlüssel wie bei der Handy-Anzeige, Version im Pfad:

```
GET  /api/v1/hersteller                     GET  /api/v1/steuergeraete/{id}/dids
GET  /api/v1/fahrzeuge?vin=WVW…             GET  /api/v1/steuergeraete/{id}/fehler/{code}
GET  /api/v1/can/botschaften/{id}/signale   GET  /api/v1/quellen
```

Die Schnittstelle liest nur — weder Datenbank noch Auto werden verändert. Schreiben ans Auto
bleibt in der GUI und CLI mit Bestätigung.

### Projektstruktur (Ziel)

```
src/db/          schema.rs  migration.rs  repo/ (je Tabelle)  dienst/ (Abfragen für GUI/CLI/REST)  cache.rs
src/import/      mod.rs (Trait Importer)  dbc.rs  json.rs  csv.rs  toml.rs  odx.rs  pdx.rs
daten/community/ <hersteller>/*.toml      (im Repo, nur offene Daten)
plugins/         manufacturers/  importers/  decoders/  coders/  flashers/  analyzers/   (Punkt 60)
```

### Reihenfolge

1. **D1 (51, 53):** Schema, Migrationen, Repository; Tests mit Speicher-Datenbank.
2. **D2 (52):** Labels, `systems.rs`, Profile und Fehlertexte in die Datenbank; GUI und CLI lesen daraus, die alten Dateien bleiben als Import.
3. **D3 (54, 55):** Importer DBC, JSON, CSV, TOML; Community-Ordner im Repo.
4. **D4 (56):** REST lesend.
5. **D5 (57, 58):** ODX/PDX-Import, zuerst nur DIDs und Fehler.
6. **D6 (60):** Plugins; Flasher-Plugins erst, wenn „Plan: Flashing“ erfüllt ist.
