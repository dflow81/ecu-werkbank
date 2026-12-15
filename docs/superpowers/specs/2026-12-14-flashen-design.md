# Flashen (Roadmap 37) — Entwurf

Stand: 14.12.2026 · baut auf dem Benutzersystem auf (`2026-12-14-benutzer-rollen-design.md`)

## Absicht

ECUWerkbank soll Steuergeräte mit neuer Software beschreiben können, und zwar mit **freier Software**
(eigene oder offene Dateien) und mit **Hersteller-Software aus ODX/PDX-Dateien, die der Nutzer selbst
gekauft hat** (z. B. über erWin). Vorher soll sich die vorhandene Software, soweit das Steuergerät es
erlaubt, auslesen und sichern lassen. Der Nutzer hat noch keine Dateien und kein Tisch-Steuergerät.
Die Funktion wird jetzt gebaut und vollständig in der Simulation geprüft; echte Tests folgen, wenn
Dateien und Hardware da sind.

Ein Fehler beim Flashen kann ein Steuergerät unbrauchbar machen. Darum gilt: **Sicherheit vor Umfang.**

## Ziele

- Flash-Dateien lesen: `.bin` (mit Startadresse), Intel-HEX, Motorola-S19, ODX/PDX mit Flash-Teil (ODX-F).
- Jede Datei wird zu einem **Flash-Plan**; ein einziger Ablauf führt jeden Plan aus.
- Vor dem ersten Byte: Plan anzeigen, alle Prüfungen bestehen, Sicherung anlegen.
- Ablauf nach ISO 14229 (UDS über CAN/ISO-TP), mit Fortschritt, Prüfsummen und Wiederaufnahme nach Abbruch.
- Software auslesen (vorhandenes `speicher-lesen`, 0x23) und als wieder flashbare Datei speichern.
- Ein simuliertes Steuergerät mit Bootloader, an dem sich alles prüfen lässt, auch Fehlerfälle.

## Nicht-Ziele

- KWP2000 / TP 2.0 (Golf-6-Zeit) — später, wenn es dafür Dateien gibt.
- Ablauf vollständig aus ODX-Diagnosediensten ausführen (Ansatz C).
- Flash-Abläufe als Skripte oder Plugins (Ansatz B; Flasher-Plugins bleiben abgelehnt).
- Mehrere Steuergeräte in einem Durchgang.

## Anti-Ziele (das darf nie passieren)

- Verschlüsselte Container (FRF o. ä.) entschlüsseln — auch nicht als Konverter.
- Signaturprüfung eines Steuergeräts umgehen; Software verändern, um eine Prüfung zu überlisten.
- Online-Freigabe des Herstellers (SVM, GeKo, SFD) nachbauen.
- Hersteller-Dateien oder Freischaltverfahren mitliefern. Das Verfahren stammt nur aus der Datei des Nutzers.
- Flashen ohne Stufe „Flashen“, ohne PIN, ohne Freigabe oder ohne Protokolleintrag.
- Ein Byte schreiben, bevor Plan, Steuergerät, Spannung und Sicherung geprüft sind.
- Flashen über die Kommandozeile am echten Auto (sie bleibt dort bei Stufe 1).

Verschlüsselte oder komprimierte Datenblöcke einer ODX-Datei werden **unverändert** übertragen; das
Steuergerät entpackt sie selbst (Datenformat-Kennung in 0x34). ECUWerkbank entschlüsselt nichts.

## Einschränkungen

- cargo nur mit `-j 2`; Tests mit eigenem Datenordner; kein Wort für den alten Fremdprogramm-Namen in Texten.
- Alle Texte über `tr!`, englische Übersetzung vollständig.
- Daten aus ODX/PDX bleiben lokal (Quelle `ODX`/`PDX`, nie exportiert), wie beim bestehenden Import.

## Ansätze

- **A) Eigenes Flash-Modul mit gemeinsamem Flash-Plan** — gewählt. Prüfungen an einer Stelle,
  vollständig mit der Simulation testbar, neue Formate brauchen nur einen Leser.
- B) Abläufe als Skripte — flexibel, aber Prüfungen nicht garantierbar; widerspricht „keine Flasher-Plugins“.
- C) Ablauf vollständig aus ODX — passt am genauesten zu Hersteller-Dateien, aber sehr aufwendig, für freie
  Dateien trotzdem ein zweiter Ablauf nötig und ohne echte Dateien kaum prüfbar.

