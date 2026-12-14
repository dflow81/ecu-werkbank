# Benutzer und Rollen — Design

Stand: 14.12.2026 · Grundlage für den späteren Flash-Ablauf (Roadmap 37)

## Warum

ECUWerkbank soll von mehreren Personen genutzt werden, auch an einem gemeinsamen
Rechner (Werkstatt, Verein). Nicht jede Person soll alles dürfen. Vor allem soll das
spätere Flashen nur möglich sein, wenn jemand ausdrücklich dafür freigeschaltet ist.
Das System ist die Vorbereitung dafür: Bevor ein Flash-Ablauf gebaut wird, muss
feststehen, dass **kein schreibender Zugriff ans Auto ohne Freigabe** möglich ist.

Damit wird die Streichung von Roadmap-Punkt 59 (18.11.2026, „Ein-Personen-Programm“)
aufgehoben. Punkt 59 wird wieder aufgenommen.

## Ziele

- **Schutz vor Versehen:** Niemand codiert oder flasht aus Versehen oder ohne Stufe.
- **Nachweis:** Je Fahrzeug steht fest, *wer* wann *was* an welchem Steuergerät geschrieben hat.
- **Sicherheitsnetz:** Eine schreibende Anfrage, die keine Freigabe hat, wird an der
  Engstelle zum Bus gesperrt, auch wenn eine Funktion die Prüfung vergessen hat.

## Nicht-Ziele

- **Kein Schutz vor Absicht:** Wer Dateien im Datenordner ändern oder den Quellcode
  bauen kann, kommt an den Stufen vorbei. Das ist bewusst so (Entscheidung Q2: Versehen + Nachweis).
- Keine Online-Konten, kein Server, keine Anmeldung über das Netz.
- Kein Flash-Ablauf. Stufe 3 gibt es, sie schaltet aber noch nichts frei.
- Die Kommandozeile wird nicht entfernt (eigenes, späteres Thema).

## Anti-Ziele (wäre ein Fehlschlag, selbst wenn es „funktioniert“)

- Eine schreibende Funktion umgeht die Prüfung still.
- Ein laufender Schreib- oder Flash-Vorgang wird durch Abmelden oder Herabstufen unterbrochen.
- Üben in der Simulation wird für Lese-Konten unmöglich.
- Der Alltag wird lästig: Lesen ist mit einem Klick erreichbar, ohne PIN.

## Entscheidungen

### Stufen (aufeinander aufbauend)

| Stufe | Name | darf zusätzlich |
|---|---|---|
| 1 | Lesen & Werkstatt | Scan, Fehler lesen und **löschen**, Messwerte, Berichte, CAN-Monitor, Service zurücksetzen, Stellglieder, Grundeinstellung |
| 2 | Codieren | Codierung, Anpassungen, Login am Steuergerät (SecurityAccess/SA2), Speicher lesen (UDS 0x23) |
| 3 | Flashen | vorerst nichts. Der Flash-Ablauf bleibt gesperrt, bis „Plan: Flashing“ erfüllt ist |

Genauer zugeordnet (Entscheidungen Q15–Q17):

- **Freier Experten-Bereich „Routine & Stellglied“** (beliebige 0x31/0x2F an beliebige ID,
  `svc_plan_bauen`/`svc_senden` in `src/bin/gui/kern.rs`): **Stufe 2**. Stellglieder und
  Grundeinstellungen, die das Programm aus seinem Katalog anbietet, bleiben Stufe 1.
- **Service-Reset:** einen *bekannten* Reset (aus der Datenbank oder schon gespeichert)
  **ausführen** ist Stufe 1. Einen neuen Reset **anlernen und speichern**
  (`service::aus_suche`, `in_datenbank`) ist Stufe 2.
- **Login am Steuergerät innerhalb einer Stufe-1-Aktion:** erlaubt. Die Freigabe der
  Aktion darf 0x27 mitsenden, wenn das Login-Verfahren für dieses Gerät schon hinterlegt
  ist. Einen Login frei auszuführen oder ein Verfahren zu hinterlegen bleibt Stufe 2.

„Verwalten“ ist **keine Stufe**, sondern ein Haken am Konto: Konten anlegen und löschen,
Stufen vergeben, PIN zurücksetzen. Es muss immer mindestens einen Verwalter geben.
Der letzte Verwalter kann sich den Haken nicht selbst nehmen und sich nicht löschen.

### Konten und Anmeldung

- Konten liegen in `<Datenordner>/benutzer.toml`: Name, Stufe, Verwalten, PIN-Hash, Salz.
- **PIN** nur für Konten ab Stufe 2. Gespeichert wird sie gesalzen mit einem langsamen
  Hash-Verfahren (z. B. Argon2), nie im Klartext.
- **Erster Start** (keine `benutzer.toml`, auch bei bestehender Installation nach dem
  Update): Einrichtung des ersten Kontos, automatisch Verwalter mit Stufe 2 und PIN.
  Jedes weitere Konto startet mit Stufe 1.
