# ECUWerkbank-Startseite neu anordnen — Design

## Intent und Warum

Auftrag: Die GUI bekommt eine linke Seitenleiste mit sechs Zielen
(Übersicht, Diagnose, Fahrzeug & Service, Datenbank, Werkzeuge,
Konfiguration) statt der heutigen zwei Kopfzeilen-Reiterreihen, dazu eine
neue, eigenständige Konfigurationsseite und eine umgebaute Übersicht mit
Kennzahlen-Karten, drei Aktionen und einer Scan-Tabelle. Vorlage: ein
Bildentwurf (Dunkelmodus) mit Seitenleiste, vereinfachter Kopfzeile und der
neuen Übersicht.

Geprüfter Ausgangspunkt: `main` bei Commit `1df448e`.

## Ist-Zustand (Recherche)

- `src/bin/gui.rs`: Kopfzeile (`TopBottomPanel::top`) enthält heute
  Programmtitel+Version, Transport-Combobox (Adapterwahl), iface/port-Felder,
  🔎-Erkennen-Knopf, Fahrzeugauswahl, „🔌 Verbindung“-Knopf, „✅
  Schnell-Check“- und „📄 Fehler-PDF“-Knöpfe, rechts Benutzerleiste,
  Hell/Dunkel-Knopf, Sprachauswahl. Darunter zwei Reiterzeilen: Gruppen
  (`GROUPS`, `gui.rs:2189`) und die Seiten der aktiven Gruppe.
- `GROUPS` hat vier Einträge: „🔧 Diagnose“ (Steuergeräte, TP 2.0, OBD-II,
  Codierung, Prüfen & Fehlersuche, Sicherheit & Assistenz, Andere Marken),
  „📈 Messen“ (Live-Grafik, Zielbereich, Batterie, Partikelfilter,
  Motor-Checks, Fahrt-Rekorder), „🚘 Fahrzeug“ (Fahrzeuge & Wartung,
  Service-Anzeige, Historie & Trends, Softwarestände, Codier-Sicherung,
  Nachrüstung), „🛠 Werkzeuge“ (Testlauf, CAN-Monitor, Skripte, Mitschnitt &
  Lernhilfe, Fahrzeug-Datenbank, Fehlerbilder & Referenz, Experten:
  Routine & Stellglied, Flashen, Benutzer). Dazu `Tab::Start` ohne Gruppe.
- `src/bin/gui/start.rs` (`ui_start`): zeigt `fahrzeug_blick()`
  (Kennzahlen-Karten Kilometerstand/Fehler/Letzter Scan/Nächste Wartung,
  Liste „Steuergeräte mit Fehlern“ mit Klick zu Diagnose) und darunter ein
  12-Kacheln-Raster (`kachel()`-Helfer) für: Schnell-Check,
  Fehlerspeicher-PDF, Steuergeräte, Verbindung prüfen, Fehlersuche,
  Live-Werte, Batterietest, Gemisch-Check, Gebrauchtwagen-Check,
  Fahrzeugakte, Testlauf, Fehlerbilder.
- `src/blick.rs` (`Blick`/`blick()`): liefert u. a. `module_mit_fehlern:
  Vec<(usize, String, usize, Stufe)>` — nur Module **mit** Fehlern. Für die
  neue Tabelle (alle Module, auch „Keine Einträge“) fehlt noch ein Feld mit
  allen Modulen des letzten Scans.
- Mehrere Kacheln sind bereits redundant zu Knöpfen auf ihrer Zielseite:
  „📄 Als PDF speichern“ und „🔎 Alle Steuergeräte auslesen“ in
  `ui_fahrzeug_module`/`ui_module` (Diagnose → Steuergeräte) rufen dieselbe
  `start_pdf()` wie die Kachel „Fehlerspeicher-PDF“; „Fahrzeugakte als
  PDF“ in `fahrzeuge.rs:976` ruft dieselbe `akte::to_pdf()` wie die Kachel
  „Fahrzeugakte“; der Gebrauchtwagen-Check hat in `verbindung.rs:598`
  bereits einen eigenen Start-Knopf auf seiner Seite. Einzig
  „Schnell-Check“ (`start_check()`) hat außerhalb von Kopfzeile und Kachel
  noch keinen Einstiegspunkt.
