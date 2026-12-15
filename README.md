# ECUWerkbank

🇬🇧 [English version](README.en.md)

**Diagnose & Codierung für deutsche Autos** — offenes Werkzeug in Rust für Linux, Windows und macOS.
Geeignet für Fahrzeuge von VW, Audi, Seat und Škoda. Eigenständige
Implementierung der veröffentlichten Standard-Protokolle:

- **ISO 15765-2** (ISO-TP) – Transport, selbst implementiert
- **ISO 14229** (UDS) – Diagnose-Services
- **ISO 15765-4** – CAN-Adressierung (OBD)

> **Neuer Name:** Das Projekt hieß früher **vag-diag**. Vorhandene Daten (Fahrzeuge, Scans,
> Sicherungen, eigene Labels) übernimmt ECUWerkbank beim ersten Start automatisch,
> alte Datensicherungen lassen sich weiter einspielen.

Kein proprietärer Code, keine lizenzgebundene Hardware. Unter Linux funktioniert jeder
SocketCAN-Adapter (CANable/candleLight, PCAN, MCP2515-HAT, …), unter Windows und macOS
CAN-Adapter mit candleLight-Firmware direkt über USB. Dazu überall günstige ELM327-Adapter
(mit weniger Umfang) und ein eingebautes Demo-Fahrzeug.

> **⚠ Benutzung auf eigene Gefahr.** ECUWerkbank kann in Steuergeräte schreiben
> (Codierung, Anpassungen, Service-Rückstellung, Grundeinstellung, Stellglieder).
> Falsche Werte können Funktionen am Fahrzeug verstellen oder abschalten. Vor jedem
> Schreiben kommt eine Rückfrage (im Terminal: ohne `--ja` nur Vorschau), Codierung
> und Anpassungen werden vorher gesichert. Trotzdem gilt: nur am stehenden Auto, nur
> wenn du weißt, was der Wert bewirkt. Es gibt keine Gewährleistung (siehe Lizenz).
>
> **Kilometerstand:** ECUWerkbank liest den Kilometerstand, schreibt ihn aber **nie** —
> jeder Schreibweg lehnt die km-Kennungen ab (Tachomanipulation ist strafbar,
> § 22b StVG).

## Handbuch

Ausführliche Anleitung mit Bildern (einfache Sprache):
[Deutsch: docs/handbuch/ecu-werkbank-Handbuch.pdf](docs/handbuch/ecu-werkbank-Handbuch.pdf) ·
[English: docs/handbuch/ecu-werkbank-Manual.pdf](docs/handbuch/ecu-werkbank-Manual.pdf).
Neu bauen: `python3 docs/handbuch/build_handbuch.py` (Deutsch) bzw. `… --en` (Englisch). Die
Bilder sind Fotos der GUI mit der Golf-6-Simulation; `docs/handbuch/bilder_erzeugen.sh` legt
ein Beispielfahrzeug in einem leeren Arbeitsordner an und fotografiert alle Seiten
(`VAG_SPRACHE=en` für englische Bilder). Einzeln fotografiert sich die GUI selbst und schließt sich:
`VAG_TRANSPORT=golf6 VAG_HELL=1 VAG_FENSTER=1000x880 VAG_TAB=<seite> VAG_FOTO=bild.ppm
VAG_FOTO_WARTEN=<sekunden> ecu-werkbank-gui` (`VAG_HELL` = helles Design, `VAG_FENSTER` =
Fenstergröße; Liste der Seiten im Kopf von `build_handbuch.py`). Mit eigenem
`VAG_DATA_DIR`/`VAG_LABELS`, damit keine echten Daten ins Bild kommen.

## Sprachen (Deutsch, English, eigene)

Oben rechts in der GUI: Auswahl **🌐 Sprache** (wird gemerkt). Im Terminal:
`ecu-werkbank --sprache en …` für einen Aufruf oder `ecu-werkbank sprache --setzen en` dauerhaft.
Ohne Wahl gilt die Systemsprache (`LANG`), sonst Deutsch. `VAG_SPRACHE=en` überschreibt alles.

**Neue Sprache hinzufügen (ohne Programmieren, ohne neu zu bauen):** in der Oberfläche im Sprachmenü
„➕ Eigene Sprache…“, Kürzel eingeben (z. B. `fr`), „Vorlage schreiben“ — oder im Terminal:

```
ecu-werkbank sprache --vorlage fr          # schreibt <Datenordner>/sprachen/fr.toml mit allen Texten
#   rechts übersetzen:  "Speichern" = "Enregistrer"   — leer = bleibt deutsch
#   oben  _name = "Français"  eintragen
ecu-werkbank sprache                       # zeigt alle Sprachen und wie viel übersetzt ist
```

Platzhalter wie `{n}` oder `{a}` müssen in der Übersetzung stehen bleiben. Dieselbe
Vorlage ergänzt auch eine vorhandene Sprache, wenn neue Texte dazugekommen sind (die
bisherige Datei wird als `.toml.bak` gesichert). Fest einbauen: Datei nach
`lang/<code>.toml` legen und in `src/i18n.rs` bei `EINGEBAUT` eintragen.

Für Entwickler: Texte stehen deutsch im Code. `tr!("…")` übersetzt (mit Platzhaltern:
`tr!("{n} Fehler", n = anzahl)`), `trs!("…")` liefert `&'static str`, `trn!("…")` markiert
Texte in festen Tabellen (angezeigt mit `i18n::t`), `platzhalter!` ist dasselbe ohne
Übersetzung (für Pfade und Dateiformate). `build.rs` sammelt alle markierten Texte für die
Vorlage; ein Test prüft, dass die Platzhalter in `lang/en.toml` passen.

Wird ein deutscher Text geändert oder eine Funktion entfernt, bleibt die alte
Übersetzung als „verwaister“ Eintrag liegen. Anzeigen bzw. entfernen (mit Sicherung
`.toml.bak`; Reihenfolge und Kommentare der Datei bleiben):

```
ecu-werkbank sprache --verwaist   --datei lang/en.toml
ecu-werkbank sprache --aufraeumen --datei lang/en.toml
```

Noch deutsch (auch auf Englisch): Klartexte der Fehlercodes, Namen der Steuergeräte,
Readiness- und Abgas-Testnamen, der Fehlerstatus in gespeicherten Scans, die Ratgeber-
und Lexikon-Inhalte (geführte Fehlersuche, Grundeinstellungs-Lexikon) sowie die Beschreibungen in `--help`.

Gespeicherte Daten (Scans, Wartungsposten, Trend-Namen, Ordnernamen) bleiben bewusst
deutsch, damit Vergleiche und alte Dateien in jeder Sprache funktionieren. Erkennt der
Code bestimmte Fehler (TP-2.0-Kanal kurz gesperrt, Sicherheitsabbruch des Reglers,
fehlende Umgebungsdaten), dann an einer festen Fehlerart — nie am übersetzten Text.

## Bedienung der GUI

Die GUI startet mit einer **Startseite**: Übersicht zum aktiven Fahrzeug
(km-Stand, letzter Scan, fällige Wartung, Trend-Hinweise) und Kacheln für die
häufigsten Aufgaben (Schnell-Check, Fehlerspeicher-PDF, Verbindung prüfen,
Fehlersuche, Live-Werte, Batterietest, Gemisch-Check, Gebrauchtwagen-Check,
Fahrzeugakte). Alles Weitere ist in vier Gruppen sortiert:

| Gruppe | Unterseiten |
|---|---|
| 🔧 Diagnose | Steuergeräte · Ältere Steuergeräte (TP 2.0) · OBD-II · Codierung · Prüfen & Fehlersuche · Sicherheit & Assistenz · Andere Marken |
| 📈 Messen | Live-Grafik · Batterie · Motor-Checks · Fahrt-Rekorder · bei Dieseln zusätzlich Zielbereich und Partikelfilter |
| 🚘 Fahrzeug | Fahrzeuge & Wartung · Service-Anzeige · Historie & Trends · Softwarestände · Codier-Sicherung · Nachrüstung |
| 🛠 Werkzeuge | Testlauf · CAN-Monitor · Skripte · Mitschnitt & Lernhilfe · Fahrzeug-Datenbank · Fehlerbilder & Referenz · Experten: Routine & Stellglied (UDS) |

Oben immer erreichbar: Verbindungsart, aktives Fahrzeug, 🔌 Verbindung,
✅ Schnell-Check, 📄 Fehler-PDF, Hell/Dunkel.

## Benutzer und Stufen

Mehrere Personen können ECUWerkbank an einem PC nutzen. Beim Start wählt man seinen Namen;
beim allerersten Start legt man das erste Konto an.

| Stufe | erlaubt |
|---|---|
| Lesen & Werkstatt | alles Lesen, Fehler löschen, Service-Anzeige zurückstellen, Stellglieddiagnose und Grundeinstellung aus der Datenbank |
| Codieren | zusätzlich Codieren, Anpassen, Sicherungen zurückschreiben, Steuergeräte-Login, Speicher lesen, Steuergerät neu starten, Service-Rückstellung anlernen, freier Experten-Bereich (Routine & Stellglied) |
| Flashen | zusätzlich Steuergeräte neu beschreiben (Reiter Flashen, PIN Pflicht) — freie Dateien und eigene unverschlüsselte ODX/PDX, mit Vorprüfungen, Sicherung und Protokoll (siehe „Flashen“) |

- Ab „Codieren“ braucht ein Konto eine PIN, ebenso jedes Konto, das verwaltet (mindestens 4 Zeichen,
  gespeichert nur als Argon2-Hash).
- **Verwalten** ist ein Haken am Konto: Verwalter legen Konten an, ändern Stufen und PINs
  (Werkzeuge → Benutzer). Das erste Konto ist Verwalter mit Stufe „Codieren“; ein Verwalter bleibt immer.
  „Benutzer wechseln“ ist gesperrt, solange ein Eingriff läuft.
- Nach 15 Minuten ohne Eingabe (einstellbar, 1–240) gilt nur noch „Lesen & Werkstatt“; 🔓 oben rechts
  und die PIN holen die Stufe zurück. Während eines Schreibvorgangs wird nie zurückgestuft.
- Ab dem dritten falschen PIN in Folge wartet die Anmeldung (5 s, dann doppelt so lange, höchstens 5 Minuten).
- Am Demo-Fahrzeug und an virtuellem CAN ist alles erlaubt, auch „Flashen“; das wird nicht
  protokolliert, und oben rechts steht „Simulation“. Virtuelles CAN erkennt das Programm **am Namen**:
  jedes Interface, das mit `vcan` beginnt. Ein echter Adapter darf deshalb nie so heißen.
- **Eingriffsprotokoll:** Jeder Schreibvorgang am Auto und jeder gesperrte Versuch steht in
  `fahrzeuge/<Fahrzeug>/eingriffe.jsonl` (nur ergänzt) und erscheint in der Historie, im
  Reparaturbericht und in der Fahrzeugakte. Lässt es sich nicht schreiben, wird nicht ans Auto geschrieben.
- **Sicherheitsnetz:** Schreibende Dienste gehen nur mit einer Freigabe hinaus, sonst „Gesperrt: … nichts
  gesendet“. Die Flash-Dienste (UDS 34, 36 mit Daten, 3D, 28, 85, Programmiersitzung 10 02 — auch als 10 82 —
  sowie die Lösch- und Abhängigkeitsroutine 31 … FF00/FF01) gehen nur mit der Freigabe `Flashen` hinaus;
  ohne sie bleiben sie gesperrt. Den reinen Lesepfad des Uploads (35, 36 ohne Daten, 37) darf außerdem
  „Speicher lesen“, für das Auslesen von Software.
- **PIN vergessen:** ein anderer Verwalter setzt sie neu, oder `benutzer.toml` im Datenordner löschen und
  neu einrichten.
- Das Terminal-Programm `ecu-werkbank` ist ein Entwicklungs- und Testwerkzeug ohne Konten (nicht in den
  Paketen): am echten Auto nur „Lesen & Werkstatt“, an der Simulation alles (auch „Flashen“).

## Ohne Adapter ausprobieren (Demo-Fahrzeug)

Ein simuliertes Fahrzeug ist eingebaut (UDS, TP 2.0/KWP2000 und OBD-II; Werte
ändern sich wie bei einer Fahrt, Fehlerspeicher lassen sich löschen):

```bash
./target/release/ecu-werkbank -t demo autoscan
./target/release/ecu-werkbank -t demo obd-info
./target/release/ecu-werkbank -t demo kwp-block --address 0x01 --block 1,2 --count 0
VAG_TRANSPORT=demo ./target/release/ecu-werkbank-gui      # oder in der GUI oben „Demo-Fahrzeug“
```

## Installieren