## Entwurf

### Flash-Plan

Ein Plan enthält:

- **Ziel:** Steuergerät-Adresse (UDS-Anfrage-/Antwort-ID), erwartete Identifikation (Teilenummer,
  Hardware-Stand, Software-Stand vorher, wo bekannt), neuer Software-Stand.
- **Blöcke:** je Block Startadresse, Länge, Daten, Datenformat-Kennung für 0x34 (0x00 = unverändert),
  Löschbereich, Prüfsumme (Art und Wert, falls die Datei eine nennt).
- **Freischaltung:** Sicherheitsstufe (z. B. 0x11) und Verfahren — `keins` oder ein Verfahren aus der Datei
  (siehe unten).
- **Schritte:** die Routinen für Vorbedingungen, Löschen, Speicher prüfen, Abhängigkeiten prüfen, mit
  ISO-14229-Vorgaben (0xFF00 Löschen, 0xFF01 Abhängigkeiten) und der Möglichkeit, sie aus der Datei zu ersetzen.
- **Herkunft:** Datei, Format, Prüfsumme der Datei (SHA-256), Quelle (frei / ODX / PDX).

### Dateien lesen

- **ODX/PDX:** Der vorhandene Leser (`src/db/odx.rs`, PDX als ZIP) wird um den Teil `FLASH` erweitert:
  `ECU-MEM` → `SESSION` (erwartete Kennungen, Prüfsummen, Freischaltung) → `DATABLOCK` mit `SEGMENT`s →
  `FLASHDATA` (intern oder als Datei im PDX; Formate binär, Intel-HEX, Motorola-S). Hat eine Datei mehrere
  Sessions, wählt der Nutzer eine; vorgeschlagen wird nur eine, die zur gelesenen Identifikation passt.
- **Freie Dateien:** `.bin` braucht eine Startadresse; HEX und S19 tragen ihre Adressen selbst. Die fehlenden
  Angaben (Steuergerät, Löschbereich, Freischaltung, erwartete Identifikation) stehen in einer kleinen
  **Flash-Beschreibung** (TOML neben der Datei, gleicher Name + `.flash.toml`) oder werden in der Oberfläche
  eingegeben und dann dort gespeichert.

### Freischaltverfahren

- Verfahren `keins`: kein Security Access (Prüf-Steuergeräte).
- Verfahren aus der Datei: Liegt in der ODX-Datei (oder in der Flash-Beschreibung) ein Verfahren in einem
  bekannten, öffentlich beschriebenen Format vor, führt ECUWerkbank es aus, um aus dem Seed den Key zu
  berechnen. Als erstes Format: der bei VW übliche Bytecode (SA2). *(Meine Entscheidung: nur dieses eine
  Format zu Beginn; weitere nur bei Bedarf.)*
- Kein passendes Verfahren in der Datei → der Plan ist **nicht ausführbar**; Abbruch vor jedem Schreiben.
- ECUWerkbank liefert kein Verfahren mit und kennt keine Schlüssel.

### Prüfungen vor dem Schreiben

Der Plan ist erst „bereit“, wenn alle grün sind; die Oberfläche zeigt jede einzeln:

1. Stufe „Flashen“ wirksam (nach Leerlauf: PIN), Freigabe `Flashen`, Protokoll schreibbar.
2. Datei unversehrt (Prüfsummen aus der Datei stimmen, Blöcke überlappen nicht, passen in den Löschbereich).
3. Steuergerät antwortet; Identifikation (F187 Teilenummer, F191 Hardware, F189/F195 Software) passt zur
   Datei. Abweichung → nicht bereit; bewusstes Übergehen nur bei fehlender Angabe in der Datei, mit
   ausdrücklicher Bestätigung.
4. Spannung ≥ 12,5 V. Quelle: Adapter-Spannung, wo der Adapter sie liefert (J2534, ELM327), sonst OBD
   PID 0x42 vor dem Start. *(Meine Entscheidung: Während der Übertragung wird nur dort laufend gemessen, wo
   der Adapter die Spannung selbst liefert — eine OBD-Abfrage auf dem Bus würde die Übertragung stören.
   Ohne Adapter-Spannung ist die Bestätigung „Ladegerät angeschlossen“ Pflicht.)*