- Akzentfarbe: Dunkelmodus `#3B82F6`, Hellmodus `#2563EB` (aus dem
  Auftrag, in `thema()` zu finden/zu verwenden).

## Ziele

- Linke Seitenleiste mit den sechs Zielen; aktive Seite farblich markiert
  (bestehender Akzent).
- Vereinfachte Kopfzeile: Fahrzeugauswahl, Verbindungsstatus + Betriebsart
  als Text, „Auto-Scan“ als auffälligste Aktion (bestehender Scanpfad mit
  Fortschritt/Fehleranzeige/Sperre).
- Übersicht neu, nach Bildentwurf: drei Kennzahlen-Karten (Letzter Scan,
  Steuergeräte, Fehlerspeicher), darunter drei Aktionsknöpfe
  (Fehlerspeicher öffnen, Service-Anzeige, Bericht öffnen), darunter eine
  Tabelle „Letzter Scan“ mit **allen** Modulen (Adresse, Steuergerät,
  Status) — Klick öffnet das Modul in der vorhandenen Diagnoseansicht.
  Kilometerstand/nächste Wartung bleiben sichtbar oder über einen Link zur
  Fahrzeugseite erreichbar.
- Neue Konfigurationsseite: Verbindung (Adapterwahl, iface/port-Felder,
  🔎 Erkennen, Verbindungstest), Darstellung (Hell/Dunkel, Sprache),
  Verweise auf „Codier-Sicherung“ und „Benutzer“.
- Jede bisher über eine Startkachel erreichbare Funktion bleibt über ihre
  neue Seite erreichbar (siehe Tabelle unten) — nichts wird entfernt, nur
  der Einstieg verschoben.
- Beide Themes, kleineres Fenster, Tastaturerreichbarkeit.

## Nicht-Ziele / Anti-Ziele

- Keine Änderung an Inhalt oder Verhalten der bestehenden Reiter selbst
  (Diagnoselogik, Service-Anzeige, Datenbankverwaltung, Codierung, …) —
  nur Navigation, Kopfzeile und Übersichtsseite ändern sich.
- Keine neue Rechteprüfung; bestehende Sichtbarkeitsregeln (Benutzer nur
  für Verwalter, Flashen nur ab Freischaltstufe, Dpf/Ziel nur bei
  Dieseln) bleiben unverändert erhalten, auch nach dem Umbau der
  Gruppierung.
- Keine Funktion verschwindet — nur ihr bisheriger Kachel-Einstieg.

## Entscheidungen (zur Bestätigung)

1. **„📈 Messen“ faltet in „Diagnose“.** Der Bildentwurf sieht kein
   eigenes Seitenleisten-Ziel für Messen vor; die sechs Messen-Seiten
   (Live-Grafik, Zielbereich, Batterie, Partikelfilter, Motor-Checks,
   Fahrt-Rekorder) werden zusätzliche Unterseiten von „Diagnose“.
2. **„Datenbank“ wird eigenständiges Seitenleisten-Ziel** (vorher
   Unterseite von „Werkzeuge“), ohne eigene Unterseiten.
3. **Konfiguration ist neu** und bündelt, was heute in der Kopfzeile
   steckt (Adapterwahl, iface/port, Erkennen-Knopf, Hell/Dunkel, Sprache)
   plus Verweise auf Codier-Sicherung (in „Fahrzeug & Service“) und
   Benutzer (in „Werkzeuge“).
4. **Kopfzeile verliert „✅ Schnell-Check“ und „📄 Fehler-PDF“** (im
   Bildentwurf nicht vorhanden). Fehler-PDF bleibt über die vorhandenen
   Knöpfe in Diagnose → Steuergeräte erreichbar; Schnell-Check bekommt dort
   einen neuen Knopf, da es sonst keinen Einstieg mehr hätte.