- **Start der Oberfläche:** ein Anmeldefenster mit der Namensliste. Lese-Konten melden sich
  mit einem Klick an, höhere Konten mit PIN.
- **Leerlauf:** Nach 15 Minuten ohne Eingabe (einstellbar) bleibt der *Name* angemeldet,
  die wirksame Stufe fällt aber auf 1. „🔓 Codieren“ und die PIN heben sie wieder an
  (ähnlich wie sudo). Während eine Freigabe aktiv ist (siehe unten), wird **nie**
  herabgestuft. Das geschieht erst danach.
- **PIN vergessen:** Ein anderer Verwalter setzt sie zurück. Gibt es keinen, löscht man
  `benutzer.toml` und richtet neu ein. Protokolle und Fahrzeugdaten bleiben dabei erhalten.
- Oben in der Leiste steht immer: Name, wirksame Stufe, „Benutzer wechseln“ und gegebenenfalls „🔓“.

### Simulation

- Gegen die Simulation (`Backend::Demo`: GUI „Demo“, `-t demo/golf6/polo6r/aufnahme:…`)
  und gegen virtuelle CAN-Schnittstellen (`vcan*`, in der Oberfläche wie in der
  Kommandozeile, *Entscheidung Claude*: darüber ist kein Auto erreichbar)
  ist **alles bis Stufe 2** erlaubt, auch für Lese-Konten, damit man gefahrlos üben kann.
  Diese Vorgänge kommen nicht ins Fahrzeugprotokoll. In der Oberfläche steht sichtbar
  „Simulation“ dabei.
- Flash-Dienste bleiben auch in der Simulation gesperrt, solange kein Flash-Ablauf existiert.

### Kommandozeile

- Sie bleibt im Repo als Entwickler- und Testwerkzeug, **ohne Konten**.
- Gegen ein echtes Fahrzeug darf sie nur Stufe 1. Gegen die Simulation und gegen
  virtuelle CAN-Schnittstellen (`vcan*`, Prüfstand mit `mockecu`) darf sie alles bis Stufe 2.
- Sie wird **aus den Paketen genommen** (deb, AppImage, Windows, Mac). Ausgeliefert wird
  nur die Oberfläche (und `mockecu`, sofern es heute mitkommt).

### Skripte, Web, Plugins

- Rhai-Skripte und die Web-/Handy-Schnittstelle sind heute schon rein lesend. Das bleibt so,
  und das Sicherheitsnetz gilt auch für sie.
- Flasher- und Codierer-Plugins bleiben abgelehnt.

### Protokoll der Eingriffe

- Je Fahrzeug `…/fahrzeuge/<Schlüssel>/eingriffe.jsonl` (gleicher Fahrzeugordner wie die Historie).
  Es wird nur angehängt, nie überschrieben.
- Eine Zeile je Eingriff: Zeit, Name, wirksame Stufe, Steuergerät (Adresse, Teilenummer,
  falls bekannt), Art des Eingriffs, alter und neuer Wert (falls zutreffend), Ergebnis.
- Ist kein Fahrzeug bekannt (freie ID im Experten-Bereich, vor dem Lesen der VIN,
  gesperrter Versuch ohne Fahrzeugbezug), geht der Eintrag in
  `<Datenordner>/eingriffe-ohne-fahrzeug.jsonl` (*Entscheidung Claude*). Die Sitzung merkt
  sich dafür das aktuelle Fahrzeug, sobald es bekannt ist. Kein Eintrag geht verloren.
- Gesperrte Versuche werden ebenfalls festgehalten („unerwarteter Schreibversuch“ oder
  „Stufe reicht nicht“).
- Rein lesende Vorgänge werden nicht protokolliert.
- Anzeige in der Historie, im Reparaturbericht und in der Fahrzeugakte.

## Gewählter Ansatz: Freigabe + Sicherheitsnetz (C)

Betrachtet wurden drei Wege:

- **A, nur Sperre an den Bus-Engstellen** nach Diensttyp: Es rutscht nichts durch, aber
  die Einstufung ist zu grob. Ein Service-Reset nutzt teils denselben Dienst (0x2E) wie
  das Codieren. Das Protokoll enthielte nur Rohbytes.
- **B, nur Prüfung in jeder schreibenden Funktion:** Die Einstufung ist genau und das
  Protokoll lesbar, aber jede vergessene Stelle schreibt ungeprüft. Die schreibenden
  Funktionen sind über viele Module verteilt.
- **C, Freigabe + Sicherheitsnetz (gewählt):** Eine Funktion, die schreiben will, holt
  sich zuerst eine **Freigabe** für eine Aktion an einem bestimmten Steuergerät. Dabei
  wird die Stufe geprüft und der Protokolleintrag angelegt. An den Engstellen zum Bus
  geht jede Anfrage, die nicht auf der Lese-Liste steht, nur mit passender aktiver
  Freigabe durch. Sonst wird sie gesperrt und protokolliert. Eine vergessene Stelle
  fällt so beim Testen sofort auf, statt still zu schreiben.