5. Sicherung angelegt: Identifikation, Codierung, Anpassungen (vorhandene Sicherungsfunktionen) und — wenn das
   Steuergerät es zulässt — die Software selbst. Fehlt die Software-Sicherung, wird das angezeigt; es ist
   kein Abbruchgrund.
6. Simulation: Prüfungen 4 und 5 laufen gegen die Simulation; protokolliert wird wie sonst in der Simulation
   nicht.

### Ablauf

1. Erweiterte Sitzung (10 03), Vorbedingungen prüfen (Routine, falls im Plan).
2. Fehlerspeicher-Aufzeichnung aus (85 02), normale Kommunikation aus (28 03 01) — funktional, wie üblich.
3. Programmiersitzung (10 02), Freischaltung (27 xx).
4. Fingerprint schreiben, falls im Plan (z. B. 2E F15A mit Datum und Werkstattnummer aus den Einstellungen).
5. Je Block: Löschen (31 01 FF00), 34, 36 … mit Blockzähler, 37, Speicher prüfen (Routine mit Prüfsumme).
6. Abhängigkeiten prüfen (31 01 FF01), Neustart (11 01).
7. Nach dem Neustart: Identifikation lesen, neuen Software-Stand mit dem Plan vergleichen,
   Kommunikation und Fehlerspeicher-Aufzeichnung wieder ein (28 00 01, 85 01), Fehlerspeicher lesen.
8. Eingriffsprotokoll: wer, wann, Steuergerät, Software alt → neu, Datei mit SHA-256, Ergebnis, bei Fehler der Schritt.

Tester-Present läuft während des ganzen Ablaufs. Negative Antworten 0x78 (Antwort folgt) werden abgewartet.

### Abbruch und Wiederaufnahme

- Abbrechen geht nur zwischen zwei Blöcken; die Oberfläche sagt deutlich, dass das Steuergerät danach im
  Bootloader bleibt.
- Bricht ein Ablauf ab (Fehler, Spannung, Verbindung), wird der Stand im Fahrzeugordner gespeichert
  (Plan, letzter vollständiger Block).
- **Wiederaufnahme:** Antwortet das Steuergerät nur noch in der Programmiersitzung, erkennt ECUWerkbank das
  beim nächsten Versuch und bietet an, denselben Plan ab Schritt 3 erneut auszuführen (immer alle Blöcke,
  nicht ab der Mitte). Die Identitätsprüfung entfällt dann, weil die Anwendung fehlt — das wird angezeigt.

### Auslesen

- Baut auf `speicher-lesen` (0x23) auf; zusätzlich RequestUpload (35/36/37), wo das Steuergerät 0x23 ablehnt.
- Speichert `.bin` plus Flash-Beschreibung (Adressen, Identifikation), sodass sich die Datei wieder flashen lässt.
- Stufe wie heute `SpeicherLesen` (Codieren).

### Rechte und Sicherheitsnetz

- `FLASH_ABLAUF_VORHANDEN` wird `true`; Stufe „Flashen“ lässt sich Konten zuweisen (PIN Pflicht wie ab Codieren).
- Die Flash-Dienste (UDS 34–37, 3D, 28, 85, 10 02) gehen nur mit Freigabe `Flashen` hinaus; ohne bleiben sie gesperrt.
- Kommandozeile: `flash plan` (Datei prüfen, nur lesen) und `flash` nur gegen die Simulation.

### Oberfläche

Neue Seite **Werkzeuge → Flashen** (nur sichtbar ab Stufe „Flashen“, sonst ausgegraut mit Hinweis):

1. **Datei wählen** — Format wird erkannt; bei freien Dateien fehlende Angaben eingeben.
2. **Plan prüfen** — Blöcke, Adressen, Größen, geschätzte Dauer, alle Prüfungen mit grün/rot.
3. **Flashen** — Bestätigung mit PIN, Fortschritt je Block, Spannung, Ende mit Vorher/Nachher.

Daneben **Software auslesen**. Der Wiederaufnahme-Hinweis erscheint oben, wenn ein abgebrochener Stand existiert.

### Simulation