5. **Kacheln-Raster entfällt vollständig** — Ersatz laut Tabelle unten.

## Kachel → neuer Einstiegspunkt

| Kachel (alt) | Neuer Einstiegspunkt |
|---|---|
| ✅ Schnell-Check | neuer Knopf in Diagnose → Steuergeräte |
| 📄 Fehlerspeicher-PDF | vorhandene Knöpfe in Diagnose → Steuergeräte |
| 🔧 Steuergeräte | „Fehlerspeicher öffnen“ (Übersicht) + Diagnose → Steuergeräte |
| 🔌 Verbindung prüfen | Konfiguration → Verbindungstest |
| 🔎 Fehlersuche | Diagnose → Prüfen & Fehlersuche |
| 📈 Live-Werte | Diagnose → Live-Grafik (vormals Messen) |
| 🔋 Batterietest | Diagnose → Batterie (vormals Messen) |
| ⚙ Gemisch-Check | Diagnose → Prüfen & Fehlersuche |
| 🔍 Gebrauchtwagen-Check | Diagnose → Prüfen & Fehlersuche (eigener Start-Knopf vorhanden) |
| 📂 Fahrzeugakte | „Bericht öffnen“ (Übersicht) + Fahrzeug & Service → Fahrzeuge & Wartung |
| ▶ Testlauf | Werkzeuge → Testlauf |
| 🔍 Fehlerbilder | Werkzeuge → Fehlerbilder & Referenz |

## Approach

Nur ein sinnvoller Weg angesichts des bestehenden Codes und egui als
Immediate-Mode-GUI:

- `egui::SidePanel::left` für die sechs Ziele ersetzt die erste
  Reiterzeile der Kopfzeile. Die zweite Zeile (Unterseiten der aktiven
  Gruppe, bestehendes `GROUPS`-Muster) bleibt als schmale Zeile unter der
  vereinfachten Kopfzeile erhalten, für Gruppen mit mehr als einer Seite
  (Diagnose, Fahrzeug & Service, Werkzeuge). Übersicht, Datenbank und
  Konfiguration haben keine Unterseiten.
- Neue `Tab::Konfiguration`-Variante plus neues Modul
  `src/bin/gui/konfiguration.rs`.
- `ui_start` in `start.rs` wird neu geschrieben (Karten + drei Aktionen +
  Tabelle); `kachel()` und das Kacheln-Raster entfallen.
- `src/blick.rs`: neues Feld an `Blick` mit **allen** Modulen des letzten
  Scans (Adresse-Text, Titel, Fehlerzahl, Stufe) für die Tabelle —
  `module_mit_fehlern` bleibt für Rückwärtskompatibilität bestehen oder
  wird aus dem neuen Feld abgeleitet.
- Bestehende Sichtbarkeitsfilter (Dpf/Ziel nur Diesel, Benutzer nur
  Verwalter, Flashen nur ab Freischaltstufe) wandern unverändert mit in
  die neue Unterseiten-Zeile.

## Review Focus

1. Kein Fahrzeug gewählt / noch kein Scan: Übersicht zeigt einen
   sinnvollen Leerzustand statt leerer Tabelle oder Absturz.
2. Kleineres Fenster: Seitenleiste, Karten und Tabelle brechen um statt
   abzuschneiden.
3. Tastaturerreichbarkeit: Seitenleisten-Ziele und Übersichts-Aktionen
   per Tab erreichbar (egui-Standardfokus für `selectable_label`/`button`
   genügt, keine Extra-Arbeit erwartet — wird im Sichttest bestätigt).
4. Diesel-/Verwalter-/Freischaltstufen-Filter bleiben nach dem Umbau der
   Unterseiten-Zeile exakt wie heute (gleiche Bedingungen, nur andere
   Einbettung).
5. Alle zwölf Kacheln-Funktionen bleiben nachweislich erreichbar (Tabelle
   oben) — keine stillschweigend verlorene Funktion.