### Bausteine

- Neues Modul (z. B. `src/rechte.rs`) in der Bibliothek:
  - `Stufe`, `Konto`, Laden und Speichern der Konten, PIN prüfen.
  - die angemeldete Sitzung (prozessweit, mehrere Threads): Name, wirksame Stufe.
  - `Aktion` (z. B. `FehlerLoeschen`, `ServiceReset`, `Stellglied`, `Grundeinstellung`,
    `Codieren`, `Anpassen`, `SteuergeraetLogin`, `SpeicherLesen`, `Flashen`) mit
    zugehöriger Mindeststufe und den Diensten, die sie erlaubt.
  - `Freigabe`: ein Objekt, das nur so lange gilt, wie es existiert (RAII), gebunden an
    Steuergerät und Aktion. Beim Holen werden Stufe und Simulation geprüft und der
    Eintrag ins Protokoll geschrieben. Beim Ende wird das Ergebnis nachgetragen.
- **Engstellen auf Dienst-Ebene**, an denen das Netz greift: `Uds::request` (trägt auch
  OBD-II), der TP-2.0-Kanal (`tp20::Channel::request/send`), `kwp`, und die K-Leitung im
  Gateway-Tunnel `ktunnel::KwpK::anfrage`. `kw1281` ist heute nur lesend. Kommt dort ein
  schreibender Blocktyp hinzu, gilt dasselbe Netz.
- **Rohe CAN-Sender** (*Entscheidung Claude*): Einzelne Frames werden nicht entschlüsselt,
  das wäre bei Mehrfach-Frames, TP 2.0 und Tunnel unzuverlässig. Stattdessen gibt es eine
  feste Liste bekannter, rein lesender Rohsender:
  - `uds::vag_sweep` (`22 F187`)
  - der Fremd-Scan in `fremd.rs` (`3E 00`)
  - Kanalaufbau und Rahmen von TP 2.0 und Tunnel unterhalb der Dienst-Engstellen
  - `replay::auf_vcan` (nur vcan)

  Diese Sender tragen eine Kennung „lesend nach Bauart“. Jeder andere rohe Sendeweg wird
  verweigert, bis er eingeordnet ist.
- **Lese-Liste** (geht ohne Freigabe durch): Grundlage sind `uds_nur_lesen` und
  `kwp_nur_lesen` aus `diagnosepaket.rs`, ergänzt um die lesenden OBD-II-Modi
  (0x01–0x03, 0x05–0x0A). OBD-Modus 0x04 ist „Fehler löschen“ (Stufe 1). Alles andere
  braucht eine Freigabe (fail-closed).
- Die vorhandene TP-2.0-Schreibsperre (`kwp::darf_senden` mit `Schreiben::Probelauf`)
  bleibt zusätzlich bestehen (*Entscheidung Claude*).
  Programmier-Sitzung (UDS 0x10 0x02) und 0x34–0x37/0x3D gehören immer zur Aktion `Flashen`.
- **Oberfläche:** Knöpfe für Aktionen über der wirksamen Stufe sind ausgegraut, mit dem
  Hinweis „braucht Stufe Codieren“ und dem „🔓“-Weg. In der Simulation sind sie aktiv.
  Kontenverwaltung als eigene Ansicht, nur für Verwalter sichtbar.

## Was dem Umsetzer überlassen bleibt

- Genaue Zuordnung jedes einzelnen Dienstes und Untertyps zu Aktion und Stufe
  (z. B. welche UDS-0x31-Routinen „Grundeinstellung“ sind).
- Wie die Freigabe das Steuergerät erkennt (Anfrage-ID, TP-2.0-Adresse, K-Leitungs-Adresse).
- Wie Tests das Netz „wie am echten Auto“ prüfen, obwohl die Simulation alles erlaubt
  (z. B. ein Test-Schalter für einen strengen Modus).
- Wahl der Hash-Bibliothek, Mindestlänge der PIN, Aufbau der Anmelde- und Verwaltungsansicht.
- Wo die Leerlaufzeit eingestellt wird.

## Rahmen

- Alle Texte über `tr!` und mit englischer Übersetzung in `lang/en.toml`.
- Kein Wort über fremde Diagnoseprogramme in Texten, Code oder Release-Notizen.
- Handbuch (DE/EN), README, ROADMAP (Punkt 59 wieder auf, Punkt 37 verweist darauf)
  und CHANGELOG nachziehen. Neue Version (Vorschlag 1.10.0).
- Tests gegen die Simulation nur mit eigenem Datenordner im Scratchpad
  (`XDG_DATA_HOME`/`XDG_CONFIG_HOME` bzw. `VAG_DATA_DIR`), nie gegen den echten.
- `cargo` nur mit `-j 2` (Rechner friert sonst ein).