Ein simuliertes Steuergerät mit Bootloader (eigene Adresse, im Demo- und Golf-6-Modell) mit Speicher,
Lösch- und Prüfroutinen, Sicherheitsstufe mit einem Test-Verfahren im gleichen Bytecode-Format, und
einstellbaren Fehlern über `--demo-muster`: Abbruch nach Block n, falsche Prüfsumme, Unterspannung,
Freischaltung abgelehnt, Steuergerät bleibt im Bootloader.

### Prüfung (Abnahme)

- Leser: Tests mit selbst erstellten ODX-F-, PDX-, HEX-, S19- und BIN-Dateien (keine Hersteller-Daten im Repo).
- Ablauf: Ende-zu-Ende gegen den simulierten Bootloader, einschließlich aller Fehlerfälle und Wiederaufnahme.
- Rechte: ohne Stufe/Freigabe kein Flash-Dienst auf dem Bus; Kommandozeile am echten Auto gesperrt.
- Oberfläche: Fotos der drei Schritte in der Simulation.
- Echte Hardware: erst ein Steuergerät auf dem Tisch, nie zuerst am Auto (Roadmap 37, Punkt 7).

## Dem Umsetzer überlassen

Namen von Modulen und Typen, Aufteilung in Dateien, Aussehen der Seite im Rahmen der drei Schritte,
Wahl der HEX-/S19-Parser (eigene kleine Parser sind in Ordnung), Zeitgrenzen und Wiederholungen beim
Übertragen innerhalb der Norm.

## Doku

README DE/EN, Handbuch DE/EN (neues Kapitel „Flashen“, Bilder aus der Simulation), CHANGELOG, ROADMAP
Punkt 37 und die beiden geänderten Grundsätze (Hersteller-Dateien des Nutzers, Verfahren nur aus seiner Datei).

## Prüfung (Abnahme 14.12.2026)

Abgenommen vom Koordinator (der opus-Implementierer fiel am 5h-Limit aus; Doku/Übersetzung/Abnahme
inline fertiggestellt). Handbuch-Bilder (Seiten `flashen`/`flashen-plan`) und der PDF-Neubau sind
bewusst auf einen betreuten Schritt mit dem Nutzer verschoben (Xephyr nötig, regeneriert auch
unbeteiligte Screenshots); Kapiteltext DE/EN und die Seiten-Einträge im Bilderskript sind vorbereitet.

- **Tests:** volle Suite `cargo test -j 2` grün — lib 515 bestanden/0 fehlgeschlagen/5 ignoriert,
  GUI-Binary 27/0 (1 ignoriert), `flash_cli` 2/0, übrige Integrationstests 10/2/1/1, alle 0 Fehler.
  `tests/audit_review.rs` mit `--test-threads=1`: 10/0.
- **Übersetzung:** `lang/en.toml` 100 % (4212/4212), `--verwaist` keine (3 alte Einträge entfernt,
  `.bak` gelöscht).
- **Clippy:** `--all-targets -- -D warnings` nativ sauber; windows-gnu separat (Toolchain-abhängig).
- **Ende-zu-Ende (Simulation, `-t demo`, Scratch-Datenordner):** `flash plan` zeigt Plan + Vorprüfungen
  (nur lesen); voller `flash` mit SA2-Plan gegen den Bootloader (0x7E5) läuft durch alle Schritte
  (Sitzung → Freischalten → Fingerprint → Löschen → Senden → Prüfen → Abhängigkeiten → Neustart →
  Kontrolle → Fertig, Software 0001 → 0002); erzwungener Abbruch (`flash=abbruch:1`) lässt das Gerät
  im Bootloader und speichert den Stand mit Hinweis auf Wiederaufnahme (die Resume-Logik selbst in den
  lib-Tests, da der Simulator je CLI-Aufruf zustandslos ist). Pflicht-Sicherung nicht übergehbar,
  Flashen am echten Auto über die Kommandozeile gesperrt (Hinweis auf die Oberfläche).
- **Diff-Prüfung auf den alten Fremdprogramm-Namen: 0 Treffer.**

**Bekannte Grenzen (am echten Steuergerät unbestätigt):** Fingerprint-DID, Löschroutinen-Parameter und
die Status-Byte-Regel der Prüfsummenroutine folgen gängiger UDS-Praxis, sind aber Annahmen; die laufende
Spannungsmessung wirkt nur mit ELM327 (ATRV), andere Adapter nur mit der einen Prüfung vor dem Start.