**Fertige Pakete:** [GitHub → Releases](https://github.com/dflow81/ecu-werkbank/releases/latest).
Dort liegen .deb und AppImage (Linux), das Windows-ZIP, das Mac-ZIP, das Handbuch und
`SHA256SUMS.txt` mit den Prüfsummen. Neue Versionen meldet das Programm danach selbst
(siehe „Programm-Updates“).

Aus dem Quellcode:

```bash
./packaging/install.sh          # für deinen Benutzer (~/.local), ohne sudo; Eintrag im Startmenü
./packaging/install.sh --can    # zusätzlich: CAN-Adapter beim Einstecken automatisch auf 500 kbit/s (sudo)
./packaging/build-deb.sh        # oder ein .deb-Paket bauen → sudo apt install ./target/ecu-werkbank_*.deb
./packaging/build-appimage.sh   # oder ein AppImage bauen → target/ecu-werkbank-<version>-x86_64.AppImage
```

**AppImage:** eine einzelne Datei, läuft ohne Installation. Ohne Argument startet die
Oberfläche, `… .AppImage mockecu can0` das Test-Steuergerät. Das Terminal-Programm
`ecu-werkbank` ist ein Entwicklungs- und Testwerkzeug und liegt keinem Paket bei (siehe
„Benutzer und Stufen“). Lizenzen, Credits und Handbuch liegen im AppImage unter
`usr/share/doc/ecu-werkbank/`. Es braucht mindestens die glibc des Bau-Rechners (gebaut
unter Debian 13: glibc 2.39 → Ubuntu 24.04, Linux Mint 22 und neuer). Das Pack-Werkzeug
`appimagetool` lädt das Skript beim ersten Mal von github.com/AppImage/appimagetool;
`--nur-appdir` stellt nur den Ordner zusammen, ohne zu packen.

Nach `--can` bzw. dem .deb entfallen die `sudo ip link …`-Befehle: Adapter
einstecken, fertig. Labels liegen dann in `~/.config/ecu-werkbank/labels`
(Projektordner `./labels` hat Vorrang, `VAG_LABELS` überschreibt beides),
Historie und Codierungs-Sicherungen in `~/.local/share/ecu-werkbank/`.

### Windows

```bash
./packaging/build-windows.sh    # unter Linux quer übersetzt → target/ecu-werkbank-<version>-windows-x86_64.zip
```

ZIP entpacken, `ecu-werkbank-gui.exe` starten — keine Installation. Adapter: **ELM327**
(COM-Port oder WLAN) und **CAN-Adapter mit candleLight-/gs_usb-Firmware** (candleLight,
CANable 2.0 mit candleLight-Firmware, DSD TECH SH-C30A/C31A …) direkt über USB — damit
der volle CAN-Umfang wie unter Linux: TP 2.0, KWP2000, CAN-Monitor, Mitschnitt,
Diagnose-Paket. Oben „USB-CAN (candleLight)“ wählen, Interface `can0` (zweiter Adapter
`can1`, andere Bitrate `can0@250000`, Standard 500 kbit/s). Die candleLight-Firmware meldet
sich von selbst als WinUSB-Gerät an; sonst mit Zadig „WinUSB“ zuweisen. Nicht unterstützt:
PCAN, Kvaser, CANable mit slcan-Firmware. Daten liegen in `%APPDATA%\ecu-werkbank`.
Einmalig zum Bauen nötig: `rustup target add x86_64-pc-windows-gnu` und
`sudo apt install mingw-w64`. Der USB-Treiber steckt in `src/usbcan.rs` (Protokoll wie
der Linux-Treiber `gs_usb`); `src/can.rs` hängt ihn unter Windows und macOS ein.

### macOS

Gleicher Umfang wie unter Windows (ELM327, CAN-Adapter mit candleLight-Firmware ohne
Treiber, Demo, alles ohne Auto). Gebaut wird auf einem Mac mit `./packaging/build-mac.sh`
→ `target/ecu-werkbank-<version>-macos.zip` (`ecu-werkbank.app` für Intel und Apple-Chip).
Ohne eigenen Mac baut GitHub sie: Reiter „Actions“ → „Mac-Version“ → „Run workflow“. Die
App ist nicht bei Apple registriert: beim ersten Start Rechtsklick → „Öffnen“. Daten liegen
in `~/.local/share/ecu-werkbank/`.

## Bauen

```bash
cargo build --release
```

## Testen ohne Auto (virtuelles CAN)

```bash
sudo modprobe vcan
sudo ip link add dev vcan0 type vcan
sudo ip link set up vcan0

./target/release/ecu-werkbank -i vcan0 scan
```

## Mit echtem Adapter

```bash
# Bitrate meist 500 kbit/s (Antriebs-CAN); bei manchen Bussen 100 kbit/s
sudo ip link set can0 type can bitrate 500000
sudo ip link set up can0

./target/release/ecu-werkbank -i can0 scan
./target/release/ecu-werkbank -i can0 discover --seconds 5
./target/release/ecu-werkbank -i can0 dtc   --tx 0x7E0 --rx 0x7E8
./target/release/ecu-werkbank -i can0 rdid  --tx 0x7E0 --rx 0x7E8 --did 0xF190   # VIN
./target/release/ecu-werkbank -i can0 clear --tx 0x7E0 --rx 0x7E8
```

### Bedienung in der Oberfläche

Wie beim Werkstatt-Diagnosegerät: **Diagnose → Steuergeräte**, einmal alle Steuergeräte
auslesen, dann eines anklicken. Darunter erscheinen alle Funktionen dieses Steuergeräts:
Fehler lesen/löschen, Identifikation, Messwerte, Codierung, Anpassung, Grundeinstellung
und Stellglieddiagnose (je nachdem, was das Steuergerät kann). Ein Klick springt mit
vorbelegter Adresse auf die passende Seite.

### Welcher Adapter kann was? (CAN-Interface vs. ELM327)

**CAN-Interface** = CAN-Adapter mit direktem Buszugriff (`-i can0`): unter Linux jeder
SocketCAN-Adapter, unter Windows und macOS ein Adapter mit candleLight-Firmware über USB
(oben „USB-CAN (candleLight)“). **ELM327** =
günstiger OBD-Adapter über USB, Bluetooth oder WLAN (`-t elm327`).

| Funktion | CAN-Interface | ELM327 | Hinweis |
|---|:---:|:---:|---|
| **OBD-II** (Fehler, Readiness/AU, Live-Werte, VIN, Freeze Frame) | ✅ | ✅ | herstellerunabhängig |
| **UDS-Steuergeräte** (Fehlerspeicher lesen/löschen, Identifikation, Messwerte per Kennung) | ✅ | ⚠️ | ELM327: nur Geräte mit bekannter CAN-ID (OBD-Adressen, Label-Datei, Fahrzeugprofil); Lesen am Golf 6 geprüft |
| Codierung, Anpassungen, Login (UDS) | ✅ | ⚠️ | ELM327: Codierung lesen am Golf 6 geprüft, Schreiben noch ungetestet |
| Service-Reset, Partikelfilter, Kilometerstand, Softwarestände (UDS) | ✅ | ⚠️ | ELM327: Lesen geht, Schreiben ungetestet |
| Schnell-Check, Batterietest, Gebrauchtwagen-Check | ✅ | ✅ | über OBD-II |
| **Auto-Scan aller Steuergeräte** | ✅ | ⚠️ | ELM327: nur OBD-Adressen + bekannte Geräte, kein Hersteller-Suchlauf; findet auch reine OBD-Geräte |
| Andere Marken: Steuergeräte suchen | ✅ | ⚠️ | ELM327: nur OBD-Adressen |
| **TP 2.0 / KWP2000** (ältere Fahrzeuge, z. B. Golf 6 Komfort-Geräte) | ✅ | ❌ | ELM327 kann TP 2.0 nicht |
| Messwertblöcke, ⭐ Favoriten, Blockscan | ✅ | ❌ | brauchen TP 2.0 |
| **Gateway-Verbauliste und -Codierung** (direkt aus dem Gateway) | ✅ | ❌ | geht mit dem CAN-Interface, am Golf 6 geprüft; der ELM327 kann kein TP 2.0 |
| Motor-Checks (Steuerkette, Leerlauf …), Fahrt-Rekorder | ✅ | ❌ | lesen Messwertblöcke (TP 2.0) |
| Grundeinstellung an TP-2.0-Geräten (Funktion 04) | ✅ | ❌ | erst nach einem eigenen Mitschnitt freigeschaltet; Drosselklappe am Golf 6 geprüft |
| Live-Grafik / Scope | ✅ | ⚠️ | ELM327: nur OBD- und UDS-Kanäle, keine Messwertblöcke |
| **CAN-Mitschnitt** aufnehmen, Lernhilfe aus Mitschnitt | ✅ | ❌ | braucht direkten Buszugriff |
| Auto-Erkennung (Auto an/aus, Fahrzeug automatisch wählen) | ✅ | ❌ | liest die Adapter-Zähler |
| Adapter-Prüfmodus, CAN-Zustand (BUS-OFF …) | ✅ | ❌ | nur CAN-Interface |
| Mitschnitt auswerten, Fahrzeug-Datenbank, eigene Texte, Codier-Helfer, Wartung, PDFs | ➖ | ➖ | offline, kein Adapter nötig |

✅ geht · ⚠️ geht eingeschränkt · ❌ geht nicht · ➖ braucht keinen Adapter

> **Stand der Prüfung:** Beide Adapter sind am Golf 6 getestet. Der ELM327 (USB, v1.5,
> FTDI-Chip) seit 14.11.2026 **lesend**: OBD-II (VIN, Readiness, Fehler, Live-Werte),
> Steuergeräte-Suche und die UDS-Steuergeräte mit Herstelleradresse (Kombi, Airbag,
> Climatronic, Radio: Fehlerspeicher, Codierung und erweiterte Identifikation). Am
> CAN-Interface zusätzlich per Mitschnitt mit einem Werkstatt-Diagnosegerät verglichen
> (15.11.2026): Codierungen, Fehlerarten, Messwert-Formeln und die Gateway-Verbauliste. Schreiben über
> ELM327 ist noch ungeprüft. Für ältere Fahrzeuge (TP 2.0) führt am CAN-Interface kein
> Weg vorbei. Alles lässt sich vorher ohne Auto mit `-t demo` ausprobieren.

### Erfahrungen am echten Fahrzeug (Golf 6, 2010)

- Adapter DSD TECH SH-C31x (candleLight/gs_usb): startet nach dem Einstecken
  manchmal im Update-Modus (`lsusb` zeigt „STM Device in DFU Mode“).
  Zurückholen: `sudo dfu-util -a 0 -s 0x08000000:leave` (Windows/macOS: `dfu-util` ohne
  `sudo`). `restart-ms` kennt diese Firmware nicht.
- Bus-Off sofort nach dem ersten Senden → CAN-High/-Low vertauscht.
  OBD: Pin 6 = High, Pin 14 = Low, Pin 5 = Masse.
- TP-2.0-Logikadressen sind NICHT die gewohnten Diagnoseadressen (Golf 6:
  0x09 Servolenkung, 0x1D Einparkhilfe, 0x1F Gateway, 0x20 Bordnetz,
  0x22–0x25 Türen, 0x2A Lenksäule, 0x43 Anhänger). Die Namen kommen darum aus
  der Antwort des Steuergeräts.
- Kombi, Airbag, Klima und Radio sprechen schon UDS (0x714, 0x715, 0x746,
  0x76C; Antwort = Anfrage + 0x6A). Der Scan sucht 0x700–0x7DF ab (≈ 3 s).
- Steuergeräte verlangen 10 ms Abstand zwischen Frames (T3), melden
  „beschäftigt“ (0x21) oder kennen nur 0x22 statt 0x1A — alles eingebaut.
- Polo 6R (2010): ABS (ESP8.2i) und Lenkhilfe (TRW) hängen an einer K-Leitung hinter dem
  Gateway — der Scan liest sie über den Tunnel (siehe „Weitere Anschlüsse“). Damit findet
  ECUWerkbank dort alle 12 Steuergeräte wie das Werkstattgerät.

### Schnell-Scan, Fehlertexte, Adapter automatisch

- **Schnell-Scan:** Nach dem ersten vollen Scan steht in `fahrzeuge/<VIN>/profil.toml`,
  welche Steuergeräte das Auto hat. Danach liest der Scan zuerst die VIN und fragt
  nur diese ab (Golf 6: ~10 s statt ~40 s). Voller Suchlauf: `report --voll` bzw.
  Haken „Voll-Scan“ in der GUI. Kaufcheck und Nachrüstung suchen immer alles ab.
- **Scan-Abdeckung:** Jeder Bericht nennt je Steuergerät „gelesen“, „Fehlerspeicher nicht
  lesbar“ oder „keine Antwort“ (bekanntes Steuergerät aus dem Profil, das diesmal schwieg).
  `report --nachholen` bzw. in der GUI Historie → „🔁 Offene erneut prüfen“ fragt nur diese
  Geräte noch einmal ab und ergänzt den gespeicherten Scan, mit neuem PDF. Das geht nur
  am selben Auto: Die Fahrgestellnummer wird vorher geprüft.
- **Datenabdeckung** (eigener Befund): Historie → „📚 Datenabdeckung“ bzw.
  `ecu-werkbank -f <Fahrzeug> datenabdeckung` zeigt für die Steuergeräte des Scans, welche
  Messwertfelder, UDS-Messwerte, Anpassungskanäle und Codierbeschreibungen die Datenbank kennt,
  mit Quelle — und nennt Geräte ohne Teilenummer/Adresse oder mit mehrdeutiger Zuordnung.
  **📤 Labelauftrag exportieren …** bzw. `datenabdeckung --labelauftrag auftrag.toml`
  (nur bestimmte Geräte: `--adresse 19 --adresse 46`) speichert für einen separaten Konverter,
  welchen eindeutig identifizierten Geräten Namen fehlen — nur Hersteller, Teilenummer,
  Adresse, relativer Katalogpfad und fehlende Kategorien, keine Fahrgestellnummer und kein
  Kennzeichen. Geräte mit nur angenommener Adresse werden mit Grund übersprungen. Das
  Datenpaket des Konverters kommt danach über die normale Import-Vorschau.
- **Status alter Fehlercodes** (TP 2.0/KWP) im Klartext nach ISO 14230:
  sporadisch / aktuell / wird geprüft, Warnlampe, Fehlerart-Nummer.
- **Eigene Fehlertexte:** `ecu-werkbank fehlertext --code 01627 --text "…"` oder GUI
  Werkzeuge → Fehlerbilder → „Eigene Fehlertexte“. Gilt in allen Anzeigen und PDFs.
  Viele auf einmal: `ecu-werkbank fehler-geruest` liest aus allen UDS-Steuergeräten
  **alle möglichen** Fehlercodes (nur lesen) und schreibt eine Datei zum Ausfüllen;
  danach `ecu-werkbank fehlertexte-uebernehmen <datei>`. TP 2.0 kennt diese Abfrage nicht.
- **Auto-Scan-Protokolle einlesen:** Fahrzeug → Historie & Trends → „📥 Auto-Scan-Protokolle importieren“
  (oder `ecu-werkbank autoscan-import <dateien…>`, Probelauf mit `--probe`). Auto-Scan-Protokolle
  eines Werkstatt-Diagnosegeräts als Textdatei
  (deutsch/englisch, auch alte Latin-1-Dateien) kommen mit km-Stand, Datum und allen
  Umgebungsbedingungen je Fehler in den Verlauf des Fahrzeugs (erkannt an der
  Fahrgestellnummer); ihre Fehlertexte werden eigene Fehlertexte — nur für Codes ohne
  eigenen Text. Die Protokolle und Texte bleiben in deinem Datenordner.
- **Readiness-Assistent (OBD-II):** je offenem Abgas-Test eine Fahranleitung, Fortschritt
  seit dem Löschen (km, Warmläufe, Motorlaufzeit) und — falls das Auto es meldet — welcher
  Test in der laufenden Fahrt schon geprüft wurde.
- **Namen für Messwertblöcke und Anpassungen in einem Rutsch:** Diagnose → Ältere Steuergeräte (TP 2.0) →
  „Alle Blöcke lesen (1–255)“ → „✏ Namen für alle Blöcke und Felder eintragen“ zeigt jedes
  Feld mit aktuellem Wert und Einheit zum Benennen. Fahrzeug → Codier-Sicherung →
  Anpassungen → „✏ Kennungen benennen“ listet alle Kennungen der neuesten
  Anpassungs-Sicherung (ohne Auto); die Namen erscheinen danach im Vergleich
  (`<Datenordner>/kennungstexte.toml`).
- **Eigene Messwert-Texte (TP 2.0):** Name je Block und je Feld, z. B.
  `ecu-werkbank messwerttext --adresse 01 --block 1 --feld 2 --text "Kühlmitteltemperatur"`
  oder in der GUI beim Messwertblock auf ✏. Ohne eigenen Text zeigt ECUWerkbank die Art aus
  der Umrechnungsformel mit „~“ (z. B. „~Temperatur“). Gespeichert in
  `<Datenordner>/messwerttexte.toml`; gilt in GUI, `kwp-block`, Testlauf und Kurven.
- **Blockscan:** `ecu-werkbank -i can0 kwp-blockscan --address 01` liest alle Messwertblöcke
  (1–255, nur lesen) und zeigt je Feld Wert und Art — so findest du, welche Blöcke
  dein Steuergerät überhaupt hat.
- **Namensvorschläge (Motor 01):** `ecu-werkbank -i can0 messwert-vorschlaege` prüft die
  allgemein bekannte Belegung (Block 1–4 Grundwerte, 115 Ladedruck) gegen dein
  Steuergerät: ✓ nur, wenn die Umrechnungsformel zur erwarteten Wertart passt.
  Mit `--ja` werden die passenden Namen übernommen; eigene Texte bleiben.
- **Fehlertexte ohne Label-Dateien:** Reihenfolge eigene Texte → Label-Dateien (freiwillig)
  → eingebaute OBD-Liste. Motor-Codes werden in OBD-Codes umgerechnet: 16384–17383 =
  P0000–P0999, 17408–18407 = P1000–P1999 (ältere Motoren), und bei neueren Motor-/Getriebe-
  steuergeräten (MED17) ist die Zahl der OBD-Code selbst (Golf 6: **08851 = 0x2293 = P2293**).
  Herstellerspezifische Bauteilcodes anderer Steuergeräte (01627, 00097 …) haben keine offene Liste — dafür
  eigene Texte (GUI: ✏-Knopf direkt neben Codes ohne Text). Bei UDS-Fehlern steht die genormte Fehlerart als Klartext dabei
  (z. B. „Fehlerart 13: Unterbrechung“).
- **Adapter aus dem Update-Modus automatisch zurückholen:**
  `./packaging/install.sh --can --dfu <Seriennummer>` (Seriennummer zeigt der
  Verbindungs-Assistent, solange der Adapter im Update-Modus steckt).

### Startseite, Steuergeräte-Liste, Verbindungshinweise

- **Fehler-Übersicht** auf der Startseite: neu / weiterhin / weg seit dem
  vorletzten Scan, „war früher schon einmal da“ und „kommt immer wieder“ (≥ 3 Scans).
- **Steuergeräte dieses Fahrzeugs** (Diagnose → Steuergeräte): alle Geräte aus dem
  letzten Scan mit Namen und Teilenummer; Klick → Fehler oder Identifikation live
  lesen, egal ob UDS oder TP 2.0.
- **Verbindungs-Assistent** wertet den CAN-Zustand aus: Bus-Off (Adern vertauscht?),
  Error-Passive (keine Verbindung / Zündung aus), Error-Active ohne Antwort (Auto schläft).

### Testlauf am Fahrzeug

`ecu-werkbank testlauf --km <Tachostand>` (GUI: Werkzeuge → Testlauf) liest in einem
Durchgang — nur lesend — Verbindung, VIN, alle Steuergeräte mit Fehlerspeicher,
Messwertblöcke 1–30 des Motors (mit Rohdaten) und sucht den Kilometerstand in den
UDS-Kennungen des Kombis (0x2200–22FF, 0x0200–02FF, 0x1000–10FF). Das Protokoll
landet im Fahrzeugordner unter `berichte/testlauf-….txt`.

### Diagnose-Paket: offline sammeln, später auswerten

Am Auto ohne Internet alles einsammeln, was man später zum Auswerten (oder zum Verbessern
von ECUWerkbank) braucht — **nur lesen**, Fahrzeugdaten und Historie bleiben unverändert.
GUI: Werkzeuge → Testlauf → „📦 Diagnose-Paket für später“. Terminal:

```bash
ecu-werkbank paket --notiz "Ruckeln beim Anfahren" --km 154300            # 5–15 min
ecu-werkbank paket --gruendlich --auftrag beispiele/auftrag.toml --km …   # 20–60 min
```

Ergebnis: ein Ordner `diagnosepaket-<VIN>-<Zeit>/` und daneben dasselbe als ZIP (Standard im
Datenordner unter `diagnosepakete/`, anders mit `--out`). Inhalt: `LIESMICH.md` (Übersicht,
welche Schritte geklappt haben), `protokoll.txt` (jeder Schritt mit Uhrzeit, Dauer und
vollständiger Fehlermeldung), Scan als Text/TOML/PDF, Verbauliste (auch aus dem Gateway),
OBD (Readiness, Freeze-Frame, Mode 06, alle Messwerte einmal), Softwarestände, Codierung und —
mit CAN-Interface — der **ganze CAN-Verkehr** als `mitschnitt.log` samt Klartext. Mit
`--gruendlich` zusätzlich je UDS-Steuergerät alle lesbaren Kennungen (0x0100–0FFF,
0x2000–2FFF, 0xF100–F1FF, 0xF400–F4FF in der Standardsitzung, die nicht lesbaren noch einmal in
der erweiterten Sitzung) mit dem Ablehnungsgrund der übrigen, und je TP-2.0-Steuergerät die
Identifikation roh, alle Messwertblöcke 1–255 und die Kennungen über 0x22.

**Auftrag:** eine TOML-Datei mit gezielten Abfragen (UDS-Kennungen, rohe UDS-/KWP-Anfragen,
Speicher lesen (0x23), Messwertblöcke mehrmals, OBD-Werte über Zeit) und **Anweisungen** an dich („Motor starten“,
„jetzt mit dem Werkstattgerät die Verbauliste öffnen“) — das Programm wartet dann und bleibt
vom Bus, der Mitschnitt läuft weiter. Vor dem Start wird die ganze Datei geprüft; ein
schreibender Dienst (Schreiben, Löschen, Routinen, Login, Programmiersitzung) lehnt sie ab,
bevor etwas gesendet wird. Beispiel mit allen Arten: [beispiele/auftrag.toml](beispiele/auftrag.toml).
Strg-C (bzw. „⏹ Abbrechen“) beendet nach dem laufenden Teilschritt und packt, was gelesen ist.

**Andere Marken** (Ford, Opel … — erkannt an der Fahrgestellnummer): Das Paket sucht dann wie
„Andere Marken“ (erst zuhören, nur freie Diagnose-IDs fragen) und sendet kein TP 2.0 und keine
VW-Codierabfragen; TP-2.0-Schritte eines Auftrags werden übersprungen. Auch der normale Scan
lässt TP 2.0 bei anderen Marken weg. Beispiel für den ersten Kontakt mit einem Ford:
[beispiele/auftrag-ford.toml](beispiele/auftrag-ford.toml). Kurzer Nachtrag für den Polo 6R (etwa
10 Minuten, ohne `--gruendlich`): [beispiele/auftrag-polo-kurz.toml](beispiele/auftrag-polo-kurz.toml).

### Virtuelles Auto aus einem Mitschnitt

Ein Mitschnitt (z. B. aus einem Diagnose-Paket) wird zum Auto, das antwortet wie bei der
Aufnahme — so lässt sich das ganze Programm ohne Auto gegen echte Antworten prüfen:

```bash
ecu-werkbank -t aufnahme:logs/diagnosepaket-….zip report          # auch Ordner, mitschnitt.log, mehrere mit Komma
ecu-werkbank aufnahme logs/diagnosepaket-….zip --anonym --out polo.aufnahme   # Tabelle zum Weitergeben
ecu-werkbank -t polo6r gateway-verbauliste                          # eingebaut: Polo 6R vom 05. und 06.12.2026
```

UDS wird je Sitzung beantwortet, TP 2.0 je Adresse; was öfter gelesen wurde, kommt reihum
(Messwerte ändern sich wie bei der Aufnahme). Anfragen, die nie gestellt wurden, bekommen die
häufigste Ablehnung des Steuergeräts und stehen am Ende als „Lücke“ in der Ausgabe — daraus
wird der nächste Auftrag. Die Fahrgestellnummer wird in der Simulation immer ersetzt, damit
nichts im Verlauf des echten Autos landet. GUI: Verbindung „Demo“ → Fahrzeug „Polo 6R“ oder
„Aufnahme laden…“. K-Leitungs-Geräte hinter dem Gateway (Polo: ABS, Lenkhilfe) spielen ihr
Gespräch der Reihe nach ab, wie es aufgenommen wurde.

### GUI

- Ampel oben neben dem Interface: bereit / keine Verbindung / Bus-Off / Update-Modus
  / kein Adapter (Klick öffnet den Verbindungs-Assistenten).
- Fehlende Zeichen (→ ✓ ≤ …) kommen aus den Systemschriften DejaVu Sans bzw. Noto Symbols.
- Die Steuergeräte-Seitenleiste erscheint nur noch bei Messwerten und Codierung.

### Adapter ohne Auto testen (Prüfmodus)

Der Adapter hört im Loopback-Modus seine eigenen Nachrichten; das
Demo-Steuergerät läuft dann direkt auf dem echten Adapter. ECUWerkbank erkennt
den Modus und schaltet das doppelte Linux-Echo selbst ab.

```bash
sudo ip link set can0 down
sudo ip link set can0 type can bitrate 500000 loopback on
sudo ip link set can0 up
./target/release/mockecu can0 &
./target/release/ecu-werkbank -i can0 autoscan

# zurück fürs Auto
sudo ip link set can0 down
sudo ip link set can0 type can bitrate 500000 loopback off
sudo ip link set can0 up
```

Unter Windows und macOS (USB-CAN): Umgebungsvariable `VAG_USBCAN_LOOPBACK=1` setzen, dann
`mockecu can0` und `ecu-werkbank -i can0 autoscan` wie oben. Ohne die Variable ist der
Prüfmodus aus.

## TP 2.0 / KWP2000 (ältere CAN-Fahrzeuge ~2004–2010)

```bash
./target/release/ecu-werkbank -i can0 detect                       # UDS oder TP 2.0?
./target/release/ecu-werkbank -i can0 kwp-ident --address 0x01     # Teilenummer, Bezeichnung
./target/release/ecu-werkbank -i can0 kwp-dtc   --address 0x01     # Fehlerspeicher (5-stellig + P-Code)
./target/release/ecu-werkbank -i can0 kwp-clear --address 0x01
./target/release/ecu-werkbank -i can0 kwp-block --address 0x01 --block 1 --count 0   # live, Strg-C
./target/release/ecu-werkbank -i can0 tp20 --address 0x01 --request 1a9b             # roher KWP-Request
```

In der GUI (`./target/release/ecu-werkbank-gui`) gibt es dafür den Reiter **„Ältere Steuergeräte (TP 2.0)“**:
Steuergeräte suchen (läuft im Hintergrund), Identifikation, Fehlerspeicher
lesen/löschen und Messwertblöcke live. Start-Interface vorgeben mit
`VAG_IFACE=can0`.

**⭐ Favoriten-Messwerte:** Oft gebrauchte Blöcke merkst du beim geöffneten
Messwertblock über den **Stern (☆ → ★)**. Sie erscheinen dann als Leiste über
dem Block — ein Klick öffnet und liest den Block sofort, ohne jedes Mal Adresse
und Nummer einzutippen. Entfernen über das **✖** an der Leiste oder nochmal den
Stern. Die Liste gilt geräteübergreifend (bei mehreren Autos stehen die Adressen
des jeweiligen Modells drin) und liegt in `messwert_favoriten.toml` im Datenordner.

**⚙ Grundeinstellung (Funktion 04) an TP-2.0-Steuergeräten:** Welche Anfragen der Hersteller
dafür über TP 2.0 schickt, ist nicht verlässlich veröffentlicht. ECUWerkbank rät das
nicht, sondern **lernt den Ablauf aus deinem eigenen Mitschnitt** — bis dahin ist
das Senden für dieses Steuergerät **gesperrt**:

1. Reiter „Mitschnitt & Lernhilfe“: Aufnahme starten (CAN-Interface und das Kabel
   eines Werkstatt-Diagnosegeräts über ein OBD-Y-Kabel gleichzeitig am Auto).
2. Mit dem Diagnosegerät am Steuergerät die Grundeinstellung (Funktion 04) für eine
   Gruppe einschalten, ein paar Sekunden laufen lassen, ausschalten.
3. Aufnahme stoppen. Im Reiter „Ältere Steuergeräte (TP 2.0)“ unter „⚙ Grundeinstellung“ dieselbe Gruppe
   eintragen, „📂 Mitschnitt auswerten…“, das Ergebnis prüfen und übernehmen.

Danach lässt sich jede Gruppe dieses Steuergeräts starten (mit Rückfrage), die
Werte laufen live mit, „⏹ Aus“ beendet sie. Übernommen wird nur, was das
Steuergerät im Mitschnitt bestätigt hat; beim Starten wird nur die Gruppennummer
ausgetauscht. Der Ablauf liegt im Fahrzeugordner (`grundeinstellung.toml`) — ein
am Golf gelernter Ablauf gilt nie für ein anderes Auto. Am Golf 6 geprüft: Drosselklappe
anlernen (Motor, Gruppe 60) — das Einschalten, das erst während des Abfragens kommt
(„ON“), wird mitgelernt.

Im Terminal:

```bash
ecu-werkbank -f <Fahrzeug> kwp-grundeinstellung --address 01 --gruppe 60 --lernen mitschnitt.log  # lernen
ecu-werkbank -f <Fahrzeug> kwp-grundeinstellung --address 01 --gruppe 60 --ja --sekunden 20        # ausführen
```

Im Reiter **Werkzeuge → „Experten: Routine & Stellglied (UDS)“** (UDS-Steuergeräte, Routine 0x31 und
Stellglied 0x2F) kommt vor jedem Senden eine Rückfrage; im Terminal zeigen
`routine` und `iocontrol` ohne `--ja` nur an, was gesendet würde.

`autoscan` und `report` suchen jetzt **beide Welten** ab: UDS (Labels +
OBD-Bereich) und TP 2.0 (Adressen 0x01..0x7F, ca. 8 s). Mit `--no-tp20`
überspringen.

> **Hinweis:** TP 2.0 ist vom Hersteller nicht offiziell veröffentlicht. Die
> Umsetzung in [`src/tp20.rs`](src/tp20.rs) beruht auf öffentlicher Community-Dokumentation
> und ist inzwischen an zwei Autos mit Mitschnitten eines Werkstattgeräts abgeglichen
> (Golf 6 und Polo 6R, 2010): Kanalaufbau, Timing, Identifikation, Fehlerspeicher,
> Messwertblöcke, Codierung. Andere Modelle können abweichen — ein Mitschnitt
> (`record` oder Diagnose-Paket) zeigt, was dein Auto anders macht.

### Quellen zur TP-2.0-Struktur
- Autosport Labs Forum – TP 2.0 Reverse Engineering:
  https://forum.autosportlabs.com/viewtopic.php?p=27858
- OVMS-Entwicklerliste – getestete TP-2.0-Engine (SEAT Mii):
  https://lists.openvehicles.com/archives/list/ovmsdev@lists.openvehicles.com/thread/FDVRIIZNUR765CESHVMECH73E4DF4EOC/
- NI Automotive Diagnostic Command Set – Keep-Alive/Timing:
  https://www.ni.com/docs/en-US/bundle/automotive-diagnostic-command-set-toolkit-c-api-ref/page/ndvwtpconnectiontest.html

## Fehlerspeicher als PDF

```bash
./target/release/ecu-werkbank -i can0 report --out fehlerspeicher.pdf --note "Golf 6, B-XY 123, 154.300 km"
./target/release/ecu-werkbank -t demo report --out beispiel.pdf      # Beispiel ohne Auto
```

Fragt alle Steuergeräte ab (UDS und TP 2.0) und erstellt ein A4-Protokoll:
Datum, VIN, Notiz, Übersicht aller Steuergeräte und je Steuergerät die
Fehlercodes mit deinen Klartexten und dem Status (aktuell / gespeichert /
sporadisch). Mit `--out datei.txt` entsteht stattdessen eine Textdatei.
In der GUI: **„📄 Fehler-PDF“** oben (Notiz im Reiter „Steuergeräte“), danach
„PDF öffnen“ in der Statuszeile.

## Verbauliste (verbaute Steuergeräte)

```bash
./target/release/ecu-werkbank -i can0 verbauliste                       # live vom Auto (voller Suchlauf)
./target/release/ecu-werkbank -i can0 verbauliste --no-tp20 --out liste.txt
./target/release/ecu-werkbank -f "B XY 123" verbauliste --gespeichert   # ohne Auto, aus dem letzten Scan
```

Zeigt alle verbauten Steuergeräte, nach System geordnet (Motor & Antrieb,
Fahrwerk & Assistenz, Karosserie & Komfort …), je Gerät mit Teilenummer und
Status (i.O. / Fehler / Speicher nicht lesbar), dazu eine Zusammenfassung.
Entspricht der Verbau-/Installationsliste gängiger Werkstattdiagnose — die
Namen stammen aus der Bauteil-Kennung des Steuergeräts, nicht aus einer
geratenen Nummern-Übersetzung. In der GUI im Reiter **„🔧 Steuergeräte“** unter
**„📋 Verbauliste nach System“** (mit „💾 als Textdatei speichern“).

**Direkt aus dem Gateway** (TP 2.0, nur lesen): welche Steuergeräte das Gateway
als verbaut kennt und bei welchen ein Fehler gespeichert ist — schnell, ohne
jedes Steuergerät einzeln abzufragen:

```bash
./target/release/ecu-werkbank -i can0 gateway-verbauliste
```

In der GUI unter **„📋 Verbauliste nach System“ → „🔌 Verbauliste aus dem
Gateway lesen“**. Die Gateway-Codierung liest `kwp-coding --address 1f`.
Am Golf 6 per Mitschnitt mit einem Werkstatt-Diagnosegerät verglichen
(15.11.2026): dieselben 20 Steuergeräte, dieselben 4 mit Fehler, dieselbe
Codierung.

## Schnell-Check, Batterietest, Wartung

```bash
./target/release/ecu-werkbank -f "B XY 123" -i can0 check       # Ampel: Fehler, neu/behoben, Readiness, Spannung, Wartung → PDF
./target/release/ecu-werkbank -f "B XY 123" -i can0 batterie    # Ruhe-, Start- und Ladespannung bewerten → PDF
./target/release/ecu-werkbank -f "B XY 123" wartung-vorlage     # Öl, Filter, Kerzen, Bremsflüssigkeit, HU …
./target/release/ecu-werkbank -f "B XY 123" wartung-erledigt --name öl --km 154300
./target/release/ecu-werkbank -f "B XY 123" wartung             # was ist fällig?
./target/release/ecu-werkbank -f "B XY 123" km 154300
./target/release/ecu-werkbank -f "B XY 123" teil "Bremsscheiben + Beläge vorn" --km 154300 --teilenummer 5K0698151 --notiz "ATE" --preis 189,90
./target/release/ecu-werkbank -f "B XY 123" teile               # gewechselte Teile mit Datum, km und Preis
./target/release/ecu-werkbank -f "B XY 123" tanken 42,5 --km 154800 --preis 74,30   # --teil = nicht vollgetankt
./target/release/ecu-werkbank -f "B XY 123" tankbuch            # Tankfüllungen mit Verbrauch (l/100 km, voll zu voll)
./target/release/ecu-werkbank -f "B XY 123" kosten              # gesamt, pro Monat, pro 1000 km, je Jahr
./target/release/ecu-werkbank -f "B XY 123" kalender            # Wartungstermine als .ics (Erinnerung 1 Woche vorher)
./target/release/ecu-werkbank -f "B XY 123" reparatur "Zündspule Zyl. 3 getauscht, 45 €"
./target/release/ecu-werkbank -f "B XY 123" akte                # Fahrzeugakte als PDF
./target/release/ecu-werkbank -f "B XY 123" akte-zip --out /media/usb/golf.zip
./target/release/ecu-werkbank datensicherung --ziel /media/usb/ecu-werkbank --tage 7 --behalten 8   # einrichten
./target/release/ecu-werkbank datensicherung                    # jetzt sichern (alle Fahrzeuge + eigene Labels)
./target/release/ecu-werkbank datensicherung-zurueck /media/usb/ecu-werkbank/ecu-werkbank-sicherung-….zip
./target/release/ecu-werkbank datensicherung-inhalt /media/usb/…/ecu-werkbank-sicherung-….zip   # nur ansehen
./target/release/ecu-werkbank datensicherung-zurueck <ZIP> --fahrzeug <Ordner>   # nur ein Fahrzeug (Ordnername aus …-inhalt)
./target/release/ecu-werkbank datensicherung-zurueck <ZIP> --fahrzeug <Ordner> --ordner ~/ansehen   # in eigenen Ordner
./target/release/ecu-werkbank datensicherung-zurueck <ZIP> --quelle 5   # nur eine Diagnosequelle (Nummer aus …-inhalt)
./target/release/ecu-werkbank datensicherung-zurueck <ZIP> --quelle 5 --ueberschreiben   # gleiche Quelle hier ersetzen
```

GUI: **„✅ Schnell-Check“** oben (Ergebnisfenster mit Ampel), Reiter
**„Batterie“** (Live-Kurve beim Starten), im Reiter **„Fahrzeuge“** Wartungsplan
(„✔ heute erledigt“), km-Stand, **gewechselte Teile** (Teil, Teilenummer, km,
Datum, Preis, Notiz), **Tankbuch** (Verbrauch nach der Voll-zu-voll-Methode),
**Kosten** (gesamt, pro Monat, pro 1000 km, je Jahr), **„📅 Termine in den Kalender“**
(.ics-Datei fürs Handy; überfällige Termine landen auf heute, Posten nur nach km werden
aus der bisherigen Fahrleistung geschätzt), **Fahrzeugakte (PDF)** mit Kosten und
Verbrauch und **Als ZIP sichern**. Heißt ein Teil wie ein
Wartungsposten (z. B. „Luftfilter“, auswählbar über ▼), wird der Posten mit eingetragen.
Beim Programmstart erscheint ein Hinweis, wenn beim aktiven Fahrzeug etwas fällig ist.
**Datensicherung:** oben unter „Fahrzeuge & Wartung“ → „💾 Datensicherung“ einen Ordner wählen
(USB-Stick, Cloud-Ordner). Die GUI sichert dann beim Start von selbst, wenn die letzte
Sicherung älter als eingestellt ist und der Ordner erreichbar ist; alte Sicherungen werden bis
auf die neuesten aufgeräumt. „Sicherung einspielen“ holt fehlende Dateien zurück, ohne
vorhandene zu überschreiben. **„🔍 Sicherung ansehen …“** zeigt vorher, was im Archiv steckt:
je Fahrzeug, ob es hier neu, gleich oder anders (Konflikt) ist, dazu eigene Texte, Labels und die
Datenquellen der Fahrzeug-Datenbank. Einzelne Fahrzeuge lassen sich dann gezielt einspielen oder
erst lesbar in einen eigenen Ordner legen, ohne die Daten hier anzufassen. **Umzug auf einen
neuen Rechner:** Unter „Diagnosequellen“ steht je Quelle der Sicherung, ob sie hier neu, gleich
oder ein Konflikt ist und ob sie nur lokal bleiben muss; „↩ übernehmen“ holt genau diese eine
Quelle (Kataloge, Pakete, Protokolle) mit Herkunft, Lizenz und „nur lokal“, „⇄ ersetzen“ ersetzt
eine gleiche Quelle hier ausdrücklich. Gleichnamige Quellen verschiedener Art bleiben getrennt.

**Programm-Updates:** Die GUI sieht beim Start höchstens einmal am Tag bei GitHub nach, ob es
eine neuere Version gibt (nur die Versionsnummer, ohne Konto; ohne Internet passiert nichts).
Gibt es eine, erscheint oben eine Leiste mit **„⬇ Jetzt aktualisieren“**: die passende Datei
(AppImage, .deb, Windows- oder Mac-ZIP) wird geladen, gegen die `SHA256SUMS.txt` des Releases
geprüft und erst dann eingespielt, danach „🔄 Jetzt neu starten“. Das .deb fragt dabei nach dem
Passwort. Abschalten oder von Hand suchen unter „Fahrzeuge & Wartung“ → „🔄 Programm-Updates“;
im Terminal `ecu-werkbank update` (nachsehen) bzw. `ecu-werkbank update --installieren`.
Selbst gebaut (`install.sh`): nur Hinweis, aktualisieren mit `git pull` und `./packaging/install.sh`.

Weitere Hilfen in der GUI:

- **🔎 neben jedem Fehlercode**: Websuche nach Code + Fahrzeugmodell.
- **Umgebungsbedingungen** zu Fehlern (UDS-Snapshot: z. B. km-Stand, Drehzahl) und
  **OBD-Freeze-Frame** stehen im Fehler-PDF; im Reiter OBD-II per Knopf.
- **Readiness-Assistent** (OBD-II): verfolgt live, welche Abgas-Tests noch offen
  sind, mit Fahrhinweisen, und meldet, wenn alles fertig ist.
- **Sollwerte / Ampel**: Werte außerhalb des Bereichs werden rot. Eigene Grenzen
  in den Labels (für einige OBD-Werte sind großzügige Grundwerte eingebaut):

  ```toml
  [[sollwert]]
  quelle = "kwp"   # kwp (Messwertblock) | uds (DID) | obd (PID)
  id = 1           # Block / DID / PID
  feld = 2         # nur KWP: Feld 1–4
  min = 80.0
  max = 105.0
  ```

- **Scope**: ⚠ **Warnen bei Grenzwert** (Ton + Meldung, zeichnet die 30 s davor
  und danach auf), 🚗 **Fahrtenschreiber** (startet bei laufendem Motor, speichert
  beim Abstellen CSV + PDF), 🕓 **Armaturen** (Rundinstrumente),
  📱 **Handy-Anzeige** (QR-Code mit der Handy-Kamera scannen oder die Adresse im
  Handy-Browser öffnen — gleiches WLAN; liest nur, einzige Eingabe sind die Marker-Knöpfe), **CSV dazuladen** (Aufzeichnungen übereinanderlegen).
- **Ereignismarker bei Probefahrten:** Während der Messung setzen 📍 **Ruckeln**,
  **Warnlampe**, **Lastwechsel** oder ein eigener Text einen Marker — auch über Knöpfe
  auf der Handy-Anzeige, im Terminal mit Enter (`obd-live`/`kwp-block` mit `--csv`).
  Grenzwert-Warnungen werden selbst markiert. Die Marker stehen in der CSV-Spalte
  „Ereignis“ und als senkrechte Linien in Grafik und PDF.
- **Fahrtvergleich:** 🔀 **Mit zweiter Fahrt vergleichen…** legt zwei Aufzeichnungen
  so übereinander, dass dasselbe Ereignis (z. B. „Ruckeln“ vor und nach der Reparatur)
  bei t = 0 liegt; das Ereignis je Fahrt ist wählbar. Im Terminal:
  `ecu-werkbank csv-vergleich vorher.csv nachher.csv --ereignis Ruckeln` (PDF mit A und B
  im selben Diagramm).

### Handy-Anzeige — ohne App, im Browser

```bash
./target/release/ecu-werkbank -i can0 handy                 # oder in der GUI: Scope → 📱 Handy-Anzeige
```

Den angezeigten **QR-Code mit der Handy-Kamera scannen** (in der GUI in einem kleinen
Fenster, im Terminal als Textgrafik) oder die Adresse (z. B.
`http://192.168.1.50:8088/3f9a…/`) im Handy-Browser öffnen — mit dem Schlüssel am Ende, ohne ihn zeigt der Server nichts; Handy und Laptop im gleichen WLAN — im Auto am einfachsten den
**Handy-Hotspot** einschalten und den Laptop damit verbinden. Ist die Firewall
`ufw` aktiv (Standard bei Linux Mint), einmalig freigeben:

```bash
sudo ufw allow from 192.168.0.0/16 to any port 8088 proto tcp   # nur lokales Netz
sudo ufw allow from 172.16.0.0/12 to any port 8088 proto tcp    # iPhone-Hotspot (172.20.10.x)
```

## Diagnose: Prüfergebnisse, Gemisch, Trends, frühere Reparaturen

ECUWerkbank ist ein Diagnose-Werkzeug — es steckt nicht ständig am Auto. Alles
wird pro Diagnose-Termin im Fahrzeugordner auf dem Laptop gespeichert; aus
mehreren Terminen entstehen die Trends.

```bash
./target/release/ecu-werkbank -i can0 obd-tests                 # Mode 06: wie knapp sind Kat, Lambdasonden … an der Grenze? Aussetzer je Zylinder
./target/release/ecu-werkbank -f "B XY 123" -i can0 gemisch     # Leerlauf vs. 2500 1/min → Falschluft / Kraftstoffdruck / zu fett
./target/release/ecu-werkbank -f "B XY 123" trends              # Verläufe + Hinweise auf schleichende Verschlechterung
./target/release/ecu-werkbank -t demo --demo-muster "fehler=falschluft" gemisch --seconds 5   # Demo
```

- **Prüfergebnisse (Mode 06):** Wert, Grenzen und Reserve je Test; „knapp“ unter
  25 % Reserve; ein Zylinder mit deutlich mehr Aussetzern wird gemeldet.
  Genormt, funktioniert an jedem Benziner mit OBD-II. Die Grenzen liefert das
  Motorsteuergerät selbst. **Herstellertests** (Test-Nummer ab 0x80, z. B. „Lambdasonde
  B1 S2 · Test 0x81“) sind nicht veröffentlicht — oft Zähler oder Verhältnisse, die normal
  nah an einer Grenze liegen. Sie zählen darum nur als bestanden/nicht bestanden, nie als
  „knapp“. Jeder Schnell-Check und Kaufcheck speichert alle Prüfwerte roh im Scan
  (`[[pruefwerte]]`: mid, tid, wert, min, max), damit man sie später nachprüfen kann.
- **Gemisch-Assistent:** vergleicht die Gemischkorrektur im Leerlauf und bei
  erhöhter Drehzahl. Mager nur im Leerlauf ⇒ Falschluft; mager überall ⇒
  Kraftstoffversorgung/Luftmassenmesser; fett im Leerlauf ⇒ Tankentlüftung/
  Einspritzventil. Mit Hubraum (Reiter Fahrzeuge) zusätzlich Luftmassen-Check.
  Richtwerte, keine Bauteilprüfung. Diesel melden meist keine Gemischwerte.
- **Trends:** Schnell-Check, Batterietest und Gemisch-Assistent speichern ihre
  Werte (`trends.toml` im Fahrzeugordner). Ab 3 Terminen erkennt ECUWerkbank z. B.
  sinkende Batteriespannung, wachsende Gemischkorrektur, steigende Aussetzer
  oder schrumpfende Reserve des Katalysators. Steht im Schnell-Check, in der
  Historie (Abschnitt Trends, mit Verlaufskurve) und in der Fahrzeugakte.
- **Frühere Reparaturen:** Kommt ein Fehlercode wieder, zeigt ECUWerkbank deine
  Reparatur-Notiz von damals — auch von anderen deiner Fahrzeuge — unter dem
  Code, im Fehler-PDF und als Warnung im Schnell-Check.

In der GUI: Reiter **„Diagnose“**.

## Motor-Checks, Fahrt-Rekorder, Anpassungen

GUI: **Messen → Motor-Checks** und **Messen → Fahrt-Rekorder**; Anpassungen auf
der Seite **Fahrzeug → Codier-Sicherung**. Alles nur lesend, über die
Messwertblöcke des Motors (TP 2.0, Adresse 01). Welcher Block/Feld es bei deinem
Motor ist, legst du einmal je Fahrzeug fest (`motorcheck.toml` im Fahrzeugordner);
„Kandidaten suchen“ bzw. `kwp-blockscan` zeigt passende Felder.

- **Steuerkette** (gerade beim 1.4 TSI CAXA ein Thema): Phasenlage der Nockenwelle
  betriebswarm im Leerlauf, als Trend. Die erste Messung ist der Bezugswert;
  wandert der Wert um 2° bzw. 4° weg, kommt ein Hinweis bzw. eine Warnung. Dazu
  die genormten Fehler P0016/P0017/P0011/P0014.
- **Ladedruck / Kraftstoffdruck:** im 3. Gang voll beschleunigen, ECUWerkbank schreibt
  Soll und Ist mit und bewertet die Lücke (Ladedruck 100/200 mbar, Kraftstoff
  7 %/15 %; die erste Sekunde zählt als Ansprechzeit). Standard für Ladedruck:
  Block 115 Feld 3/4. Grenzen sind eigene, vorsichtige Schätzungen.
- **Fahrt-Rekorder:** Blöcke laufen mit, Ringpuffer; bei neuem Motorfehler, einer
  Grenze (`003/4>40`) oder „Merken“ werden Vorlauf + Nachlauf als CSV gespeichert
  (`rekorder/` im Fahrzeugordner).
- **Anpassungen sichern:** alle lesbaren Kennungen 0x0100–0x04FF und 0x2000–0x24FF
  jedes UDS-Steuergeräts; Vergleich vorher/nachher zeigt geänderte Kennungen.

```bash
./target/release/ecu-werkbank -i can0 kette --feld 093/2          # Feld merken + messen
./target/release/ecu-werkbank -i can0 kette                       # später wiederholen
./target/release/ecu-werkbank -i can0 druckpruefung --art ladedruck --sekunden 20
./target/release/ecu-werkbank -i can0 rekorder --bloecke 1,2,3,115 --grenze "001/2>110"
./target/release/ecu-werkbank -i can0 anpassung-sichern
./target/release/ecu-werkbank anpassung-vergleich
```

## Gebrauchtwagen-Check, Fehlersuche, Reparatur, Verbindung, Lernhilfe

```bash
./target/release/ecu-werkbank -i can0 kaufcheck --note "Inserat XY"   # gelöschte Fehler? Tacho? Fahrgestellnummern? → PDF Kaufberatung
./target/release/ecu-werkbank -f WVWZZZ1KZAM000017 kaufcheck --aus-scan   # ohne Auto: aus dem letzten gespeicherten Scan (GUI: „📄 Aus letztem Scan“)
./target/release/ecu-werkbank pruefplan P0301                         # geführte Fehlersuche
./target/release/ecu-werkbank -f "B XY 123" -i can0 reparaturfall beginnen   # Vorher-Stand, Fall wird gespeichert …
./target/release/ecu-werkbank reparaturfall arbeiten "Zündspule Zyl. 3 erneuert"
./target/release/ecu-werkbank -i can0 reparaturfall loeschen --ja     # … nur am selben Auto (VIN) …
./target/release/ecu-werkbank reparaturfall probefahrt "20 km, kein Ruckeln"
./target/release/ecu-werkbank reparaturfall                           # Stand und nächster Schritt
./target/release/ecu-werkbank -f "B XY 123" -i can0 reparaturbericht  # Nachprüfung → PDF, Fall abgeschlossen
#   VIN nicht lesbar, aber sicher dasselbe Auto: --ohne-vin (PDF: „nicht bestätigt“)
./target/release/ecu-werkbank -i can0 verbindung                      # Adapter/Bitrate/Steuergeräte prüfen
./target/release/ecu-werkbank lernen mit-aktion.log --vergleich ohne-aktion.log --out gelernt.toml
./target/release/ecu-werkbank -t demo --demo-muster "kauf=manipuliert" kaufcheck   # Demo: manipuliertes Auto
```

- **Gebrauchtwagen-Check:** „Strecke/Warmläufe seit Fehlerlöschen“ (kürzlich
  gelöscht?), Kilometerstand aus Motor, Kombiinstrument und Fehlerspeicher
  (Fehler bei höherem km-Stand als der Tacho ⇒ Manipulation?), gleiche
  Fahrgestellnummer in allen Steuergeräten (sonst getauscht), Readiness,
  Abgas-Tests, Batterie. Plausibilitätsprüfung, kein Gutachten.
- **Geführte Fehlersuche:** Prüfpläne für Gemisch, Aussetzer, Katalysator,
  Lambdasonden, Luftmassenmesser, Thermostat, Ladedruck, AGR, Tankentlüftung,
  Geber, Bordspannung, Datenbus; Schritte öffnen das passende Werkzeug,
  Ergebnis als Reparatur-Notiz.
- **Reparatur-Modus:** vorher sichern → reparieren → alle Fehler löschen →
  Probefahrt (Readiness) → nachher prüfen → **Reparaturbericht** (PDF). Der
  **Reparaturfall** bleibt gespeichert und geht nach einem Neustart oder an einem
  anderen Tag weiter (Arbeiten, Löschen, Probefahrten stehen als Ablauf im Bericht).
  Löschen und Nachprüfung prüfen trotzdem jedes Mal die Fahrgestellnummer.
- **Verbindungs-Assistent:** findet CAN-Interfaces, prüft „aktiv“, Bitrate,
  ELM327-Port und Rechte, und ob Steuergeräte antworten — mit Befehl zur Abhilfe.
- **Lernhilfe:** schlägt aus einem Werkstatt-Mitschnitt Label-Einträge vor
  (Stellfunktionen, Codier-Bits, Anpassungen, Messwerte) — damit werden
  „Steuergerät stellt selbst“ und Codier-Labels für dein Auto möglich.

In der GUI: Reiter **„Diagnose“** (Gebrauchtwagen-Check, Fehlersuche,
Reparatur-Modus), **„🔌 Verbindung“** oben, Lernhilfe im Reiter **„Mitschnitt“**.

## Softwarestände, Nachrüstung, Codier-Helfer, Partikelfilter, Fehlerbilder, Sicherheit

```bash
./target/release/ecu-werkbank -f "B XY 123" -i can0 software                              # Teile-/SW-/HW-Stände, Vergleich zum letzten Mal
./target/release/ecu-werkbank -f "B XY 123" -i can0 nachruestung --name AHK --phase vorher
./target/release/ecu-werkbank -f "B XY 123" -i can0 nachruestung --name AHK --phase nachher --notiz "Westfalia, codiert"
./target/release/ecu-werkbank -i can0 codier-bit --tx 0x7E0 --rx 0x7E8 --byte 1 --bit 2 --wert ein --ja   # mit Sicherung vorher
./target/release/ecu-werkbank -f "B XY 123" -i can0 dpf                                   # Partikelfilter (Kennungen im Fahrzeug, [dpf])
./target/release/ecu-werkbank -f "B XY 123" wissen --code P0300 --neu "meist Zündspule"   # eigenes Fehlerbild
./target/release/ecu-werkbank -f "B XY 123" wissen --code P0300                           # Treffer
./target/release/ecu-werkbank -i can0 sicherheit                                          # Airbag, ESP, Assistenz (nur lesen)
```

- **Softwarestände:** Teilenummer, Software-/Hardwarestand, Systemname und
  Seriennummer je Steuergerät; der Vergleich zeigt getauschte, neu programmierte,
  neue oder fehlende Steuergeräte. Auch in der Fahrzeugakte.
- **Nachrüst-Assistent:** vorher Scan + Codierung sichern, einbauen, nachher
  vergleichen (neue Steuergeräte, neue Fehler, Codierungsänderungen) → PDF.
- **Codier-Helfer** (Seite „Codierung“): Steuergerät aus der letzten
  Codier-Sicherung wählen oder vom Steuergerät lesen, alle Bytes als Bits
  sehen und schalten, **jedem Bit und Byte selbst einen Namen geben** (✏),
  Liste der geänderten Bits, Schreiben mit automatischer Sicherung und Kontrolle.
  Siehe „Eigene Codiertexte“.
- **Partikelfilter:** Rußbeladung, km seit Regeneration, Differenzdruck,
  Abgastemperatur mit Ampel und Fahrhinweisen. Die Kennungen sind
  motorspezifisch (aus Mitschnitt/Lernhilfe) und werden je Fahrzeug gespeichert.
- **Fehlerbilder:** eigene Erfahrungen je Modell und Code; erscheinen in der
  Fehlersuche, zusätzlich Reparaturen gleicher Modelle.
- **Sicherheit & Assistenz:** Airbag, Bremsen/ESP, Lenkung, Parkbremse und
  Assistenzsysteme gruppiert, mit Fehlern und Umgebungsdaten — nur lesend.

## Zielbereich: Drehzahl (oder andere Werte) halten oder schwanken lassen

Muster: `halten:2500`, `schwanken:2000:3000:10` (zwischen 2000 und 3000, alle 10 s),
`rampe:800:3000:20` (in 20 s von 800 auf 3000).

**1. Fahrer-Assistent** — du hältst den Wert selbst mit dem Gaspedal; große
Anzeige „MEHR GAS / WENIGER GAS / IM BEREICH“, Ton wenn länger daneben, Anteil
„im Bereich“, auch auf dem Handy. Funktioniert an jedem Auto:

```bash
./target/release/ecu-werkbank -i can0 ziel --muster halten:2500 --toleranz 150
./target/release/ecu-werkbank -i can0 ziel --pid 0D --muster schwanken:50:80:30 --toleranz 5   # Geschwindigkeit
```

**2. Steuergerät stellt selbst** (Werkstattfunktion, z. B. Leerlaufdrehzahl
anheben). **Nur im Stand.** Abbruch automatisch bei Fahrt, Überschreitung der
Grenze, Kommunikationsfehlern, Zeitlimit, Strg-C bzw. NOT-AUS — danach bekommt
das Steuergerät die Kontrolle zurück. Die Kennungen sind je Motorsteuergerät
verschieden und kommen aus einem **Mitschnitt** (ein Werkstattgerät hebt die
Drehzahl an, `ecu-werkbank record` zeichnet auf, `decode-log` zeigt den
Stellglied-Befehl). Dann in eine Label-Datei eintragen:

```toml
[[stellfunktion]]
name = "Leerlaufdrehzahl anheben"
art = "uds-io"        # uds-io (0x2F Stellglied) | uds-routine (0x31)
tx = 0x7E0
rx = 0x7E8
id = 0x....           # aus dem Mitschnitt
bytes = 2
faktor = 1.0          # Rohwert = (Soll - offset) / faktor
offset = 0.0
min = 800.0           # Sicherheitsgrenzen
max = 1500.0
rueckmeldung_pid = 0x0C
max_dauer_s = 300
einheit = "1/min"
```

```bash
./target/release/ecu-werkbank -i can0 stellen --funktion leerlauf --muster schwanken:900:1400:8 --seconds 60       # zeigt nur den Plan
./target/release/ecu-werkbank -i can0 stellen --funktion leerlauf --muster schwanken:900:1400:8 --seconds 60 --ja  # führt aus
```

**3. Simulation** — das Demo-Fahrzeug folgt einstellbaren Verläufen:

```bash
./target/release/ecu-werkbank -t demo --demo-muster "drehzahl=schwanken:2000:3000:10" ziel --muster halten:2500
./target/release/ecu-werkbank -t demo --demo-muster "geschwindigkeit=halten:0" stellen --funktion demo --muster halten:1500 --ja
```

In der GUI: Reiter **„Zielbereich“** (Assistent, Steuergerät-Funktion mit
NOT-AUS, Simulation).

## Fahrzeugakte (ein Ordner pro Fahrzeug)

Alles zu einem Auto landet automatisch in einem Ordner, benannt nach der
**Fahrgestellnummer**:

```text
~/.local/share/ecu-werkbank/fahrzeuge/WVWZZZ1KZAW000001/
  fahrzeug.toml   berichte/   historie/   codierung/   aufzeichnungen/   scope/   mitschnitte/
```

Das **Kennzeichen** (und eine Bezeichnung wie „Golf 6“) ordnest du der VIN zu —
damit findest du das Fahrzeug leichter: in der Liste, im PDF und per
`--fahrzeug "B XY 123"`. Ältere Autos ohne lesbare VIN bekommen vorläufig einen
Ordner nach Kennzeichen; sobald die VIN bekannt ist, wird er umbenannt.

```bash
./target/release/ecu-werkbank fahrzeug-neu --kennzeichen "B XY 123" --name "Golf 6 1.4 TSI"
./target/release/ecu-werkbank -f "B XY 123" -i can0 report          # PDF → berichte/, Scan → historie/
./target/release/ecu-werkbank -f "B XY 123" -i can0 kwp-block --address 0x01 --block 1,2 --count 0 --csv fahrt.csv
./target/release/ecu-werkbank -f "B XY 123" csv-pdf ~/.local/share/ecu-werkbank/fahrzeuge/*/aufzeichnungen/fahrt.csv
./target/release/ecu-werkbank csv-mdf fahrt.csv                     # als MDF4 (.mf4) für Mess-/Auswerteprogramme
./target/release/ecu-werkbank csv-vergleich vorher.csv nachher.csv --ereignis Ruckeln   # zwei Fahrten am Marker
./target/release/ecu-werkbank fahrzeuge                               # Übersicht aller Fahrzeuge
```

In der GUI: oben das **aktive Fahrzeug** wählen (wird gemerkt), Reiter
**„Fahrzeuge“** zum Anlegen/Bearbeiten und „Ordner öffnen“. Fehler-PDF,
CSV-Aufzeichnungen, Codierungs-Sicherungen und **Scope-PDF** („📄 Als PDF“ im
Reiter Scope: Übersicht + je Messwert ein Diagramm mit min/max/Mittel) werden
ohne Nachfrage dort gespeichert.

## Fahrzeug-Historie und Vergleich

Jeder `report` (und jedes Fehler-PDF in der GUI) wird automatisch unter der
Fahrgestellnummer gespeichert und mit dem letzten Scan verglichen: **neu**,
**behoben**, **weiterhin vorhanden**, und ob ein neuer Fehler früher schon
einmal da war (**wiederkehrend**). Das steht auch im PDF.

```bash
./target/release/ecu-werkbank history                       # alle Fahrzeuge
./target/release/ecu-werkbank history --vin WVWZZZ1KZAW000001
./target/release/ecu-werkbank compare --vin WVWZZZ1KZAW000001   # neueste zwei Scans
```

In der GUI: **Fahrzeug → Historie & Trends** — oben Kilometer- und Fehlerverlauf, darunter
zwei Scans wählen, Unterschiede sehen, als PDF speichern.

**Anonym teilen (Forum, Support):** „🕶 Anonym teilen …“ unter dem gewählten Scan bzw.
`ecu-werkbank anonym` macht daraus einen Text ohne private Daten. Ersetzt werden die laufende
Nummer der Fahrgestellnummer (Hersteller, Modell und Baujahr bleiben), Kennzeichen (auch als
„M-AB-123“), Notizen, Seriennummern und Wegfahrsperren-Nummern, Werkstattdaten aus dem
Firmenkopf, E-Mail-Adressen und Benutzernamen in Pfaden. Teilenummern, Fehlercodes, Messwerte
und km bleiben. Vorher steht da, was ersetzt wird; das Original bleibt unverändert.
Protokolle, CSV-Aufzeichnungen und Text-Berichte gehen genauso, PDFs nicht.

```bash
./target/release/ecu-werkbank -f "B XY 123" anonym --vorschau        # nur zeigen, was ersetzt würde
./target/release/ecu-werkbank -f "B XY 123" anonym --out scan-anonym.txt
./target/release/ecu-werkbank anonym testlauf.txt --out testlauf-anonym.txt
```

## Flashen (neue Software schreiben)

> **⚠ Ein Fehler beim Flashen kann ein Steuergerät unbrauchbar machen.** Darum gilt hier
> besonders: **Sicherheit vor Umfang.** Die Funktion ist derzeit vollständig an einem
> simulierten Bootloader geprüft; am echten Steuergerät ist sie noch nicht erprobt.

Mit der Stufe **Flashen** lässt sich neue Software in ein Steuergerät schreiben. Erlaubt sind:

- **freie/offene Flash-Dateien** — selbst gebaute Firmware als `.bin` (mit Startadresse),
  Intel-HEX oder Motorola-S19. Angaben, die die Datei nicht selbst trägt (Steuergerät,
  Löschbereich, Freischaltung, erwartete Identifikation), stehen in einer kleinen
  Beschreibung daneben (`<datei>.flash.toml`). Fehlt dort die erwartete Identifikation, muss man
  das in der Oberfläche einmal ausdrücklich bestätigen — eintragen lässt sie sich nur in der Beschreibung;
- **unverschlüsselte Hersteller-Dateien, die der Nutzer selbst besitzt** (ODX/PDX, z. B. über
  erWin gekauft) — samt vorherigem Auslesen und Sichern der vorhandenen Software, soweit das
  Steuergerät es zulässt. ODX/PDX nennen keine CAN-IDs: Anfrage- und Antwort-ID des Steuergeräts
  gibt man in der Oberfläche (bzw. mit `--geraet`/`--rx`) an; ohne sie ist der Plan nicht ausführbar.

Das **Freischaltverfahren** (bei VW der übliche Bytecode, SA2) stammt immer nur aus der Datei
des Nutzers. ECUWerkbank liefert kein Verfahren und keine Schlüssel mit.

**Nie gemacht wird:** verschlüsselte Container (FRF o. Ä.) entschlüsseln, Signaturprüfungen
umgehen, die Online-Herstellerfreigabe (SVM/GeKo/SFD) nachbauen oder Hersteller-Dateien bzw.
-Verfahren mitliefern. Verschlüsselte oder komprimierte Datenblöcke einer ODX-Datei werden
unverändert übertragen; das Steuergerät entpackt sie selbst.

**Ablauf in der Oberfläche** (Werkzeuge → Flashen, nur ab Stufe Flashen, mit PIN):

1. **Datei wählen** — das Format wird erkannt; bei ODX/PDX das Steuergerät (Anfrage-/Antwort-ID)
   angeben, bei freien Dateien eine fehlende Identifikation einmal bestätigen.
2. **Plan prüfen** — Blöcke, Adressen und Größen, dazu alle Vorprüfungen mit grün/rot: Stufe und
   Freigabe; Datei in Ordnung (Daten vorhanden, keine Überlappung, Blöcke im Löschbereich,
   Freischaltverfahren bekannt, Steuergerät festgelegt); Steuergerät antwortet und die
   Identifikation (Teilenummer, Hard- und Softwarestand) passt zur Datei; Spannung ≥ 12,5 V;
   eine Sicherung des Steuergeräts (Kennung, Codierung, Anpassungen) liegt im Fahrzeugordner —
   fehlt sie, legt „Sicherung anlegen“ sie an (nur lesen). Erst wenn alles grün ist, ist der Plan
   „bereit“. Die Befunde gelten nur für die Verbindung und das Fahrzeug, mit denen sie entstanden
   sind; unmittelbar vor dem Schreiben prüft der Ablauf die Identifikation noch einmal selbst.
   Die Prüfsummen der Datei prüft das Steuergerät nach jedem Block (Prüfroutine); ohne Angabe in
   der Datei schickt ECUWerkbank die CRC32 der gesendeten Bytes mit. Eine geschätzte Dauer wird
   noch nicht angezeigt.
3. **Flashen** — Bestätigung mit PIN, Fortschritt je Block, am Ende Vorher/Nachher-Vergleich.
   Jeder Lauf steht im Eingriffsprotokoll (wer, wann, Steuergerät, Software alt → neu, Datei
   mit SHA-256, Ergebnis).

Daneben **Software auslesen** (baut auf dem Speicher-Lesen auf, UDS 0x23, sonst 0x35/0x36/0x37)
und speichert ein `.bin` mit Beschreibung, das sich wieder flashen lässt. Ein schon geladener Plan
bleibt dabei unverändert.

**Abbruch und Wiederaufnahme:** Abbrechen geht nur zwischen zwei Blöcken; das Steuergerät
bleibt danach im Bootloader. Der Stand wird im Fahrzeugordner gesichert. Beim nächsten Versuch
erkennt ECUWerkbank, dass das Gerät nur noch in der Programmiersitzung antwortet, und bietet an,
denselben Plan erneut auszuführen (immer alle Blöcke). Weil im Bootloader die Identifikation fehlt,
entfällt ihre Prüfung dann; die Vorprüfung zeigt das als Befund, der bestätigt werden muss.

**Kommandozeile:** `flash plan <datei>` zeigt Plan und Vorprüfung (nur lesen);
`flash <datei> --geraet <adr>` flasht ausschließlich die Simulation (`-t demo`). Am echten Auto
ist das Flashen über die Kommandozeile gesperrt — es geht nur über die Oberfläche. Bei ODX/PDX
kommt `--rx <adr>` dazu; `--sicherung` legt die Sicherung des Steuergeräts an, falls im
Fahrzeugordner noch keine liegt.

```bash
ecu-werkbank -t demo flash plan neu.bin                                    # Plan + Vorprüfung ansehen
ecu-werkbank -t demo flash neu.bin --geraet 0x7E5 --sicherung --bestaetigen  # gegen den simulierten Bootloader
```

**Bekannte Grenzen** (aus eigener Umsetzung nach offener Norm, am echten Gerät noch nicht
bestätigt, nur in der Simulation geprüft):

- Die Kennung für den Fingerprint, die Parameter der Löschroutine und die Status-Byte-Regel
  der Prüfsummen-Routine folgen gängiger UDS-Praxis (ISO 14229), sind aber **Annahmen** und am
  echten Steuergerät nicht verifiziert. Ohne `[routinen]` in der Beschreibung (und bei ODX/PDX)
  gelten Löschen 0xFF00 und Abhängigkeiten 0xFF01 (ISO 14229) sowie Speicher prüfen 0x0202
  (gängige VW-Praxis) — ebenfalls Annahmen.
- Die Spannung wird vor dem Start geprüft. Zwischen den Blöcken wird sie nur nachgemessen, wenn der
  Adapter sie selbst über die schon offene Verbindung liefert (ELM327 `ATRV` — nie über eine zweite
  Verbindung). Andere Verbindungen (J2534, SocketCAN, DoIP) liefern keine laufende Spannung — dort
  gilt nur die eine Prüfung vor dem Start.

## Prüfsummen (Datei prüfen und korrigieren)

Mit `pruefsumme pruefen`/`pruefsumme korrigieren` lässt sich die interne Prüfsumme einer
lokalen Datei (z. B. vor dem Flashen) nach einem Profil prüfen oder korrigieren — unabhängig
von der Übertragungs-Prüfsumme, die das Flash-Modul ohnehin prüft. Der Befehl liest/schreibt
ausschließlich die angegebene Datei auf der Festplatte und **fasst nie das Fahrzeug an**.

Das Profil (Algorithmus CRC16/CRC32 mit Parametern, additiv oder XOR, Adressbereiche, wo die
Summe im Bild steht) kommt aus einem Plugin (`[[pruefsumme]]` in `plugin.toml`, siehe
Abschnitt „Plugins“). **ECUWerkbank liefert kein Profil für eine echte VAG- oder
Hersteller-Steuergeräte-Familie mit** — nur den generischen Algorithmus-Kern und öffentlich
dokumentierte Testvektoren (CRC-16/ARC, CRC-32/ISO-HDLC). Wer das Werkzeug an der Firmware
eines echten Steuergeräts nutzen will, muss die passenden Profil-Parameter selbst mitbringen
und auf legitimem Weg besorgt haben (eigene Messung, verifizierte Community-Daten) — ein
erfundenes Profil wäre gefährlicher als keins.

```bash
ecu-werkbank pruefsumme pruefen --datei firmware.bin --profil mein-profil
```

## Komplett-Sicherung für den Notfall (Ersatzteil-Pass)

Für den Fall, dass ein Steuergerät kaputtgeht: **ein Klick sichert alles, was
man für den Tausch braucht** — Teilenummer, Software- und Hardwarestand,
Codierung und Anpassungen aller Steuergeräte (UDS und TP 2.0) — und erstellt
das PDF **„Ersatzteil-Pass“** (pro Steuergerät: welches Teil kaufen, Codierung,
was nach dem Einbau zu tun ist, z. B. Wegfahrsperre online anlernen).
Nur lesen, Dauer etwa 10–20 Minuten. GUI: **Fahrzeug → Codier-Sicherung → „🛟 Komplett-Sicherung starten“**.

```bash
ecu-werkbank notfall-sicherung
```

Der Programmspeicher (die Software) selbst ist über die Diagnose nicht lesbar
und wird nicht gebraucht — ein Ersatzteil mit gleicher Teilenummer bringt sie mit.
Anpassungen der TP-2.0-Steuergeräte: gesichert wird alles, was das Gerät über
Kennungen (0x22) herausgibt; ganz alte Geräte ohne diesen Dienst geben so nichts her.

### Erweiterte Identifikation, Grundeinstellungen (Referenz)

```bash
ecu-werkbank -i can0 ident --geraet 714        # alle Standard-Kennfelder eines UDS-Geräts (Teilenr., SW/HW, Seriennr., Datum …)
ecu-werkbank grundeinstellung --system bremse  # Katalog üblicher Werkstattfunktionen (nur Nachschlagen)
```

`ident` liest nur (funktioniert auf jedem UDS-Gerät, auch beim Golf).
`grundeinstellung` ist eine reine Nachschlage-Hilfe und greift nie ins Auto ein.

In der Oberfläche: **Erweiterte Identifikation** über den Knopf 🆔 beim gewählten
UDS-Steuergerät (Diagnose → Steuergeräte), die **Referenz** unten auf der Seite
Werkzeuge → Fehlerbilder & Referenz.

### Nach dem Tausch: Anpassungen zurückschreiben

GUI: **Sicherung → Anpassungen → „↩ Anpassungen zurückschreiben“**: Sicherung
und Steuergerät wählen, **vergleichen** (nur lesen), gewünschte Werte anhaken,
bestätigen, schreiben. Im Terminal:

```bash
ecu-werkbank -i can0 anpassung-zurueck                                   # Steuergeräte der neuesten Sicherung
ecu-werkbank -i can0 anpassung-zurueck --geraet 714                      # vergleichen (nur lesen)
ecu-werkbank -i can0 anpassung-zurueck --geraet 714 --kennung 2243       # zeigt, was geschrieben würde
ecu-werkbank -i can0 anpassung-zurueck --geraet 714 --kennung 2243 --ja  # schreibt + prüft
```

`--geraet` ist hex: UDS-Request-ID (z. B. `714` Kombi) oder TP-2.0-Adresse (z. B. `20`).
Schutz: geschrieben wird nur, was heute **anders** ist, **gleich lang** ist
(sonst passt der Aufbau nicht — anderes Teil) und sich beim zweiten Lesen
**nicht von selbst ändert** (Messwert). Der **Kilometerstand wird nie
geschrieben.** Jeder Wert wird danach zur Kontrolle gelesen; die Werte davor
werden als eigene Sicherung abgelegt (damit lässt sich alles rückgängig machen).
Fahrgestellnummer von Sicherung und Auto müssen zusammenpassen.
Lehnt das Steuergerät ab (Zugriffsberechtigung/Login nötig), wird nichts erzwungen.
Bei TP-2.0-Steuergeräten ist das Schreiben über 0x2E am Auto noch nicht geprüft.

### Login (SecurityAccess), wenn ein Gerät das Schreiben verweigert

Manche UDS-Steuergeräte verlangen vor dem Schreiben eine Anmeldung: Sie geben
erst eine Zufallszahl heraus (den „Seed"), und das Werkzeug muss die passende
Antwort (den „Key") schicken. Bei diesen Fahrzeugen wird der Key meist über **SA2** berechnet
— ein kleines Programm (Bytecode), das in den **Flash-Daten deines Steuergeräts**
steckt und pro Gerät und Softwarestand verschieden ist. **ECUWerkbank liefert
keinen Bytecode mit**; die Rechenmaschine (SA2) ist eingebaut und geprüft, den
Bytecode für dein Gerät gibst du selbst vor.

```bash
ecu-werkbank -i can0 login --geraet 714 --sa2 "68 02 81 49 …" --level 3   # Bytecode hinterlegen
ecu-werkbank -i can0 login --geraet 714 --test                           # anmelden (schreibt nichts)
ecu-werkbank login                                                       # hinterlegte Logins zeigen
ecu-werkbank login --geraet 714 --loeschen                               # wieder entfernen
```

In der Oberfläche steht das Feld unter **Anpassungen zurückschreiben → „🔑 Login"**.
Ist ein Login hinterlegt, meldet sich das Zurückschreiben bei „Zugriff
verweigert" automatisch an und schreibt dann. Der Login öffnet nur das Tor zum
**Codieren und Anpassen** — ECUWerkbank kann kein Steuergerät flashen. Ältere TP-2.0-Geräte
melden sich anders an: `login --kwp` (KWP-Verfahren, am Auto noch nicht geprüft).

Die SA2-Rechenmaschine ist eigener Code nach öffentlich dokumentierter
Beschreibung, gegengeprüft an bekannten Werten (Seed `1a1b1c1d` → Key
`6a37f02e`). Dank an die offene Dokumentation von
[bri3d/sa2_seed_key](https://github.com/bri3d/sa2_seed_key).

### Sichern und wieder einspielen (ganzes Fahrzeug)

```bash
ecu-werkbank --fahrzeug <VIN> akte-zip --out golf.zip   # alle Daten des Fahrzeugs als ZIP
ecu-werkbank fahrzeug-import golf.zip                    # wieder einspielen (z. B. nach Neuinstallation)
```

Spielt Scans, Codierungen, Software-, Anpassungs- und Notfall-Sicherungen samt
Berichten zurück. Vorhandene Dateien bleiben, außer mit `--ueberschreiben`.

## Codierungs-Sicherung

```bash
./target/release/ecu-werkbank -i can0 coding-backup         # alle Steuergeräte sichern
./target/release/ecu-werkbank coding-list
./target/release/ecu-werkbank coding-compare                # neueste zwei, bis aufs Bit (mit Label-Namen)
./target/release/ecu-werkbank -i can0 coding-restore --file <sicherung.toml> --tx 0x7E0        # zeigt nur an
./target/release/ecu-werkbank -i can0 coding-restore --file <sicherung.toml> --tx 0x7E0 --ja   # schreibt + prüft
```

UDS-Steuergeräte: Codierung über DID 0x0600 (oder `coding_did` aus dem Label),
Zurückschreiben mit anschließender Kontrolle. Manche Steuergeräte verlangen
dafür eine Zugriffsberechtigung — dann bricht es mit einer klaren Meldung ab.
TP-2.0-Steuergeräte:
- **Neuere** (Golf 6: Bordnetz 20, ABS 03, Einparkhilfe 1D, Anhänger 43) verstehen
  Kennungen wie UDS — die lange Codierung kommt über Kennung 0x0600 und lässt sich
  im Codier-Helfer Bit für Bit ansehen und benennen. Am Golf 6 per Mitschnitt mit
  einem Werkstatt-Diagnosegerät bestätigt (14.11.2026): Bordnetz (30 Byte) und
  ABS (18 Byte) liefern Byte für Byte dieselbe Codierung.
- **Ältere** (Motor, Türen, Lenksäule) haben eine Kurzcodierung in der
  Identifikation (Byte 16–19 = `03 xx xx xx`); ECUWerkbank zeigt sie als Zahl
  (am Golf 6 mit einem Werkstatt-Diagnosegerät verglichen: stimmt). Andere (Gateway, Lenkung):
  Roh-Identifikation.
- **Lange Codierung schreiben** (`kwp-langcodierung --neu … --ja`, GUI Seite „Codierung“):
  Bordnetz/ABS über Kennung 0x0600, Gateway über die Identifikation 0x9A, danach
  wird zur Kontrolle neu gelesen. Ebenso `kwp-anpassung-schreiben` (Anpassungskanal
  ändern). Alle drei am Golf 6 selbst geschrieben und bestätigt.
- **Werkstattcode:** Zum Schreiben schickt ECUWerkbank wie ein Werkstattgerät einen
  Werkstattcode mit (Betriebsnummer/Importeur/Gerätenummer). Das Golf-6-Bordnetz lehnt
  ohne ihn (oder mit lauter Nullen) ab. Eintragen in der GUI unter Fahrzeuge → Firmenkopf
  oder mit `ecu-werkbank firmenkopf --werkstattcode 12345/123/12345` (alternativ
  Umgebungsvariable `VAG_WERKSTATTCODE`). Ohne Werkstattcode schreibt ECUWerkbank nicht.
- TP-2.0-Adressen gibt man immer hexadezimal an, mit oder ohne `0x` (`20` = `0x20` = Bordnetz).

```bash
./target/release/ecu-werkbank -i can0 kwp-coding --address 20     # Bordnetz lesen
./target/release/ecu-werkbank -i can0 kwp-langcodierung --address 20 --neu <hex>   # Vorschau: welche Bits sich ändern
./target/release/ecu-werkbank codiertext --tx 220 --byte 0 --bit 2 --text "…"   # TP 2.0: 200 + Adresse
```

In der GUI: Reiter **„Codier-Sicherung“** bzw. Seite „Codierung“. Beide zeigen nur die
Sicherungen des oben gewählten Fahrzeugs — so kann keine fremde Codierung aufs Auto
geschrieben werden. Eine neue Sicherung landet beim angesteckten Auto (nach VIN) und
wählt es aus.

### Eigene Codiertexte

Was ein Codier-Bit bewirkt, lernst du selbst und trägst es einmal ein — es gilt
dann im Codier-Helfer, beim Aufschlüsseln und im Sicherungsvergleich. Die Texte
hängen an der CAN-ID des Steuergeräts (z. B. 714 = Kombi beim Golf 6) und
liegen in `codiertexte.toml` im Datenordner. Ohne eigenen Text wird der Name aus
deinen `[[coding]]`-Labels genommen.

```bash
./target/release/ecu-werkbank codiertext --tx 714 --byte 0 --bit 3 --text "Tagfahrlicht"
./target/release/ecu-werkbank codiertext --tx 714 --byte 2 --text "Ländervariante"   # ganzes Byte
./target/release/ecu-werkbank codiertext --tx 714                                      # Texte zeigen
./target/release/ecu-werkbank decode-coding --tx 714 --bytes 0901A3                    # aufschlüsseln
```

So lernst du ein Bit: Bit ändern und schreiben (oder mit einem anderen Gerät
codieren und vorher/nachher sichern), Wirkung am Auto ansehen, dann im
Codier-Helfer bei „Geändert gegenüber …“ auf ✏ und den Namen eintragen.
`--tx` ist immer hexadezimal (714 = 0x714).

## Live-Grafik

GUI-Reiter **„Scope“**: mehrere Kurven gleichzeitig aus OBD-II-Werten,
TP-2.0-Messwertblöcken und UDS-DIDs; Zeitfenster, „normiert“ zum Vergleichen
verschiedener Einheiten, aktuell/min/max-Tabelle, CSV aufzeichnen und alte
CSV-Aufzeichnungen wieder laden.

## OBD-II (herstellerunabhängig)

```bash
./target/release/ecu-werkbank -i can0 obd-info                 # VIN, MIL, Readiness
./target/release/ecu-werkbank -i can0 obd-dtc                  # gespeichert / sporadisch / permanent
./target/release/ecu-werkbank -i can0 obd-live --pids 0C,0D,05 --count 0
./target/release/ecu-werkbank -i can0 obd-clear                # löscht auch die Readiness!
```

Funktioniert auch mit ELM327 (`-t elm327 --port /dev/ttyUSB0`). In der GUI: Reiter **„OBD-II“**.

## Andere Marken (z. B. Mercedes, BMW, Opel)

ECUWerkbank ist für VW/Audi/Skoda/Seat gebaut. Für andere Marken geht, was genormt ist:
**OBD-II** (Seite OBD-II: Motor-/Getriebefehler, Readiness, Abgas-Prüfwerte, Live-Werte) und
die Seite **Diagnose → Andere Marken**: Sie sucht die Steuergeräte an der OBD-Buchse und liest
Kennung (UDS-Kennungen F187, F18C, F189, F191, F197 … bzw. KWP2000 0x1A) und Fehlerspeicher
(UDS 0x19 bzw. KWP2000 0x18). Ergebnis als Fehlerspeicher-PDF im Fahrzeugordner (nach VIN).

```bash
./target/release/ecu-werkbank -i can0 fremd          # suchen, lesen, PDF (nur lesen)
```

So wird gesucht (nur CAN-Interface): 1,5 s zuhören; CAN-IDs mit Verkehr werden nie benutzt. Bei
mehr als 20 belegten IDs (Buchse hängt an einem Fahrzeug-Bus) nur 0x7E0–0x7E7, sonst:

- alle freien IDs 0x400–0x7FF, je 25 ms, nur „Tester Present“ (0x3E),
- 29-Bit-Adressen (ISO 15765-4): einmal an alle über 0x18DB33F1, Antworten von 0x18DAF1xx,
- **BMW/Mini** (erweiterte Adressierung nach ISO 15765-2): auf 0x6F1 mit der Adresse des
  Steuergeräts im ersten Byte, je 20 ms; Antwort auf 0x600 + Adresse. In der Liste stehen sie
  als `0x6f1:12/0x612:f1` (12 = Adresse des Steuergeräts).

Treffer werden danach einzeln nachgeprüft. Mit ELM327 und Demo nur die OBD-Adressen (und
29 Bit, wenn 11 Bit nichts findet). Fehler löschen geht je Steuergerät mit Rückfrage (UDS 0x14
bzw. KWP2000 0x14).

Nicht möglich: Herstellertexte zu Fehlern (nur genormte P-Codes haben Text), Codierung,
Anpassungen, Service-Rückstellung. Am echten Mercedes oder BMW noch nicht ausprobiert. Zum
Üben ohne Auto: `VAG_MOCK_BMW=1 cargo run --bin mockecu -- vcan0` spielt zusätzlich ein
Steuergerät mit BMW-Adressierung (0x12).

## Messwerte aufzeichnen (CSV)

```bash
./target/release/ecu-werkbank -i can0 kwp-block --address 0x01 --block 1,2,3 --count 0 --csv fahrt.csv
./target/release/ecu-werkbank -i can0 obd-live --count 0 --interval 250 --csv obd-fahrt.csv
```

Format für deutsche Tabellenprogramme: `;` als Trenner, Dezimalkomma, erste
Spalte Zeit in Sekunden. Jede Zeile wird sofort geschrieben (Abbruch mit
Strg-C verliert nichts). In der GUI: „⏺ CSV aufzeichnen“ neben „Live“.

## Mitschnitte auswerten

```bash
./target/release/ecu-werkbank -i can0 record --out mitschnitt.log --seconds 30   # oder: candump -L can0 > mitschnitt.log
./target/release/ecu-werkbank decode-log mitschnitt.log
./target/release/ecu-werkbank -t demo record --out beispiel.log                  # Beispiel ohne Auto
```

`decode-log` übersetzt TP 2.0/KWP2000, UDS und OBD-II in Klartext und gibt
einen **Prüfbericht** aus: Stimmt die Reihenfolge der Kanal-IDs? Passt das
Längenfeld? Läuft die Sequenznummer über den Kanal weiter? Welche
Messwert-Formeln kommen vor? So lässt sich mit einem einzigen Mitschnitt deines Autos
prüfen, ob es TP 2.0 so spricht wie Golf 6 und Polo 6R — am besten während ein anderes,
funktionierendes Diagnosegerät einen Kanal öffnet. In der GUI: Reiter **„Mitschnitt“**.

### Mitschnitte in andere Programme, DBC-Signale

```bash
./target/release/ecu-werkbank log-export --log mitschnitt.log --out mitschnitt.pcap   # Wireshark
./target/release/ecu-werkbank log-export --log mitschnitt.log --out mitschnitt.asc    # Vector/SavvyCAN
./target/release/ecu-werkbank log-export --log mitschnitt.log --out mitschnitt.blf    # Vector BLF (gepackt), python-can
./target/release/ecu-werkbank dbc-decode --dbc eigene.dbc --log mitschnitt.log [--nur Drehzahl]
```

`dbc-decode` liest eigene oder frei lizenzierte DBC-Dateien (Intel/Motorola,
Vorzeichen, Faktor/Offset, Wertetexte); ECUWerkbank bringt keine Hersteller-DBC mit.

### Skripte (Rhai)

```bash
./target/release/ecu-werkbank -t golf6 skript beispiele/messwerte.rhai
```

Eigene Abläufe als kleines Programm: `obd(pid)`, `obd_vin()`, `uds_lesen(tx, did)`,
`uds_text(tx, did)`, `uds_fehler(tx)`, `kwp_block(adresse, block)`, `kwp_fehler(adresse)`,
`fehlertext(code)`, `hex(liste)`, `warte(ms)`, `zeit()`, `print(…)`. In der GUI:
Werkzeuge → Skripte (mit Stopp-Knopf). Skripte können **nur lesen**.

### Plugins

Ein Plugin ist ein Ordner unter `<Datenordner>/plugins/` (oder `VAG_PLUGINS`) mit einer
`plugin.toml`. Es kann drei Dinge mitbringen:

| Teil | Was es tut |
|---|---|
| `daten = [...]` | Datenpakete, DBC- oder CSV-Dateien für die Fahrzeug-Datenbank (`plugin daten`, GUI „📦 Daten übernehmen“; ein Datenpaket ersetzt beim erneuten Übernehmen seine alte Fassung) |
| `[[funktion]]` | ein Rhai-Skript mit denselben Funktionen wie unter Skripte — **nur lesen** am Auto |
| `[[decoder]]` | rechnet die Rohbytes einer UDS-Kennung (DID) mit `fn dekodieren(daten)` in Text um; ohne Zugriff aufs Auto, mit Rechenzeit-Grenze; gilt, wenn die Datenbank die Kennung nicht kennt |
| `[[importer]]` | liest ein eigenes Dateiformat (`endungen = ["wtab"]`): `fn umwandeln(text)` liefert den Text eines Datenpakets; ohne Zugriff aufs Auto und aufs Dateisystem, mit Rechenzeit-Grenze; das Ergebnis wird wie jedes Datenpaket streng geprüft. Danach geht die Datei mit `db import --datei …`, per Dateiauswahl oder Ablegen. Eingebaute Formate (.dbc, .toml …) lassen sich nicht ersetzen |
| `[[pruefsumme]]` | ein Prüfsummen-Profil (Name, Adressbereiche, Algorithmus CRC16/CRC32/additiv/XOR, wo die Summe im Bild steht) für `pruefsumme pruefen`/`korrigieren` — reine Datei-Mathematik, kein Zugriff aufs Auto |

```bash
./target/release/ecu-werkbank plugin neu "Mein Plugin"     # Vorlage mit Beispielen
./target/release/ecu-werkbank plugin liste
./target/release/ecu-werkbank -t golf6 plugin start "Mein Plugin" Drehzahl
./target/release/ecu-werkbank plugin daten "Mein Plugin"
```

In der GUI: Werkzeuge → Skripte → „🧩 Plugins“. **Codierer- und Flasher-Plugins werden
abgelehnt**, ebenso Pfade außerhalb des Plugin-Ordners — fremder Code kann nichts ans Auto
schreiben.

### REST-Schnittstelle (für eigene Skripte)

```bash
./target/release/ecu-werkbank api            # zeigt die Adresse mit Schlüssel
python3 beispiele/api_abfrage.py http://127.0.0.1:8787/<schluessel>/api/v1/
```

Liest die Fahrzeug-Datenbank: `status`, `quellen`, `hersteller`,
`hersteller/{id}/steuergeraete`, `steuergeraete/{id}`, `fehler/{code}`,
`can/{id}/signale`, `fahrzeug?vin=…`. Antworten sind JSON. Die Schnittstelle
lauscht nur auf diesem Rechner, nimmt nur Lese-Anfragen an und sendet nie etwas
ans Auto.

### Ganze Konfiguration vergleichen

```bash
./target/release/ecu-werkbank konfig-vergleich                 # aktives Fahrzeug: vorherige → neueste Sicherungen
./target/release/ecu-werkbank konfig-vergleich --a golf --b polo   # zwei Fahrzeuge
```

Vergleicht die gespeicherten Codier- und Anpassungs-Sicherungen und Softwarestände
(vorher mit `coding-backup`, `anpassung-sichern`, `software` sichern). Kein Auto nötig.

### Firmenkopf für Berichte

```bash
./target/release/ecu-werkbank firmenkopf --name "Kfz Muster" --adresse "Musterweg 1, 12345 Musterstadt" --telefon "0123 456"
./target/release/ecu-werkbank firmenkopf --logo logo.png        # PNG oder JPG; --logo "" entfernt es
./target/release/ecu-werkbank firmenkopf --farbe "#8B1A1A"      # Hausfarbe der Berichte; --farbe logo = aus dem Logo, "" = Standard
./target/release/ecu-werkbank firmenkopf --werkstattcode 12345/123/12345   # Werkstattcode zum Schreiben (nicht im Bericht)
./target/release/ecu-werkbank firmenkopf --loeschen
```

Der Firmenkopf steht dann **oben** auf jeder Seite aller PDF-Berichte: auf Seite 1
rechts im Titelbalken mit dem Logo auf weißem Feld, auf den Folgeseiten klein oben
rechts. Das Logo am besten quer, mit wenig Rand und unter 300 KB (höchstens 2 MB);
PNG mit durchsichtigem Hintergrund geht auch. In der GUI: Fahrzeug → Fahrzeuge &
Wartung → „Firmenkopf für Berichte“ → „🖼 Logo wählen…“.

### Fahrzeug-Datenbank (nur lokal)

Fahrzeugwissen kann in einer eigenen Datenbank gesammelt werden (SQLite-Datei
im Datenordner, keine Installation nötig). Jede Quelle wird mit Art, Lizenz und
Herkunft gespeichert und lässt sich als Ganzes wieder entfernen.

```bash
./target/release/ecu-werkbank db                       # Übersicht
./target/release/ecu-werkbank db eingebaut             # Normdaten + mitgelieferte Community-Daten
./target/release/ecu-werkbank db labels                # eigene Label-Dateien übernehmen
./target/release/ecu-werkbank db dbc --datei vw_pq.dbc --lizenz MIT --hersteller Volkswagen
./target/release/ecu-werkbank db import --datei irgendwas.dbc   # Art wird erkannt (DBC, Paket, Textkatalog, Label, CSV, ODX)
./target/release/ecu-werkbank db import --vorschau --datei nachtrag.toml   # nur prüfen und je Steuergerät vergleichen, nichts übernehmen
./target/release/ecu-werkbank db paket --datei meine-daten.toml   # Datenpaket (TOML/JSON)
./target/release/ecu-werkbank db csv --datei fehler.csv           # code;text  und/oder  did;name;einheit;faktor;offset
./target/release/ecu-werkbank db export --ziel beitrag.toml --lizenz CC0-1.0
./target/release/ecu-werkbank db odx --datei gekauft.pdx --hersteller Volkswagen   # ODX/PDX, bleibt lokal
./target/release/ecu-werkbank db quellen               # was ist drin, woher, welche Lizenz
./target/release/ecu-werkbank db teil 5K0937086        # was ist zu dieser Teilenummer bekannt
./target/release/ecu-werkbank db teil 5K0920860F --adresse 17   # gleiche Teilenummer an mehreren Adressen
./target/release/ecu-werkbank db bevorzugt "Meine Quelle"        # Vorrang bei widersprüchlichen Namen („-“ = keiner)
./target/release/ecu-werkbank db katalog Stellmotor    # lokalen Textkatalog durchsuchen (--feld kennung|datei|text)
# Labelzuordnung prüfen/bestätigen: GUI Fahrzeug-Datenbank → „🔎 Teilenummer“ mit Adresse
./target/release/ecu-werkbank db fehler B1054 --art 13 # Alternativtexte und Fehlerkombination zum Code
./target/release/ecu-werkbank db aufraeumen            # Anpassungskanäle ohne Namen („Kanal 4“) löschen
./target/release/ecu-werkbank db entfernen --id 3      # Vorschau; mit --ja wirklich
./target/release/ecu-werkbank db sichern --ziel kopie.sqlite
```

In der GUI: **Werkzeuge → Fahrzeug-Datenbank** (oder Datei ins Fenster ziehen).
Daten ohne Lizenzangabe und selbst gekaufte Herstellerdaten bleiben immer nur
bei dir; `db export` lässt sie weg und sagt, was fehlt. Das Format der
Datenpakete steht in `src/db/paket.rs`; ein Beispiel mit allem, was
hineinpasst (Steuergeräte, Fehlertexte, Messwerte mit Wertetexten, Codier-Bits,
Anpassungen), ist [beispiele/datenpaket-alles.toml](beispiele/datenpaket-alles.toml).
**ODX/PDX** liefert Steuergeräte, Fehlertexte, Messwerte (lineare Umrechnung, Texttabellen
als Wertetexte, je nur für Kennungen mit einem ganzen Datenfeld) und Codierbits (1-Bit-Felder
und ganze Bytes unter Kennung 0x0600 bzw. dem einzigen Schreibdienst mit Bitfeldern). Was sich
nicht abbilden lässt — etwa abschnittsweise verschiedene Umrechnungen oder Felder mit 2 bis 7 Bit
—, wird beim Import einzeln genannt. Teilenummer, Diagnoseadresse und CAN-IDs stehen nicht im
ODX: Trag sie im Datenbank-Editor nach. Codierbits erscheinen erst mit Teilenummer und Adresse,
die Wertetexte des Geräts erst mit der Anfrage-ID.
Eine CSV darf Fehlertexte und Messwerte gemischt enthalten; Kopfzeilen
(`code;text`, `did;name;…`) schalten um, ohne Kopfzeile wird jede Zeile
einzeln erkannt — siehe [beispiele/gemischt.csv](beispiele/gemischt.csv).

**Fehlerort und Fehlerart:** Ein Fehler besteht aus dem Bauteil (z. B. „01627 Geber
Einparkhilfe“) und der Fehlerart (z. B. „14 defekt“). Bei TP 2.0 ist die Fehlerart eine
Nummer 0–15 im Statusbyte, bei UDS das 3. Byte des Fehlers. Die bekannten Nummern sind
eingebaut; fehlende oder anders gewünschte Texte trägt man als `[[fehlerart]]` im
Datenpaket ein (eigene haben Vorrang). Tippfehler im Paket werden gemeldet,
nicht still übergangen. Plan und Aufbau: [ROADMAP.md](ROADMAP.md), „Plan: Fahrzeug-Datenbank“.

**Textkatalog-Zuordnung (ASAM):** Hat ein erkanntes Steuergerät eine ASAM-Diagnosereferenz
(Live-Diagnose oder Datenpaket), zeigt ECUWerkbank automatisch den passenden Eintrag aus einem
importierten Textkatalog — Quelle, Datenstand, Datensatz-ID und lesbare Abschnitte (Software-Info,
Datenabdeckung, Fahrzeug-Datenbank). Bei mehreren passenden Einträgen erscheint eine
Kandidatenliste zur Bestätigung, wie bei der Labelzuordnung. Der Textkatalog bleibt dabei eine
reine Referenzquelle für Fehlertexte, Messwertnamen und Anpassungskanäle — nur dieser
Anzeige-Link ist neu, und nur für Live-Diagnose/Datenpaket; der Scan-Report-Import ist
unverändert.

### Texte für Messwerte mit Textnummer (TP 2.0)

Manche Messwerte liefert das Steuergerät als Textnummer (Formel F25), ECUWerkbank zeigt
dann „roh F25 02 FD“. Die passenden Wörter lassen sich aus einem Block-Export deines eigenen
Werkstattgeräts am eigenen Auto lernen — abgeglichen mit dem, was ECUWerkbank selbst gelesen hat:

```bash
./target/release/ecu-werkbank kwp-blockscan --address 20 > bordnetz.txt
./target/release/ecu-werkbank wertetexte-lernen --blockmap blockmap-09-….CSV --scan bordnetz.txt
./target/release/ecu-werkbank wertetext --code F25:02FD --text normal     # oder von Hand
```

Übernommen wird nur, was überall gleich angezeigt wurde. Die Tabelle
(`<Datenordner>/wertetexte.toml`) bleibt auf deinem Rechner und wird nie hochgeladen.

### Mitschnitt abspielen (nur vcan)

```bash
sudo modprobe vcan && sudo ip link add vcan0 type vcan && sudo ip link set vcan0 up   # einmal
./target/release/ecu-werkbank replay --log mitschnitt.log --iface vcan0 [--tempo 2] [--schleife]
```

Spielt einen Mitschnitt im Originaltakt auf ein **virtuelles** CAN-Interface, etwa um
den CAN-Monitor oder eigene Werkzeuge ohne Auto zu testen. Echte Adapter werden
abgelehnt — es wird nie etwas aufs Auto gesendet.

### Live-CAN-Monitor (GUI)

**Werkzeuge → CAN-Monitor** zeigt live jede CAN-ID mit Daten, Anzahl und Rate.
Bytes, die sich gerade ändern, sind farbig; ein Klick auf eine ID zeigt die
einzelnen Bits. Der Monitor **hört nur zu** und sendet nichts.

Signal finden: **„Rauschen merken“** drücken. Alles, was sich bis dahin von
selbst geändert hat (Zähler, Prüfsummen), wird danach ignoriert. Dann am Auto
etwas betätigen, etwa den Blinker: Hervorgehoben werden nur noch die Bits, die
sich dadurch ändern, und neue IDs (★). Mit **„Mitschnitt speichern“** landet
alles als candump-Datei im Fahrzeugordner. Eine eigene DBC-Datei zeigt
Botschaftsnamen und Signale; mit 📈 kommt ein Signal als Kurve in die Live-Grafik
(der Monitor muss dafür weiterlaufen). Geht mit CAN-Interface und im Demo-Fahrzeug
(dort mit erfundenem Verkehr und einem Blinker zum Ausprobieren).

Hinweis Golf 6: Am OBD-Stecker kommt durch das Gateway meist nur Diagnose-Verkehr an.

**Dateien ins Fenster ziehen:** Mitschnitt (`.log`, `.asc`), DBC, Aufzeichnung
(`.csv`), Datenpaket oder Label-Datei (`.toml`, `.json`) einfach auf das Fenster
ziehen. Sie öffnen sich auf der passenden Seite, Daten für die Fahrzeug-Datenbank
erst mit Vorschau. Eine Datensicherung (`.zip`) wird dabei nicht
zurückgespielt, das geht nur bewusst über „Fahrzeuge & Wartung“.

## Eigene Labels und eigene Texte (dein Inhalt)

Seit 0.4 liegen alle Daten (Fahrzeuge, Scans, Sicherungen, Einstellungen), eigene
Labels und alle eigenen Texte **in der Fahrzeug-Datenbank**
(`<Datenordner>/fahrzeugdaten.sqlite`). Bearbeitet wird alles an einer Stelle:
**Werkzeuge → Fahrzeug-Datenbank**.

- **Inhalt ansehen und bearbeiten:** Quelle wählen (z. B. „Eigene Labels“ oder ein
  importiertes Datenpaket), dann je Steuergerät Name, Adresse, Teilenummer, CAN-IDs,
  Codier-Kennung, Fehlertexte, Messwerte, Codier-Bits, Anpassungskanäle und
  **Sollwerte** (Ampel bei Messwerten) ändern. „+ Steuergerät“ legt ein neues an.
- **⬇ Aus letztem Scan anlegen** (bei der Quelle „Eigene Labels“): legt für jedes
  Steuergerät aus dem letzten Scan des aktiven Fahrzeugs einen Eintrag mit Adresse,
  Name, Teilenummer und CAN-IDs aus *deinem* Scan an. Nichts wird überschrieben.
- **Eigene Texte:** deine Fehlertexte, Namen von Messwertblöcken (TP 2.0),
  Codier-Texte, Kennungs-Namen und Wert-Texte als Liste zum Ändern und Löschen. Sie
  gelten vor allen anderen Quellen. Am schnellsten benennst du Messwerte mit ✏ direkt
  am Messwertblock im TP-2.0-Reiter; „🔍 Alle Blöcke lesen“ zeigt dort ein ganzes
  Steuergerät als Liste zum Benennen.

Label-Dateien (`*.toml` mit `[ecu]`) gibt es nur noch zum Austausch: ins Fenster
ziehen oder über „Datei importieren“ übernehmen; der Export der Datenbank schreibt
Datenpakete. **Umstieg:** Beim ersten Start übernimmt ECUWerkbank einen vorhandenen
Label-Ordner und die früheren Text-Dateien einmal in die Datenbank.

Für über 300 genormte Codes (P0xxx, P2xxx, U0xxx) sind **deutsche Grundtexte
eingebaut** (eigene Formulierungen, `src/dtc_db.rs`); deine Texte haben immer Vorrang.

```bash
./target/release/ecu-werkbank labels                      # zeigt geladene Labels
```

> Die Texte formulierst du selbst (oder nimmst sie aus offenen, genormten
> Quellen). Fremde Label-Dateien anderer Diagnoseprogramme liest ECUWerkbank
> nicht — der Inhalt gehört dir.

## Testen ohne Auto und ohne sudo

```bash
cargo test --lib          # TP 2.0 + KWP2000 gegen simuliertes Steuergerät (im Speicher)
# Ende-zu-Ende in einem privaten Netz-Namespace (vcan-Modul muss ladbar sein):
unshare -rn bash -c 'ip link add dev vcan0 type vcan && ip link set up vcan0 &&
  ./target/release/mockecu vcan0 & sleep 0.5; ./target/release/ecu-werkbank -i vcan0 autoscan'
```

`mockecu` stellt das Demo-Fahrzeug auf einem CAN-Interface bereit (drei UDS-,
drei TP-2.0-Steuergeräte, OBD-II am Motor; Werte erfunden).

### Golf-6-Simulation (nach dem echten Scan nachgebaut)

Neben dem erfundenen Demo-Fahrzeug gibt es einen Nachbau des Golf 6 (2010, 1.4 TSI)
aus dem echten Scan vom 28.10.2026: dieselben 17 Steuergeräte (5 UDS, 12 TP 2.0) mit
Adressen, CAN-IDs, Teilenummern und den 5 Fehlern (08851, P1000, 01627, 00097, 00929).
Auch die Eigenheiten sind drin: Motor (MED17) kennt nur `18 00`, antwortet erst mit
„Antwort folgt“, ABS meldet beim ersten Mal „besetzt“, Adresse 0x29 beantwortet nur den
Kanalaufbau, der Motor auf 0x7E0 spricht nur OBD-II, das Kombi meldet „Test nicht
abgeschlossen“-Einträge (keine Fehler).

```bash
ecu-werkbank -t golf6 report --voll           # Terminal
VAG_TRANSPORT=golf6 ecu-werkbank-gui          # GUI (oder oben „Demo“ → „Golf 6“ wählen)
VAG_DEMO=golf6 mockecu vcan0              # auf einem (virtuellen) CAN-Bus
```

Seit dem Testlauf am Auto (29.10.2026) haben auch die Motorblöcke 1–4 (8 Felder je
Block, wie beim MED17) und der Kilometerstand im Kombi den echten Aufbau. **Nicht echt**
sind die Fahrgestellnummer (erfunden, damit dein echter Fahrzeugordner unberührt bleibt)
und die Werte selbst — die kommen aus der Simulation.

## Kilometerstand aus dem Kombi (Golf 6)

Beim Golf 6 gibt das Motorsteuergerät über OBD keinen Kilometerstand heraus. ECUWerkbank
liest ihn darum beim Scan aus dem Kombiinstrument: UDS-Kennung 0x2203, 2 Byte in
10-km-Schritten (am Golf 6 2010 geprüft: `5E B8` = 24 248 → 242 480 km bei 242 488 km im
Tacho). Der Wert ist also auf 10 km abgerundet. Er landet im Protokoll und im
Fahrzeugordner. Zum Suchen in anderen Steuergeräten gibt es `rdid-scan` (nur lesen):

```
ecu-werkbank rdid-scan --tx 0x714 --rx 0x77E --von 0x2200 --bis 0x22FF --suche 242488
```

**Genauer Stand:** Wo das Kombi den km-genauen Stand ablegt, ist nicht veröffentlicht.
Einmal suchen (nur lesen, bis 1 Minute; Tacho genau ablesen, Auto nicht bewegen):

```
ecu-werkbank km-genau --tacho 242553   # sucht 0x2000–0x23FF, 0x0200–0x02FF, 0x1000–0x10FF im Kombi
ecu-werkbank km-genau                  # danach: genauen Stand lesen
```

Eine eindeutige Stelle wird im `profil.toml` des Fahrzeugs gemerkt (`[km_quelle]`); ab dann
nimmt jeder Scan den genauen Wert — aber nur, wenn er zum 10-km-Wert aus 0x2203 passt.
Ohne gemerkte Stelle versucht der Scan die übliche Hersteller-Kennung 0x2002 (3 Byte), ebenfalls nur
mit dieser Gegenprobe. GUI: Fahrzeug → Fahrzeuge & Wartung → Tachostand ins km-Feld,
„🔍 Stelle im Kombi suchen“. Endet der Tachostand auf **0**, wird nichts gemerkt: dann passt
auch jeder Wert in 10-km-Schritten, eine km-genaue Stelle ist nicht erkennbar. Erst suchen,
wenn die letzte Ziffer 1–9 ist. **Am Golf 6 (2010, Kombi 5K0920860F) geprüft am 07.11.2026:**
Das Kombi gibt den genauen Stand über die Diagnose **nicht** heraus (108 lesbare Kennungen,
kein Treffer bei Tacho 242 847; 0x2002 liefert nichts Passendes) — dort bleibt 0x2203 mit
10-km-Schritten die Quelle. Die Golf-6-Simulation hat einen genauen Stand nur mit
`VAG_SIM_KM_GENAU=1`.

## Service-Anzeige: lesen und zurückstellen

GUI: Fahrzeug → Service-Anzeige. CLI: `ecu-werkbank -f <Fahrzeug> service …`

Für einige Kombis bringt ECUWerkbank sie schon mit (nur lesen, aus eigenen Mitschnitten):
Polo 6R `6R0 920 860 J` (km/Tage bis und seit Service) und Golf 6 `5K0 920 860 F` (km/Tage seit Service).
Gefunden wird das Kombi über die Teilenummer aus dem letzten Scan; zurückstellen lässt es sich erst, wenn
die Rückstellung wie unten gelernt wurde.

Die Kennungen der Service-Werte im Kombi sind nicht veröffentlicht und je Kombi anders.
Sie stehen darum je Fahrzeug in `fahrzeug.toml` unter `[service]` und werden einmal gelernt:

```
ecu-werkbank -f "M-AB 123" service merken --name vorher     # nur lesen, ~1 min
#   Service mit den Tasten am Kombi zurückstellen  (ecu-werkbank service anleitung)
ecu-werkbank -f "M-AB 123" service merken --name nachher
ecu-werkbank -f "M-AB 123" service vergleich --uebernehmen  # geänderte Kennungen = Service-Werte
ecu-werkbank -f "M-AB 123" service                          # lesen (auch im Schnell-Check)
ecu-werkbank -f "M-AB 123" service zuruecksetzen --ja       # sichert vorher, liest nach, trägt Ölwechsel in den Wartungsplan ein (--ohne-wartung: nicht)
ecu-werkbank -f "M-AB 123" service rueckgaengig --ja        # alte Werte aus der Sicherung
```

Ändern sich Kennungen auch ohne Rückstellung (Uhrzeit …), einen dritten Stand
`--name ruhe` merken und `vergleich --ruhe ruhe` nutzen.

**Ohne Tasten-Rückstellung einrichten:** Anzeige im Kombi ablesen und suchen lassen. Mit
`--einrichten` werden eindeutige Treffer übernommen; bei der Rückstellung wird dann in
das gefundene Feld das neue Intervall geschrieben (übrige Bytes bleiben, wie sie sind):

```
ecu-werkbank -f "M-AB 123" service suche --km 4800 --tage 212 --oel-km 1200 --oel-tage 90 \
         --einrichten --intervall 30000,730,15000,365   # km,Tage Inspektion · km,Tage Ölwechsel (Serviceheft!)
ecu-werkbank -f "M-AB 123" service zuruecksetzen            # Vorschau, dann mit --ja
```

In der GUI: „Rückstellung einrichten“ → Anzeige-Werte eintragen → „Kombi jetzt lesen“ →
„Passende Kennungen suchen“ → je Wert einen Treffer anhaken → „Als Service-Rückstellung
einrichten“. Ein Treffer passt nur zufällig zur Zahl, wenn mehrere Kennungen denselben
Wert haben — darum je Wert genau einen wählen; die Sicherung macht jede Rückstellung
rückgängig. Verlangt das Kombi
eine Anmeldung (NRC 0x33), bricht die Rückstellung ab, und es wird nichts umgangen.
Das Demo-Fahrzeug hat Demo-Kennungen (0x22A0–0x22A3 am Motor, nur Simulation); im Golf-6-
Nachbau gibt es keine, weil die echten noch nicht gelernt sind.

## Umgebungsbedingungen bei TP-2.0-Fehlern

Zu jedem Fehler fragt ECUWerkbank die gespeicherten Umgebungsbedingungen ab — nur lesend:
zuerst VAG-Freeze-Frame (KWP 0x12 mit dem Fehlercode), sonst 0x17. Die Antwort `6C 01 …` wird
im Klartext gezeigt: Fehlerstatus, Priorität, Häufigkeit, Verlernzähler, Kilometerstand,
Datum/Uhrzeit und weitere Messwerte (z. B. Temperatur). Der Aufbau ist aus einem eigenen
Mitschnitt am Golf 6 abgeleitet und mit einem Werkstattgerät am selben Fehler verglichen
(25.11.2026), am Polo 6R bestätigt (26.11.2026). Steht im Datum ein Monat über 12, ist die Uhr
im Kombi nie gestellt worden — ECUWerkbank schreibt das dazu. Unbekannte Antworten bleiben als
„Umgebungsdaten (roh)“ stehen.

## Weitere Anschlüsse (DoIP, CAN FD, K-Leitung, J2534)

| Anschluss | Wofür | Befehl / Einstellung | Stand |
|---|---|---|---|
| **K-Leitung hinter dem Gateway** | ältere Steuergeräte, die das Gateway über CAN durchreicht (Polo 6R: ABS, Lenkhilfe) | automatisch im Scan; einzeln `ktunnel --adresse 0x03` | ✅ am Polo 6R (2010) |
| DoIP (Ethernet) | neuere Autos mit Diagnose über Netzwerk (etwa ab Golf 8) | `-t doip --port 169.254.1.10`, GUI-Transport „DoIP“ | 🟡 nur gegen simuliertes Gateway |
| CAN FD | Steuergeräte mit schnellem CAN | Adapter mit `fd on`, dann `VAG_CANFD=1` (nur Linux) | 🟡 auf vcan geprüft |
| K-Leitung mit KKL-Kabel | sehr alte VW (vor ~2004, KW1281) | `kline --port /dev/ttyUSB0 --adresse 0x01` (nur Terminal) | 🟡 nur Simulation |
| J2534-Adapter | nur Windows, 64-Bit-Treiber | `-t j2534`, GUI-Transport „J2534-Adapter“ | 🟡 nur gebaut |

**Automatisch erkennen:** `ecu-werkbank erkennen` (GUI: 🔎 neben dem Transport) fragt
gleichzeitig alle CAN-Adapter und sucht per Rundruf über jede Netzwerkkarte nach einem
DoIP-Gateway — nur lesend. Mit `-t auto` nimmt jeder Befehl den gefundenen Zugang; antworten
beide, wird DoIP genommen. CAN-Adapter und DoIP-Kabel dürfen gleichzeitig stecken (andere Pins),
es spricht aber immer nur eine Verbindung mit dem Auto. Für DoIP am USB-Ethernet-Adapter in den
Netzwerkeinstellungen „Nur Link-Local“ wählen.

**Läuft auch von selbst:** Ist in der Oberfläche ein CAN-Interface oder DoIP gewählt, sucht die
Fahrzeug-Erkennung beim Start und nach dem Einstecken auf beiden Wegen und stellt den Zugang
selbst um (auch wenn der CAN-Adapter nach dem Umstecken `can1` heißt). **Welche Adapter stecken?**
`ecu-werkbank adapter` bzw. „🔌 Verbindung“ listet CAN-Schnittstellen, serielle Adapter (FTDI/KKL,
ELM327, mit festem Namen unter `/dev/serial/by-id`) und Netzwerkkarten mit IP-Adresse — mit Ampel
und Hinweis, was fehlt. Dabei wird nichts gesendet.

**K-Leitung hinter dem Gateway** (aus einem eigenen Mitschnitt am Polo 6R mit Werkstattgerät):
Solche Steuergeräte antworten auf den TP-2.0-Kanalaufbau nur kurz mit `00 D0 xx`. Dann öffnet
ECUWerkbank den Tunnel (`200#<Ziel> C0 A0`, Tester 0x7A0, Antwort 0x7xx), schickt als erste
Nachricht die 5-Baud-Adresse und spricht danach KW1281 (ganze Blöcke) oder KWP2000 mit Kopf.
Nur lesen: Identifikation und Fehlerspeicher.

## Startseite: Fahrzeug auf einen Blick

Für das gewählte Fahrzeug zeigt die Startseite vier Karten (Kilometerstand mit km/Jahr,
gespeicherte Fehler mit Vergleich zum Scan davor, letzter Scan, nächste Wartung) und die
Steuergeräte mit Fehlern — ein Klick öffnet das Steuergerät unter „Steuergeräte“ zum Lesen
oder Löschen. Alles aus den gespeicherten Daten, ohne Verbindung. Kilometer- und
Fehlerverlauf (ab zwei Scans) stehen unter **Fahrzeug → Historie & Trends**.

### Fahrzeug automatisch erkennen

Die GUI merkt von selbst, wenn ein Auto angesteckt bzw. die Zündung eingeschaltet wird.
Rechts neben der Adapter-Anzeige steht dann „🚗 *Fahrzeug*“ statt „kein Auto“, und das
Fahrzeug wird anhand der Fahrgestellnummer gewählt (neu: angelegt). Gefragt wird nur
lesend und nur, wenn der Bus seit 5 s frei ist: erst das Kombi (UDS 0x714, Kennung
0xF190), sonst OBD Mode 09. Danach alle 10 s ein „Tester Present“ an dasselbe
Steuergerät — antwortet es nicht mehr, heißt es „Auto getrennt“. Ohne Auto (Adapter in
ERROR-PASSIVE) wird nicht dauernd gesendet, sondern nur auf die Zähler des Adapters
geschaut. Nur CAN-Interface und Demo, nicht ELM327. Klick auf die Anzeige schaltet die
Erkennung aus/an (gemerkt in `~/.local/share/ecu-werkbank/erkennung-aus`).

## Stand & Fahrplan

Ausführlich: [ROADMAP.md](ROADMAP.md) (Funktionen nach Nutzen/Aufwand),
Aufbau: [ARCHITECTURE.md](ARCHITECTURE.md), Sicherheit: [SECURITY_REVIEW.md](SECURITY_REVIEW.md),
Änderungen: [CHANGELOG.md](CHANGELOG.md), Mitmachen: [CONTRIBUTING.md](CONTRIBUTING.md),
Erweitern: [PLUGIN_DEVELOPMENT.md](PLUGIN_DEVELOPMENT.md).

Funktionsumfang gängiger Werkstatt-Diagnose (Funktionsnummern nach VAG-155x/VAS-505x)
und Stand in ECUWerkbank:

| Nr. | Funktion | UDS (ab ~2008) | TP 2.0 / KWP2000 |
|---|---|---|---|
| 00 | Auto-Scan / Report (PDF) | ✅ `autoscan`, `report` | ✅ `autoscan`, `report` |
| 01 | Steuergerät-Identifikation | ✅ `rdid` (0xF187, 0xF190 …) | ✅ `kwp-ident` (Softwarestand am Golf 6 bestätigt) |
| 02 | Fehlerspeicher lesen | ✅ `dtc` (VW-Fehlernummern wie beim Werkstattgerät) | ✅ `kwp-dtc` (Fehlerart am Golf 6 bestätigt) |
| 02 | … mit Umgebungsbedingungen | ✅ Snapshot je Fehler (km, Drehzahl … — unbekannte Werte roh) | ✅ VAG-Freeze-Frame (0x12) im Klartext, am Golf 6 mit Werkstattgerät verglichen |
| – | Auto-Scan-Protokolle einlesen (Verlauf, Umgebung, Fehlertexte) | ✅ `autoscan-import` | ✅ `autoscan-import` |
| 03 | Stellglieddiagnose | 🟡 `iocontrol` (roh) | ✅ `kwp-stellglied`, GUI Steuergeräte → Steuergerät wählen → „▶ Stellglieddiagnose“ (Ablauf per Mitschnitt an der Golf-6-Tür gelernt) |
| 04 | Grundeinstellung | 🟡 `routine` (roh) | ✅ nach eigenem Mitschnitt (GUI, `kwp-grundeinstellung`; Drosselklappe am Golf 6 geprüft) |
| 05 | Fehlerspeicher löschen | ✅ `clear` | ✅ `kwp-clear` |
| 06 | Ausgabe beenden | ✅ | ✅ Kanal wird sauber geschlossen |
| 07 | Codierung | ✅ `coding`, `code-write` | ✅ lesen `kwp-coding` (lang, kurz und Gateway — am Golf 6 bestätigt); Kurzcodierung schreiben `kwp-codierung-schreiben` (Golf-6-Tür geprüft); lange Codierung schreiben `kwp-langcodierung --neu` (✅ Kennung 0x0600 und Gateway, am Golf 6 selbst geschrieben; braucht Werkstattcode) |
| – | Codierungs-Sicherung / Vergleich / Zurückschreiben | ✅ `coding-*` | 🟡 nur sichern |
| – | Fahrzeug-Historie, Vorher/Nachher | ✅ `history`, `compare` | ✅ |
| 08 | Messwertblöcke | ✅ `rdid` + Labels | ✅ `kwp-block`, `kwp-blockscan`, Namen in einer Liste; Formeln am Golf 6 mit Werkstattgerät verglichen |
| 09 | Einzelmesswerte | ✅ einzelne Kennung | ✅ 🔍 am Messwertfeld (liest den Block wie das Werkstattgerät) |
| 10 | Anpassung | 🟡 sichern/vergleichen `anpassung-*`, Kennungen benennen; Schreiben nur mit Login | ✅ Kanäle lesen `kwp-anpassung` (Golf 6 Bordnetz/Einparkhilfe geprüft), sichern; Schreiben `kwp-anpassung-schreiben` (✅ Golf 6 Bordnetz, braucht Werkstattcode) |
| 11/16 | Login / Zugriffsberechtigung | 🟡 `login` (SecurityAccess, Bytecode vom Nutzer) | 🟡 `login --kwp` (am Auto ungeprüft) |
| 15 | Readiness | ✅ `obd-info` + Fahranleitung (GUI) | – |
| 18 | Fehlerpfade (alle möglichen Fehlercodes) | ✅ `fehler-geruest`, GUI Werkzeuge → Fehlerbilder | ❌ Dienst gibt es bei KWP nicht |
| 1A | Erweiterte Identifikation | ✅ `ident` (inkl. Betriebsnummer der letzten Codierung) | 🟡 `kwp-ident` |
| 33 | OBD-II/EOBD (Modi 01, 02, 03, 04, 07, 09, 0A) | ✅ `obd-*`, GUI „OBD-II“ (inkl. Freeze-Frame) | – |
| – | Messwerte protokollieren (CSV) | ✅ `obd-live --csv` | ✅ `kwp-block --csv` |
| – | Mitschnitt aufzeichnen/auswerten | ✅ `record`, `decode-log` | ✅ inkl. Prüfbericht |
| – | Mitschnitt als PCAP/ASC/BLF, Messwerte als MDF4, DBC-Signale | ✅ `log-export`, `csv-mdf`, `dbc-decode` | ✅ |
| – | Live-CAN-Monitor mit Rauschfilter | ✅ GUI „CAN-Monitor“ (nur zuhören) | ✅ |
| – | Steuergerät neu starten, Fehleranzahl | ✅ `ecu-reset` (mit `--ja`), `dtc-anzahl` | – |
| – | Service-Anzeige lesen / zurückstellen | 🟡 `service` (Kennungen je Fahrzeug lernen; Golf 6: km seit Service bestätigt) | – |
| – | Verbauliste (verbaute Steuergeräte, nach System) | ✅ `verbauliste`, GUI Steuergeräte → „📋 Verbauliste nach System“ | ✅ aus dem Scan |
| – | Gateway-Verbauliste direkt aus dem Gateway | ⏳ geplant (neuere Autos mit UDS-Gateway) | ✅ `gateway-verbauliste`, GUI-Knopf (Golf 6 geprüft) |
| – | Transportmodus | ❌ | ❌ |
| – | K-Leitung | – | ✅ hinter dem Gateway `ktunnel` (Polo 6R); 🟡 KKL-Kabel `kline` |

✅ geht · 🟡 teilweise · ⏳ geplant · ❌ geht nicht · – gibt es dort nicht

Als Nächstes:
- Restliche Messwert-Formeln (Bremsdruck, Beschleunigung, Drehrate …) mit einer
  gleichzeitigen Vergleichsmessung festnageln
- Gateway-Verbauliste bei neueren UDS-Gateways
- DoIP, KKL-Kabel und J2534 an echter Hardware prüfen; KKL-Kabel auch in der Oberfläche
- USB-CAN unter Windows und macOS am Auto prüfen (unter Linux mit demselben Adapter getestet)
- **Steuergeräte-Adresskarte** aus eigenen `discover`-Mitschnitten

## Lizenz, Marken, Quellen

ECUWerkbank steht wahlweise unter der **MIT-Lizenz** ([LICENSE-MIT](LICENSE-MIT)) oder der
**Apache-Lizenz 2.0** ([LICENSE-APACHE](LICENSE-APACHE)). © 2026 dflow81.

**Marken:** ECUWerkbank ist ein unabhängiges Projekt und **nicht** mit der Volkswagen AG,
ihren Marken (VW, Audi, Seat, Škoda) oder mit Ross-Tech LLC verbunden. Genannte
Marken gehören ihren Inhabern und werden nur beschreibend verwendet.

**Fremde Daten:** ECUWerkbank liefert **keine** Label-Dateien, Datenbanken oder
Schlüssel von Ross-Tech oder Volkswagen mit und liest keine Label-Dateien anderer
Diagnoseprogramme. Login-Verfahren (SA2) muss der
Nutzer selbst vorgeben. Protokolle (ISO-TP, UDS, KWP2000, TP 2.0) sind nach
öffentlichen Normen bzw. öffentlicher Community-Dokumentation selbst umgesetzt.

**Quellen der Login-Prüfwerte:** Die Prüfwerte der Seed/Key-Verfahren (SA2, KWP-XOR)
stammen aus öffentlichen Projekten; Herkunft und MIT-Hinweis siehe
[CREDITS.md](CREDITS.md).

**Mitgelieferte Bibliotheken:** alle unter freien Lizenzen (MIT, Apache-2.0, BSD, Zlib …;
Liste: `cargo metadata`). Die Oberfläche enthält über `egui` Schriften unter der
SIL Open Font License und der Ubuntu Font Licence — bei Weitergabe fertiger Programme
deren Lizenztexte beilegen.
