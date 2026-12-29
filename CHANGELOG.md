# Änderungen

Alle für Nutzer wichtigen Änderungen. Neueste oben.

## Unveröffentlicht

### Neu
- **Erste Daten für einen Audi** (nur lesen): `daten/community/audi/a6-c7.toml`, am eigenen A6 C7 (Modelljahr 2018)
  geprüft — Kombi 4G8 920 934 R: km und Tage bis bzw. seit Ölservice; Gateway 4G8 907 468 K: Batterie-Bilanz
  und Durchsatz; Heckklappe 4G9 959 107 C: Zähler, Schloss und Verhalten der Tasten am Schlüssel und an der Fahrertür.

## 1.10.2 — 20.12.2026

### Neu
- **Live-Grafik:** mehr Platz für die Kurven; Drehzahl, Temperatur und Spannung zeigen jetzt eigene
  Skalen mit gemeinsamer Zeitachse. Aktuelle Werte stehen farbig über den Kurven und lassen sich dort
  ein- und ausblenden. CSV laden, Fahrtvergleich und Export sind jetzt über ein „Aufzeichnungen“-Menü
  erreichbar.

### Behoben
- **TP-2.0-Messwertblock (Einzel- und Livebetrieb):** ein Wechsel des Steuergeräts oder Messwertblocks
  sowie „Live stoppen“ machen einen laufenden Leseauftrag jetzt sofort ungültig — auch ohne dass
  inzwischen ein neuer Auftrag lief. Eine verspätete Antwort kann dadurch weder Messwerte, Teilenummer
  noch den Live-Kanal eines inzwischen verlassenen Geräts mehr überschreiben.
- **TP-2.0-Livestream:** läuft beim Wechsel zu einem UDS-Steuergerät nicht mehr im Hintergrund weiter.
- **CSV-Aufzeichnung:** endet jetzt beim Wechsel zwischen zwei TP-2.0-Steuergeräten, statt Messwerte des
  neu gewählten Geräts in die Datei des vorigen zu schreiben.

## 1.10.1 — 18.12.2026

### Neu
- **Fehlerspeicherbericht (PDF/CLI):** zeigt jetzt wie die Oberfläche Alternativtexte und
  Fehlerkombinationen aus dem Katalog an, nicht mehr nur die Live-Anzeige.
- **Moderne UDS-Anpassung:** zeigt den Kanalnamen aus der Fahrzeug-Datenbank, in der Oberfläche
  (Vergleich/Zurückschreiben) und in der Kommandozeile (`anpassung-zurueck`).
- **Diagnoseadresse über die Anfrage-CAN-ID:** lässt sich jetzt zusätzlich zur Teilenummer auflösen
  (`Db::diagnoseadresse_zur_can_id`), wie bisher schon bei TP 2.0.
- **Codierungs-Vergleich:** nutzt zusätzlich zu lokalen Label-Dateien die Namen aus der importierten
  Fahrzeug-Datenbank.

### Behoben
- **Fehlerspeicherbericht:** zeigte bei herstellerspezifischen Fehlercodes abweichend von der Oberfläche
  eine Fehlerkombination an, und ein SAE-Code mit Fehlerart-Suffix wurde nicht wie in der Oberfläche auf
  den eigentlichen Code gekürzt — Katalog-Treffer konnten dadurch ausbleiben, wo sie live trafen.
- **Kanalname der Anpassung** konnte nach Import, Ersetzen oder Entfernen einer Quelle veraltet
  angezeigt bleiben, bis sich das gewählte Steuergerät änderte.
- **Codierungs-Vergleich** öffnete die Fahrzeug-Datenbank bei vielen geänderten Bits unnötig oft; jetzt
  höchstens einmal je Vergleich.
- Ein vereinzelt fehlschlagender Test (`audit_review`) ist jetzt zuverlässig isoliert — keine
  Auswirkung auf das Programm selbst.

## 1.10.0 — 15.12.2026

### Neu
- **Benutzer und Stufen:** Mehrere Personen können ECUWerkbank an einem PC nutzen. Beim Start wählt man
  seinen Namen, beim allerersten Start legt man das erste Konto an. Drei Stufen: „Lesen & Werkstatt“
  (alles lesen, Fehler löschen, Service-Anzeige zurückstellen, Stellglieder und Grundeinstellungen aus der
  Datenbank), „Codieren“ (zusätzlich Codieren, Anpassen, Sicherungen zurückschreiben, Steuergeräte-Login,
  Speicher lesen, Service-Rückstellung anlernen, freier Experten-Bereich) und „Flashen“ (Steuergeräte neu
  beschreiben, siehe unten). Ab „Codieren“ braucht ein Konto eine PIN, ebenso jedes Konto, das verwaltet. Wer Konten verwalten darf, ist ein Haken am
  Konto (Werkzeuge → Benutzer); das erste Konto darf es, und einer bleibt immer übrig. Knöpfe, für die die
  Stufe nicht reicht, sind ausgegraut und sagen, welche Stufe sie brauchen.
- **Rückstufung nach Leerlauf:** Nach 15 Minuten ohne Eingabe (einstellbar) gilt nur noch „Lesen &
  Werkstatt“; 🔓 oben rechts und die PIN holen die Stufe zurück. Während eines Schreibvorgangs nie.
- **Eingriffsprotokoll:** Jeder Schreibvorgang am Auto (wer, wann, Steuergerät mit Teilenummer, alt → neu,
  Ergebnis) und jeder gesperrte Versuch steht im Fahrzeugordner (`eingriffe.jsonl`, wird nur ergänzt) und
  erscheint in der Historie, im Reparaturbericht (Eingriffe zwischen Vorher- und Nachher-Scan) und in der
  Fahrzeugakte. Lässt sich das Protokoll nicht schreiben, wird auch nicht ans Auto geschrieben.
- **Sicherheitsnetz:** Schreibende Dienste (UDS, KWP2000, TP 2.0, K-Leitung) gehen nur mit einer Freigabe
  hinaus; ohne kommt „Gesperrt: … nichts gesendet“. Die Flash-Dienste gehen nur mit der Freigabe `Flashen`
  hinaus (den reinen Lesepfad des Uploads darf auch „Speicher lesen“); ohne sie bleiben sie gesperrt. Am
  Demo-Fahrzeug und an virtuellem CAN ist alles erlaubt, auch „Flashen“, und wird nicht protokolliert.
  Virtuelles CAN wird am Namen erkannt (Interface beginnt mit `vcan`); oben rechts steht dann „Simulation“.
- **PIN vergessen:** ein anderer Verwalter setzt sie neu, oder `benutzer.toml` im Datenordner löschen und
  neu einrichten. Ab dem dritten falschen PIN in Folge wartet die Eingabe (5 s, verdoppelt, höchstens 5 Minuten).
  Ändert ein Verwalter die eigene PIN oder Stufe, gilt das sofort; ein gelöschtes Konto wird abgemeldet.
  Ist die Kontendatei nur nicht lesbar (z. B. Rechte), wird nicht „Neu einrichten“ angeboten.
- **Eigene Sprache in der Oberfläche:** Sprachmenü → „➕ Eigene Sprache…“ schreibt die Vorlage zum Übersetzen.
- **Flashen (Roadmap 37):** Mit der Stufe „Flashen“ lässt sich neue Software in ein Steuergerät schreiben —
  aus freien/offenen Dateien (selbst gebaute Firmware als BIN/HEX/S19 mit `.flash.toml`-Beschreibung) und aus
  unverschlüsselten ODX/PDX-Dateien, die der Nutzer selbst besitzt, samt vorherigem Auslesen der vorhandenen
  Software. Jede Datei wird zu einem Flash-Plan; die Oberfläche (Werkzeuge → Flashen) führt durch Datei wählen,
  Plan prüfen (alle Vorprüfungen grün: Stufe/Freigabe, Datei in Ordnung, Steuergerät und Identifikation,
  Spannung ≥ 12,5 V, Sicherung des Steuergeräts im Fahrzeugordner — sonst „Sicherung anlegen“) und Flashen mit PIN, Fortschritt je Block und Vorher/Nachher. Ablauf nach
  ISO 14229 mit Prüfsummen, Abbruch nur zwischen Blöcken und Wiederaufnahme nach Abbruch. Das Freischaltverfahren
  (SA2) stammt nur aus der Datei des Nutzers; verschlüsselte Container werden nie entschlüsselt, Signaturprüfungen
  nie umgangen und keine Hersteller-Dateien mitgeliefert. Kommandozeile: `flash plan` (nur lesen) und `flash`
  nur gegen die Simulation; am echten Auto nur über die Oberfläche. Alles ist an einem simulierten Bootloader
  geprüft; das echte Steuergerät folgt.
- **Prüfsummen:** `pruefsumme pruefen`/`pruefsumme korrigieren --datei <Datei> --profil <Name>` prüft bzw.
  korrigiert die interne Prüfsumme einer lokalen Datei nach einem Profil aus einem Plugin
  (`[[pruefsumme]]` in `plugin.toml`: Adressbereiche, Algorithmus CRC16/CRC32/additiv/XOR, wo die Summe im
  Bild steht) — reine Datei-Mathematik, fasst nie das Fahrzeug an. Es wird kein Profil für eine echte VAG-
  oder Hersteller-Steuergeräte-Familie mitgeliefert, nur der generische Algorithmus-Kern und öffentliche
  Testvektoren.
- **Textkatalog-Zuordnung (ASAM):** Hat ein Steuergerät eine ASAM-Diagnosereferenz (Live-Diagnose oder
  Datenpaket), wird automatisch der passende Eintrag aus einem importierten Textkatalog angezeigt —
  Quelle, Datenstand, Datensatz-ID und lesbare Abschnitte (Software-Info, Datenabdeckung,
  Fahrzeug-Datenbank). Bei mehreren passenden Einträgen erscheint eine Kandidatenliste zur Bestätigung,
  wie bei der Labelzuordnung, erneut geprüft bei Reimport. Betrifft nur Live-Diagnose/Datenpaket; der
  Scan-Report-Import ist unverändert, der Textkatalog bleibt eine reine Referenzquelle.

### Geändert
- **Pakete ohne Terminal-Programm:** .deb, AppImage, Windows- und Mac-ZIP und `install.sh` enthalten nur
  noch die Oberfläche (und das Test-Steuergerät, wo es bisher dabei war). Das Terminal-Programm
  `ecu-werkbank` bleibt ein Entwicklungs- und Testwerkzeug ohne Konten: am echten Auto nur „Lesen &
  Werkstatt“, an der Simulation alles (auch „Flashen“). Wer ein Windows- oder Mac-ZIP über die eingebaute
  Aktualisierung erneuert, kann `ecu-werkbank.exe` bzw. `ecu-werkbank` im Programmordner löschen; das .deb
  entfernt es selbst.

### Behoben
- **Codierung: Steuergeräte-Liste übernimmt das Gerät.** Die Liste links zeigt jetzt die Steuergeräte des
  Autos: aus der neuesten Codier-Sicherung, dazu in dieser Sitzung gefundene TP-2.0- und UDS-Geräte. Ein Klick
  übernimmt Adresse bzw. CAN-IDs, Namen und die Codierung aus der Sicherung. Bisher standen dort nur Einträge
  aus eigenen Labels, und ein Klick wählte nur die Labels; auf der Codierseite kam nichts an. Die Knöpfe
  „Codierung“ der Fahrzeug- und Fehlerseite laden die Sicherung jetzt genauso. Ein Fahrzeugwechsel leert
  die Auswahl.
- **Codierung: Klartexte aus der Fahrzeug-Datenbank.** UDS-Geräte, die nur mit CAN-ID bekannt sind (Golf 6:
  Kombi, Klima, Radio), bekamen keine Namen, weil die Diagnoseadresse nur über Label-Dateien gesucht wurde.
  TP-2.0-Geräte ohne gelesene Verbauliste (Einparkhilfe 1D → 10, Anhänger 43 → 69) wurden unter der
  Kanaladresse gesucht. Jetzt gilt die Adresse, an der die Teilenummer in der Datenbank steht. Bei zwei
  Adressen (Kombi/Wegfahrsperre) entscheidet der Gerätename, sonst wird nicht geraten.
- **TP 2.0: Klartexte aus der Datenbank überall.** Messwerte, Live-Grafik, Anpassung, Sollwerte,
  Fehlertexte im Bericht, Identifikation und Codierung im Terminal suchten bei TP-2.0-Geräten unter der
  Kanaladresse. Ohne gelesene Verbauliste fehlten so die Namen bei allen Geräten, deren Kanal nicht die
  Diagnoseadresse ist: am Golf 6 Servolenkung (09 → 44), Einparkhilfe, alle vier Türen (22 → 42 …),
  Lenksäule und Anhänger, am Polo Klima (2C → 08), Radio (52 → 56) und Telefon (5A → 77). Jetzt gilt
  dort die Adresse, an der die Teilenummer in der Datenbank eindeutig steht. Eine gelesene Verbauliste geht
  weiter vor. `decode-coding` findet die Adresse von UDS-Geräten ebenso über die Teilenummer.

## 1.9.1 — 11.12.2026

### Behoben
- **Wertetexte nur vom richtigen Steuergerät:** Hatten zwei Steuergeräte dieselbe DID ohne Umrechnung,
  aber verschiedene Wertetexte, konnte bei einem Gerät der Text des anderen erscheinen. Ein Text wird
  nur angezeigt, wenn der Eintrag zu diesem Gerät gehört oder alle Geräte dieselben Texte haben;
  sonst bleibt es bei der Zahl. `rdid` und die Umgebungsdaten im Bericht nehmen dafür (und für die
  Umrechnung) den Eintrag des abgefragten Geräts.
- **ODX: Umrechnung nur für ein ganzes Feld:** Liefert eine Kennung mehrere Felder, ein Feld aus
  Teil-Bytes oder eines, das nicht direkt nach der Kennung beginnt, wurden Texttabelle bzw. Umrechnung des ersten Feldes auf die ganze Antwort angewendet.
  Solche Kennungen werden jetzt als Rohwert übernommen, mit Hinweis.
- **ODX: Teilenummer, Adresse und Anfrage-ID nachtragen:** ODX nennt sie nicht. Codierbits zeigt
  die Diagnose erst mit Teilenummer und Adresse, die Wertetexte des Geräts erst mit der CAN-Anfrage-ID.
  Der Import sagt das jetzt je Steuergerät.
- **ODX: nicht übernommene Codierfelder** werden mit Namen und Grund genannt (auch ohne Byteposition,
  breiter als ein Byte oder versetzt), Texttabellen mit leerem Bereich erzeugen keinen falschen Text.
- **Wertetexte:** Ein Rohwert außerhalb des Bereichs der Datenbank wird beim Import abgelehnt statt
  gekappt; negative Werte aus einer von Hand geänderten Datenbank werden übersprungen.
- **Import-Vorschau:** Lässt sich der Datenbestand vor dem Übernehmen nicht prüfen (z. B. gesperrt),
  wird dieser Fehler gemeldet statt „Datenbank hat sich geändert“.
- **Oberfläche:** Alle Arbeits-Threads haben 8 MB Stack (bisher 2 MB), wie die Programme selbst.

## 1.9.0 — 11.12.2026

### Neu
- **Import-Vorschau mit Vergleich je Steuergerät:** Die Vorschau vor dem Übernehmen zeigt jetzt je
  Steuergerät (Teilenummer mit Index und Diagnoseadresse), welche Namen von Messwertfeldern,
  Anpassungskanälen und Codierbits neu sind, sich ändern oder wegfallen. „Paket“ nennt die Änderung
  gegenüber der Quelle, die der Import ersetzen würde, „sichtbar“ das, was danach tatsächlich
  angezeigt wird (eigene Labels, bevorzugte und neueste Quelle, Rohlabels). Bei mehreren Dateien
  wird jede mit dem Stand nach den Dateien davor verglichen. Hat sich die Datenbank seit der
  Vorschau geändert, wird nichts übernommen und die Vorschau neu erstellt. Im Terminal:
  `db import --vorschau --datei …` (nichts wird übernommen).
- **Labelauftrag für den Konverter:** Historie → „📚 Datenabdeckung“ → „📤 Labelauftrag exportieren …“
  bzw. `datenabdeckung --labelauftrag <datei> [--adresse 19 …]` speichert eine kleine TOML-Datei
  mit den eindeutig identifizierten Steuergeräten des Scans, denen Namen fehlen. Sie enthält nur
  Hersteller, Teilenummer, Diagnoseadresse, einen relativen Katalogpfad und die fehlenden
  Kategorien — keine Fahrgestellnummer, kein Kennzeichen, keine Notizen. Geräte mit nur
  angenommener TP-2.0-Adresse oder mehrdeutiger Zuordnung werden mit Grund übersprungen. Das
  Datenpaket, das der Konverter daraus schreibt, kommt über die normale Import-Vorschau.
- **Wertetexte für Messwerte (DIDs):** Ein Datenpaket kann zu einer DID Texte je Rohwert
  mitbringen (`texte = [{ wert = 0, text = "aus" }, …]`). Passt der gelesene Rohwert, steht der
  Text statt der Zahl da (Kennung lesen, Bericht). Export und Datenbank-Editor behalten die Texte.
  Die Datenbank wird beim Start ergänzt (Schema 11, vorher wird eine Sicherung angelegt).
- **ODX/PDX-Import erweitert:** Texttabellen (`TEXTTABLE`) werden Wertetexte, auch kleine
  Bereiche; abschnittsweise Umrechnungen mit überall gleichen Koeffizienten werden linear
  übernommen. Codierbits kommen aus dem Schreibdienst unter Kennung 0x0600 (sonst aus dem
  einzigen Schreibdienst mit Bitfeldern): 1-Bit-Felder als Bit, 8-Bit-Felder als ganzes Byte,
  auch in Strukturen. Was sich nicht abbilden lässt, nennt der Import einzeln, statt es still
  als Rohwert zu übernehmen.

### Behoben
- **Windows:** Die Programme haben jetzt 8 MB Stack wie unter Linux; die Kommandozeile konnte
  sonst bei `db import` mit einem Stack-Überlauf abbrechen.
- **Live-Grafik und Armaturen mit Messwertblöcken (TP 2.0):** Nach einer Pause, etwa bei verdecktem Fenster oder
  während einer anderen Aufgabe am Adapter, konnte das Steuergerät den offen gehaltenen Kanal geschlossen haben;
  die Zeile zeigte dann für einen Takt ⚠. Jetzt wird in diesem Fall im selben Takt einmal ein frischer Kanal
  geöffnet. Lehnt das Steuergerät einen Block ab, bleibt der Kanal offen und wird nicht neu aufgebaut. Schließt
  das Steuergerät einen Kanal, meldet das Keep-Alive das sofort statt nach einer Zeitüberschreitung.

### Geändert
- **Neutrale Bezeichnungen:** Texte, Handbuch und Hilfe nennen keine fremden Diagnoseprogramme mehr
  beim Namen, sondern sprechen von Auto-Scan-Protokollen, Labeldateien und Werkstattgeräten. Die
  Quelle der eingelesenen Protokolle heißt jetzt „Auto-Scan-Protokolle“; eine bestehende Datenbank
  wird beim nächsten Öffnen angepasst, auch eine ältere Sicherung beim Umzug einer Quelle. Der Befehl
  heißt nur noch `autoscan-import` (der alte Zweitname entfällt).

## 1.8.0 — 10.12.2026

### Behoben
- **Datensicherung einspielen: alles oder nichts.** Vor dem Einspielen wird die ganze Sicherung
  geprüft (Archiv, Datenbank-Kopie vollständig, Zielkonflikte wie ein Ordner an der Stelle einer
  Datei). Scheitert danach ein Schritt, werden Datenbank und geschriebene Dateien auf den Stand
  vorher zurückgesetzt; ein neuer Versuch beginnt wieder dort. Bisher waren frühere Schritte schon
  wirksam. Reine Datenbank-Sicherungen (nur Datenbank-Kopie und LIESMICH) lassen sich jetzt ansehen
  und einspielen, statt als fremdes ZIP abgelehnt zu werden.
- **Gleichnamige Quellen verschiedener Art:** Ein Textkatalog und ein Datenpaket mit demselben
  Namen ersetzten sich gegenseitig. Ersetzt wird jetzt nur bei gleicher Art, gleichem Namen und
  gleicher Importart, und die Quelle behält ihre Nummer. Vorhandene Datenbanken werden beim Start
  ergänzt (Schema 9), die Vorschau nennt nur noch die wirklich ersetzte Quelle.
- **Auto-Scan-Protokolle:** Fehlertexte gelten nur noch für das Steuergerät, bei dem sie
  standen (Teilenummer mit Index und Adresse), statt als eigene Texte für alle Autos; derselbe Code
  zweier Steuergeräte behält je seinen Text. Eigene Fehlertexte gehen weiter vor. Die Labeldatei
  („Labeldatei:“/„Labels:“) geht nicht mehr verloren: sie steht im Scan und dient als Beleg für die
  Rohlabels. Früher übernommene Texte bleiben in den eigenen Texten, weil sich ihre Herkunft
  nicht sicher erkennen lässt.
- **Rohlabels strenger:** Ein Beleg ohne Diagnoseadresse wählt keine Variante mehr; eine Datei
  ohne Index trifft eine Teilenummer mit Index nur als Familienmuster (`x`) oder über eine
  zutreffende bedingte Weiterleitung; gleichnamige Dateien werden je in ihrem Ordner bis zum Ziel
  aufgelöst und erst dann verglichen.
- **Anonymisierte Aufnahme:** Der Kommentar „Quelle“ nennt keine Dateinamen mehr (oft mit Name oder
  Kennzeichen), sondern „Aufnahme 1, 2 …“.
- **UDS:** Eine verspätete Ablehnung einer früheren Anfrage beendet die aktuelle nicht mehr mit
  einem falschen Fehler; sie wird wie andere fremde Antworten (begrenzt) übersprungen.
- **Windows-Update gestuft:** Die neue Version wird erst vollständig neben die alte gelegt, dann
  Datei für Datei getauscht; ein Protokoll im Programmordner hält den Stand fest. Scheitert ein
  Tausch, wird sofort zurückgetauscht; bricht das Update ab (Absturz, Stromausfall), stellt der
  nächste Start die vorige Version wieder her und meldet das. Das Aufräumen beim Start entfernt nur
  noch, was ein Update nachweislich hinterlassen hat.
- **Große Textkataloge:** Die Labelzuordnung durchsuchte je Steuergerät den ganzen Katalog (bei
  400 000 Zeilen rund 64 ms je Zuordnung, 235 ms für den ersten Aufbau); ein eigener Index für
  Labelzeilen (Schema 10) senkt das auf unter 1 ms bzw. rund 40 ms. Beim Ablegen einer Datei wird
  im Oberflächen-Thread nur noch die Endung geprüft; die vollständige Typprüfung läuft im
  Hintergrund, und übernommen wird genau der geprüfte Inhalt.
- **Mac-Build:** baut genau das Release-Tag, prüft Version, Dateiname und Prüfsumme vor dem
  Anhängen und danach das heruntergeladene Paket; ein manueller Build ohne Release bleibt bei der
  gewählten Revision. Der Windows-Querbau wartet auf eine vollständige Paketliste (eine
  vorübergehende Spiegelstörung ließ ihn scheitern).

### Neu
- **Labelzuordnung in der Datenbank-Ansicht:** „🔎 Teilenummer“ mit Adresse (und optional
  Motorkennung) zeigt die verwendete Labeldatei mit Quelle und Weg oder den Grund, warum keine
  bzw. keine eindeutige, dazu die Kandidaten aus dem Katalog. Ein Kandidat lässt sich ausdrücklich
  für Teilenummer (mit Index), Adresse und Motorkennung bestätigen; die Wahl wird lokal gespeichert
  (Pfad und Fingerabdruck des Inhalts) und bei jeder Zuordnung neu geprüft — ersetzte oder entfernte
  Dateien ergeben „bitte neu bestätigen“ statt geratener Namen. Eigene Labels und Datenpakete gehen
  weiter vor.
- **Umzug: einzelne Diagnosequellen aus einer Sicherung.** Der Sicherungsbrowser zeigt je Quelle
  der Datenbank-Kopie neu/gleich/Konflikt und „nur lokal“; übernommen wird nur die gewählte, mit
  Herkunft, Lizenz und „nur lokal“ (Weitergaberegeln bleiben). Konflikte nur mit „ersetzen“ (Nummer
  bleibt). Auch ältere Sicherungen. Kommandozeile: `datensicherung-zurueck <ZIP> --quelle <Nr>`.
- **Datenabdeckung je Fahrzeug:** Historie → „📚 Datenabdeckung“ bzw. `datenabdeckung` zeigt für die
  Steuergeräte des gespeicherten Scans Messwertfelder, UDS-Messwerte, Anpassungskanäle und
  Codierbeschreibungen mit Quelle und Status; unbekannte Identität (keine Teilenummer/Adresse) und
  mehrdeutige Zuordnungen werden benannt. Die Scan-Abdeckung (geantwortet/offen) bleibt ein eigener
  Befund.
- **Rohlabels als Beschriftung:** Die Labelzeilen eines übernommenen Textkatalogs beschriften
  jetzt Messwertfelder (Blockanzeige, Scope), Anpassungskanäle und Codier-Bits, wenn die Datei
  eindeutig zum Steuergerät gehört. Zuerst gilt die Datei, die ein Diagnosebericht für genau diese
  Teilenummer und Adresse nennt (vollständiger Pfad vor bloßem Dateinamen), sonst der Dateiname
  (`x` = eine Ziffer, `-09` = Diagnoseadresse 09, Motorkennung nur, wenn das Steuergerät sie
  gemeldet hat). Weiterleitungen werden nur mit verstandener Bedingung befolgt. Varianten (V1–V4,
  unbekannte Zusätze), gleichnamige Dateien mit verschiedenem Inhalt, fehlende Ziele und
  Kreisverweise ergeben keine Namen, nur einen Hinweis je Steuergerät. Rohlabels füllen nur Lücken:
  eigene Texte, eigene Labels und Datenpakete gehen vor. Werte, Umrechnung, Codierlogik und
  Schreibfreigaben bleiben unverändert; die abgeleiteten Namen werden nicht gespeichert und
  erscheinen weder im Export noch in der Schnittstelle.

## 1.7.0 — 10.12.2026

### Behoben
- **TP-2.0-Fehler: Text zur VAG-Nummer vor dem P-Code-Text:** Zu einer VAG-Nummer (z. B. 16395) gilt zuerst
  ihr eigener Text („Reihe 2, Nockenwellensteuerung – Störung“); nur ohne ihn der Text des
  zugehörigen P-Codes (P0011). Gilt in Scan, Bericht, TP-2.0-Seite und CLI.
- **Fehlertexte eines bestimmten Steuergeräts galten für alle Autos:** Aus eigenen Scans stammende
  Kurztexte („P0304 Zylinder 4“) verdrängten die vollständigen allgemeinen Texte („Zylinder 4:
  Verbrennungsaussetzer erkannt“). Sie gelten jetzt nur noch als Rückfall; im Scan und Bericht
  kommt der Text des Steuergeräts bei herstellerspezifischen Codes zum Zug, wenn die Teilenummer passt.
- **UDS-Fehlernummern aus Auto-Scan-Protokollen:** Beim Einlesen eines Auto-Scan-Protokolls wird zu
  „6443 – Spannungsversorgung Klemme 30 / P1602 … Spannung zu klein“ auch die Nummer 6443 mit
  Fehlerart als eigener Text übernommen; der Polo-6R-Motor zeigt sie damit im Klartext.
- **Codierung lesen/aufschlüsseln (CLI):** Bit-Namen der Fahrzeug-Datenbank jetzt auch bei
  UDS-Steuergeräten (Teilenummer über F187 bzw. aus dem gespeicherten Software-Stand).
- **Polo 6R Motor (Simos 11.1, 0x7E0) zeigte „P0019 Kurbelwelle/Nockenwelle Bank 2“:** Das
  Steuergerät meldet VAG-Fehlernummern, nennt das Format aber nicht. 0x00192B ist die Nummer
  6443 (Spannungsversorgung Klemme 30), wie im Werkstatt-Diagnosegerät. Auf den OBD-Adressen
  gilt ein Gerät ohne Formatangabe jetzt als VAG-Nummer, wenn seine Teilenummer (F187) eine
  VW-Teilenummer ist; kleine Nummern bekommen keine irreführende SAE-Form daneben.
- **Große Dateien importieren, ohne dass das Fenster stehen bleibt:** Vorschau und Übernahme
  (Werkzeuge → Fahrzeug-Datenbank → Datei importieren) laufen in einem eigenen Ablauf mit eigener
  Verbindung zur Datenbank; die Seite zeigt den Arbeitsstand („Datei 1 von 2 …: Inhalt prüfen“).
  Bisher sperrte die Vorschau die gemeinsame Verbindung, und die Oberfläche wartete die ganze Zeit
  (gemessen mit einem Katalog in der Größe von ~400 000 Einträgen: über 4 s ohne neues Bild, jetzt
  höchstens wenige Millisekunden). Übernommen werden genau die Bytes, deren Fingerabdruck geprüft
  wurde; eine danach geänderte Datei wird weiter abgelehnt, jede Quelle ganz oder gar nicht ersetzt.
- **Namen von Kanälen, Codier-Bits und Messwertfeldern nur beim richtigen Steuergerät:**
  automatisch nur bei genau gleicher Teilenummer (mit Index) und passender Diagnoseadresse.
  TP-2.0-Kanäle werden dafür auf die Diagnoseadresse umgesetzt (belegt: Gateway 1F → 19,
  Bordnetz 20 → 09; gelesene Verbauliste geht vor). Bisher bekam z. B. dieselbe Teilenummer an
  Adresse 46 die Namen von Adresse 09. Ähnliche Treffer (anderer Index, andere Adresse) zeigt
  `db teil` bzw. „🔎 Teilenummer“ (jetzt mit Adressfeld) als Hinweis; gleiche Teilenummer an
  zwei Adressen erscheint getrennt. Fehlertexte, Sollwerte, Service usw. bleiben wie bisher.
- **Mehrere Quellen mit verschiedenen Namen für dasselbe Feld:** Je Feld, Kanal und Byte/Bit gilt
  eine feste Reihenfolge — eigene Texte, „Eigene Labels“, die bevorzugte Quelle (☆ in der
  Quellenliste bzw. `db bevorzugt "Name"`), sonst die zuletzt übernommene. Bisher gewann bei
  Messwertfeldern die älteste Quelle. Abweichende Namen bleiben am Feld sichtbar (⚠ mit Quelle
  und Labeldatei); gleichlautende zählen als einer.
- **Codier-Helfer:** Ein eigenes Label für ein einzelnes Bit blendete alle übrigen Bit-Namen aus
  der Datenbank aus. Jetzt werden fehlende Namen je Byte/Bit ergänzt (eigene gehen vor); die
  Abhängigkeiten prüft weiter das eigene Label.
- **Gerätewechsel an derselben Adresse:** Nach neuem TP-2.0-Suchlauf oder Fahrzeugwechsel
  blieben Kanal- und Feldnamen des vorigen Steuergeräts stehen, ebenso späte Antworten
  laufender Abfragen. Die Namen hängen jetzt an Adresse und Teilenummer.
- **Live-Grafik:** Automatisch benannte Kurven fallen nach Entfernen der Quelle auf „Feld n ~Art“
  zurück; Kurven aus gespeicherten Ansichten behalten ihren Namen.
- **Aufnahmen anonymisieren alle Fahrgestellnummern:** Enthielt eine Aufnahme mehrere (z. B. Paket
  plus Simulationslauf), blieb bisher eine echte stehen. Betroffen war die eingebaute
  Polo-Simulation (`-t polo6r`) in 1.6.0; dort ist die Nummer jetzt ersetzt.
- **Nachgespielte Pakete anderer Marken bleiben bei ihrer Marke:** Die anonyme Fahrgestellnummer
  behält Hersteller, Typ und Modelljahr (Stellen 1–10, z. B. `WF0…` für Ford); ersetzt werden nur
  Werk und Seriennummer. Bisher wurde jede Aufnahme zu einem VW,
  und ein Ford-Paket lief ohne Auto mit TP 2.0 und VW-Codierung nach.
- **Hilfe zu `--transport`:** `polo6r` fehlt nicht mehr; `socketcan` meint unter Windows/macOS den
  USB-CAN-Adapter.

### Neu
- **Importvorschau** zeigt zu jedem Steuergerät die Teilenummer (gleichnamige bleiben unterscheidbar).
- **Neues Erscheinungsbild:** ruhigere Flächen, eine Akzentfarbe, runde Ecken, mehr Luft —
  dunkel wie hell. Die Startseite zeigt Karten mit Symbol, Titel und Unterzeile.
- **Fahrzeugname aus der Fahrgestellnummer:** Ohne Kennzeichen und Bezeichnung heißt ein Fahrzeug
  jetzt z. B. „VW Polo (6R) · 2013 · …000000“ statt der ganzen Nummer (Modelljahr aus Stelle 10,
  bei VW das Modell aus Stelle 7–8).
- **TP 2.0:** Vor der Suche stehen die TP-2.0-Steuergeräte aus dem letzten Scan zum Anklicken da.
- **Steuergeräte-Liste:** Teilenummer gruppiert (03E 906 019 B); bei Geräten an der K-Leitung die
  echte Teilenummer statt des Systemnamens („ESP8.2i front“). Gespeicherte Fehler haben dieselbe
  Farbe wie auf der Startseite.
- **„CAN-Adapter“** statt „SocketCAN“ auch in der Auswahl und in Berichten unter Linux.
- **OBD-Wert 01** (Status seit Löschen) im Klartext statt „?“: MIL, Anzahl Fehler, Readiness.

## 1.6.0 — 08.12.2026

### Neu
- **14 weitere genormte OBD-Werte** mit Formel statt „?“: Katalysatortemperatur, Lambda-Sollwert,
  Lambdasonden-Spannung, absolute Last, Drosselklappe B/C und Sollwert, Fahrpedal E/F, AGR und
  Tankentlüftung, Gemischkorrektur Bank 2 und der zweiten Lambdasonde. Zustände im Klartext
  (Diagnose-Paket, Mitschnitt): Kraftstoffsystem (Regelkreis offen/geschlossen), vorhandene
  Lambdasonden, OBD-Norm (z. B. EOBD), Abgas-Tests der laufenden Fahrt.
- **Motorkennbuchstabe** (z. B. „CGPA“) aus dem Motorsteuergerät (UDS-Kennung 0xF1AD): steht im
  Scan bei der Kennung, wird ins Fahrzeug übernommen (Fahrzeuge & Wartung → „Motor“) und steht
  in der Fahrzeugakte. Am Polo 6R gelesen.
- **Diagnose-Paket:** Kennungen mit bekannter Bedeutung bekommen ihren Namen dazu — die
  Identifikation (0xF1xx) und die OBD-Werte, die UDS-Motoren unter 0xF4xx liefern (0xF40C =
  Drehzahl …; am Polo 6R mit den OBD-Antworten verglichen).
- **Polo-6R-Simulation** (`-t polo6r`) um das Paket vom 06.12. ergänzt: alle lesbaren Kennungen von
  Motor und Wegfahrsperre, OBD-Werte im Leerlauf, Motorkennbuchstabe.
- **Anonyme Aufnahmen** schwärzen zusätzlich die Kennungen 0x02E0–0x02EF (Bedeutung unbekannt,
  u. a. bei der Wegfahrsperre).
- **Meldungen** sagen „CAN-Adapter“ statt „SocketCAN“ (unter Windows/macOS heißt der Zugang USB-CAN);
  Berichte nennen die Verbindung dort „USB-CAN (candleLight) (can0)“.
- **Handbuch** auf dem Stand: Windows und macOS mit USB-CAN, fertige Pakete und Updates unter
  „Installieren“; Version und Stand kommen beim Bauen aus Cargo.toml bzw. dem Datum.
- **Identifikations-Kennungen** (Teilenummer, Software-Version, FAZIT …) jetzt auch auf Englisch.
- **Tests** arbeiten nie mehr im echten Datenordner (einige öffneten die Fahrzeug-Datenbank des
  Nutzers), und ein abgestürzter Test reißt keine anderen mehr mit.
- **Kurzer Polo-Auftrag** [beispiele/auftrag-polo-kurz.toml](beispiele/auftrag-polo-kurz.toml): holt
  nach, was im abgebrochenen Paket vom 06.12. fehlt (Kombi, Airbag, Lenkwinkel, TP-2.0-Geräte),
  und lässt das Werkstattgerät die Nockenwellen-Lage zeigen — Grundlage für die
  Steuerketten-Prüfung an UDS-Motoren.

## 1.5.1 — 08.12.2026

### Sicherheit
- Bibliothek `serde_json` auf 1.0.157 aktualisiert (RUSTSEC-2026-0649, -0650, -0659): manipulierte JSON-Daten,
  etwa in einer Update-Antwort oder einer eingelesenen Datei, konnten das Programm zum Absturz bringen.
  Außerdem `rustix` auf 1.1.6 (RUSTSEC-2026-0486).

## 1.5.0 — 08.12.2026

### Neu
- **Voller CAN-Zugang unter Windows und macOS:** CAN-Adapter mit candleLight-/gs_usb-Firmware (candleLight,
  CANable 2.0 mit candleLight-Firmware, DSD TECH SH-C30A/C31A …) werden direkt über USB angesprochen (macOS ohne
  Treiber; Windows meist ebenso, sonst einmal WinUSB mit Zadig zuweisen). Damit gehen dort TP 2.0, KWP2000, CAN-Monitor, Mitschnitt und Diagnose-Paket wie unter
  Linux. Oben „USB-CAN (candleLight)“, Interface `can0` (Bitrate `can0@250000`, Standard 500 kbit/s).

## 1.4.0 — 07.12.2026

### Neu
- **Programm-Updates von GitHub:** Die GUI sieht beim Start höchstens einmal am Tag nach einer neuen
  Version (abschaltbar, ohne Internet still) und zeigt dann oben „⬇ Jetzt aktualisieren“. Die passende
  Datei (AppImage, .deb, Windows-, Mac-ZIP) wird gegen `SHA256SUMS.txt` geprüft und erst dann eingespielt;
  danach „🔄 Jetzt neu starten“. Im Terminal: `ecu-werkbank update [--installieren]`. Der Mac-Build trägt
  seine Prüfsumme jetzt selbst in `SHA256SUMS.txt` des Releases ein.

### Sicherheit
- **Kein TP 2.0 bei anderen Marken:** Scan und Diagnose-Paket senden die VW-Kanalaufbauten (CAN-IDs 0x200 ff.)
  nicht mehr, wenn die Fahrgestellnummer eine andere Marke zeigt — auf einem fremden Bus können das echte
  Botschaften anderer Steuergeräte sein. Das Paket sucht dann wie „Andere Marken“ (erst zuhören, nur freie IDs);
  Beispielauftrag `beispiele/auftrag-ford.toml`.

### Behoben (Polo 6R, 05.12.2026)
- Frühere Reparaturen und „zuletzt gesehene Codes“ suchten bei UDS-Fehlern nach dem Text der Fehlerart statt nach
  dem Code.
- **Gateway-Verbauliste bei älteren Gateways** (Polo 6R, 6N0 909 901): statt „liefert keine Verbauliste“ wie das
  Werkstattgerät über die Kennung `22 04 A1` gelesen — dieselben 11 Steuergeräte wie im Scan.
- **Kein falscher Fehler mehr bei UDS-Steuergeräten**, die Einträge mit Status 0x11 melden (Polo-Wegfahrsperre
  „9456433“): gezählt wird wie beim Werkstattgerät nur, was die Statusmaske 0xAE trifft.
- TP 2.0: Beim Schließen eines Kanals wird auf die Bestätigung gewartet — der nächste Kanal (Polo: Bordnetz direkt
  nach dem Gateway) wurde sonst abgelehnt.
- Lenkwinkelsensor (UDS 0x751, „LENKW.SENSOR“) im Scan mit Namen statt leer.
- Mitschnitt (`record`, Diagnose-Paket) endet, wenn der Adapter abgezogen wird, statt bis zum Ende weiterzulaufen.
- Diagnose-Paket: K-Leitungs-Steuergeräte hinter dem Gateway (Polo: ABS, Lenkhilfe) werden gelesen; Kennungen, bei
  denen ein Steuergerät „besetzt“ meldet, am Ende erneut gefragt.

### Neu
- **Service-Anzeige für Polo 6R und Golf 6 ohne Anlernen** (nur lesen): mitgelieferte Daten
  `daten/community/vw/kombi-service.toml` aus eigenen Mitschnitten, jeder Wert gegen die Anzeige am Auto geprüft —
  Polo-Kombi 6R0 920 860 J: km und Tage bis bzw. seit Service; Golf-Kombi 5K0 920 860 F: km und Tage seit Service.
  Die Kombi-Teilenummer kommt jetzt auch aus dem letzten Scan, nicht nur aus gespeicherten Softwareständen.
- **Golf-6-Simulation näher am echten Auto:** gegen die eigenen Golf-Mitschnitte geprüft (vorher 26, jetzt 63 von 80
  Antworten gleich) — Hardware-Kennung `1A 91`, echte Codierungen von Kombi, ABS und Bordnetz samt Länge (`0601`),
  Teilsysteme des Bordnetzes (Wischer, Regen-/Lichtsensor), Service-Werte und Software-Kennungen des Kombis, mit
  Leerzeichen aufgefüllte Texte wie am Steuergerät. Behoben: Die Simulation antwortete auf jede `1A`-Option mit
  `5A 9B`.
- **Virtuelles Auto aus einem Mitschnitt (Aufnahme-Fahrzeug):** `-t aufnahme:<Datei>` antwortet wie das
  aufgenommene Auto — aus `mitschnitt.log`, Ordner oder ZIP eines Diagnose-Pakets oder einer Aufnahme-Datei
  (mehrere mit Komma). UDS je Sitzung, TP 2.0 je Adresse; Messwerte reihum wie bei der Aufnahme; nie gestellte
  Anfragen bekommen die häufigste Ablehnung des Geräts und werden am Ende als Lücke gemeldet. `aufnahme <Dateien>
  [--out …] [--anonym]` zeigt bzw. speichert die Tabelle (anonym: ohne Fahrgestellnummer, Wegfahrsperren-Kennung,
  Seriennummern). Die Simulation ersetzt die Fahrgestellnummer immer, damit nichts im Verlauf des echten Autos
  landet. GUI: Simulation → „Aufnahme laden…“. K-Leitungs-Geräte im Tunnel des Gateways (Polo: ABS mit KWP2000,
  Lenkhilfe mit KW1281) spielen ihr Gespräch der Reihe nach ab; KW1281-Blockzähler dürfen anders laufen.
- **Herstellernummern bei UDS-Fehlern zusätzlich in SAE-Form**, wie im Werkstattgerät: „9456433 (B104B 31)“ —
  in Bericht, GUI und `dtc`.
- **Simulation „Polo 6R“** (`-t polo6r`, GUI-Auswahl): eingebaute, anonymisierte Aufnahme des echten Polo 6R
  vom 05.12.2026 — TP-2.0-Gateway mit Verbauliste über `22 04 A1`, UDS-Motor mit P0019, Kombi mit Wegstrecke.
- **Diagnose-Paket:** am Auto ohne Internet alles für die spätere Auswertung einsammeln — nur lesen:
  Scan (Text/TOML/PDF), Verbauliste, OBD, Softwarestände, Codierung, der ganze CAN-Verkehr als Mitschnitt
  und ein Protokoll mit Uhrzeit und Fehlern je Schritt; als Ordner und ZIP. `--gruendlich` liest je
  Steuergerät alle Kennungen (UDS, Standard- und erweiterte Sitzung) und alle Messwertblöcke (TP 2.0).
  Eine **Auftragsdatei** bringt gezielte Abfragen und Anweisungen („jetzt mit dem Werkstattgerät …“) mit;
  schreibende Dienste werden vorher abgelehnt. Terminal `paket`, GUI Werkzeuge → Testlauf →
  „📦 Diagnose-Paket für später“, Beispiel `beispiele/auftrag.toml`.
- **Scan-Abdeckung:** Bericht, PDF und Historie zeigen je Steuergerät „gelesen“, „Fehlerspeicher nicht lesbar“
  oder „keine Antwort“ (bekanntes Steuergerät aus dem Profil). `report --nachholen` bzw. Historie →
  „🔁 Offene erneut prüfen“ fragt nur die offenen Geräte erneut ab und ergänzt den gespeicherten Scan (mit neuem
  PDF) — nur am selben Auto, die Fahrgestellnummer wird vorher geprüft.
- Simulation: `--demo-muster "aus=0x03"` lässt ein Steuergerät gar nicht antworten.
- **Reparaturfall über mehrere Sitzungen:** Vorher-Stand, Arbeiten, Löschen und Probefahrten bleiben im
  Fahrzeugordner gespeichert und gehen nach einem Neustart weiter; der Reparaturbericht zeigt den Ablauf.
  Löschen und Nachprüfung prüfen weiter jedes Mal die Fahrgestellnummer. Terminal `reparaturfall`
  (beginnen, arbeiten, loeschen, probefahrt, abbrechen); `reparaturbericht` nimmt den Vorher-Stand des offenen
  Falls statt des letzten Scans.
- **Anonym teilen:** Scan, Protokoll oder CSV als Text für Forum oder Support — ohne laufende Nummer der
  Fahrgestellnummer, Kennzeichen, Notizen, Seriennummern/Wegfahrsperren-Nummern, Werkstattdaten, E-Mail-Adressen
  und Benutzernamen in Pfaden. Mit Vorschau, was ersetzt wird. GUI Historie → „🕶 Anonym teilen …“,
  Terminal `anonym [Datei] [--vorschau] [--out …]`.
- **Sicherung ansehen:** vor dem Einspielen zeigen, was im Archiv steckt (je Fahrzeug neu / gleich / anders,
  eigene Texte, Labels, Datenquellen). Einzelne Fahrzeuge gezielt einspielen oder lesbar in einen eigenen Ordner
  legen — GUI „🔍 Sicherung ansehen …“, Terminal `datensicherung-inhalt` und
  `datensicherung-zurueck --fahrzeug … [--ordner …]`.
- **Ereignismarker bei Probefahrten:** 📍 Ruckeln, Warnlampe, Lastwechsel oder eigener Text während der Messung,
  auch über Knöpfe auf der Handy-Anzeige und im Terminal (Enter bei `obd-live`/`kwp-block` mit `--csv`);
  Grenzwert-Warnungen werden selbst markiert. CSV-Spalte „Ereignis“, senkrechte Linien in Grafik und PDF.
- **Fahrtvergleich:** zwei Aufzeichnungen am selben Ereignis (t = 0) übereinanderlegen — GUI „🔀 Mit zweiter Fahrt
  vergleichen…“ und `csv-vergleich A.csv B.csv --ereignis Ruckeln` (PDF, A und B im selben Diagramm).
- **Plugin-Importer:** Ein Plugin kann mit `[[importer]]` ein eigenes Dateiformat (eigene Endung) lesen.
  Sein Rhai-Skript `fn umwandeln(text)` liefert ein Datenpaket, das wie jedes andere streng geprüft wird.
  Ohne Zugriff aufs Auto oder aufs Dateisystem, mit Rechenzeit- und Größengrenze. Eingebaute Formate
  lassen sich nicht ersetzen. Die Datei geht dann über `db import`, die Dateiauswahl oder Ablegen.
- Simulation: `--demo-muster "stumm=0x23"` macht den Fehlerspeicher eines Steuergeräts nicht lesbar.

### Behoben
- **Zwei gleichzeitige Datensicherungen** (z. B. GUI und Terminal) überschreiben sich nicht mehr: Jede schreibt
  in eine eigene Zwischendatei und belegt ihren Namen exklusiv, auch über Programmgrenzen hinweg.
- **CSV-Aufzeichnungen:** Werte landen immer in der Spalte mit ihrem Namen, auch wenn sich die Reihenfolge
  ändert oder ein Kanal fehlt. Kanalnamen mit `;` werden beim Einlesen nicht mehr abgeschnitten.
- **Gebrauchtwagen- und Schnell-Check** melden nicht mehr „Keine Fehler gespeichert“, wenn ein Fehlerspeicher
  nicht lesbar war. Sie nennen die Steuergeräte und wie viele Fehlerspeicher gelesen wurden.
- **Abgebrochenes Umbenennen** wird auch bei Ordnern ohne Datenbank-Einträge richtig fortgesetzt: Der Abschluss
  steht jetzt als Marke in der Datenbank. Bei unklarem Stand bleibt der Vermerk erhalten.
- Fehlerspeicher-Berichte aus dem Terminal bekommen auch dann einen eigenen Namen, wenn ein anderes Programm in
  derselben Sekunde einen Bericht abgelegt hat.
- `db import` liefert einen Fehlercode, wenn eine Datei nicht übernommen wurde.
- **Import-Vorschau** zeigt, wenn eine vorhandene Quelle ersetzt würde (bisher/danach). Übernommen wird nur die
  geprüfte Fassung; hat sich die Datei seit der Vorschau geändert, wird nichts übernommen.
- **Speicherfehler werden gemeldet** statt verschluckt: Codiersicherung und Scan der Nachrüstung,
  Gebrauchtwagen-Check, Andere Marken, Softwarestände, Wartungsplan; im Terminal als Warnung.
- **Zwei Dateien aus derselben Sekunde** (Berichte, Datensicherungen, Sicherheitskopie der Datenbank vor dem
  Einspielen) überschreiben sich nicht mehr, die zweite heißt `…-2`. Die Datensicherungs-Liste sortiert sie richtig.
- **Neues Fahrzeug** unter einem Namen, zu dem es schon Einträge in der Datenbank gibt (z. B. nach einer
  Wiederherstellung), wird abgelehnt statt mit ihnen vermischt.
- GUI-Test für den Lösch-Knopf im Reparatur-Modus (anderes Auto: nichts gesendet).
- Handbuch: neues Bild des Reparaturberichts (mit „nicht nachgeprüft“), Plugin-Importer beschrieben.

## 1.3.2 — 02.12.2026

### Behoben
- **Wiederhergestellte Fahrzeuge** (nur in der Datenbank, ohne Ordner) erscheinen wieder in der Fahrzeugliste.
- **Reparaturbericht:** Ein leerer oder unvollständiger Nachher-Scan heißt nie mehr „Alle Fehler behoben“,
  sondern „Nachprüfung unvollständig“. Nicht nachgeprüfte Fehler und nicht lesbare Steuergeräte stehen im PDF.
  Readiness wird als „geprüft“ oder „nicht prüfbar“ ausgewiesen.
- **Reparatur ans Fahrzeug gebunden:** Löschen nur, wenn die VIN des angeschlossenen Autos zum Vorher-Stand passt.
  Der Nachher-Scan braucht dieselbe VIN. Fahrzeug- oder Adapterwechsel verwirft den Vorher-Stand.
  Ohne lesbare VIN warnt die GUI schon in Schritt 1.
- Der Vorher-Stand gilt erst nach erfolgreicher Speicherung. Speicherfehler (Scan, PDF) werden mit Pfad gemeldet.
- **Fahrzeug umbenennen** ist ausfallsicher: Datenbank und Dokumente werden gemeinsam umgestellt oder gar nicht.
- **Gleicher Zeitstempel:** Zwei Scans oder Codiersicherungen in derselben Sekunde überschreiben sich nicht mehr.
  Der Vergleich nimmt den richtigen Vorgänger.
- **Wartung:** Anzeige und Kalender rechnen die Fälligkeit gleich (Kalendermonate), am Tag selbst „heute fällig“.
- Auch **Anpassungs- und Softwarestand-Sicherungen** aus derselben Sekunde bleiben beide erhalten.
- **Protokoll-Import** erkennt einen schon importierten Scan unter jedem Namen; ein eigener Scan aus derselben
  Sekunde verhindert den Import nicht mehr.
- **Vergleiche** (Text, PDF, Historie, Übersicht) zeigen Fehler, deren Steuergerät nicht lesbar war, als
  „nicht nachgeprüft“ statt sie wegzulassen.
- **Umbenennen nach Absturz:** Bricht das Programm mitten im Umbenennen ab, werden Dokumente und Datenbank
  beim nächsten Zugriff automatisch wieder zusammengebracht.

- **Aktives Fahrzeug nach Umbenennen:** Wird ein Fahrzeug beim ersten Lesen der VIN vom Kennzeichen- in den
  VIN-Ordner umbenannt, zeigt die Einstellung „aktives Fahrzeug“ mit. Die GUI wertet das nicht mehr als
  Fahrzeugwechsel, ein laufender Reparatur-Ablauf bleibt erhalten.

### Neu
- **Reparaturbericht ohne VIN:** Lässt sich die Fahrgestellnummer nicht lesen, gibt es den Bericht nur auf
  ausdrückliche Freigabe (`--ohne-vin` bzw. Haken „ohne VIN“, gilt einmal). Das PDF kennzeichnet ihn als
  „nicht bestätigt“. Eine **abweichende** VIN lässt sich nie übergehen, Löschen bleibt ohne VIN gesperrt.

## 1.3.1 — 01.12.2026

### Sicherer schreiben
- **Codierung zurückschreiben** (Terminal und GUI) prüft vorher VIN und Teilenummer gegen die
  Sicherung. Bei einer Abweichung wird nie geschrieben. Fehlt eine Seite (Sicherung ohne VIN,
  VIN nicht lesbar), geht es nur ausdrücklich: `--ohne-abgleich` bzw. Haken in der GUI.
  Dieselbe Regel gilt für `anpassung-zurueck` und `anpassung-schreibtest`: Neue
  Anpassungs-Sicherungen enthalten die Teilenummer, sie wird vor jedem Schreiben (UDS und
  TP 2.0) abgeglichen. Ältere Sicherungen ohne Teilenummer bleiben lesbar.
- Der Haken „ohne VIN-/Teilenummer-Abgleich“ gilt nur für **einen** Schreibversuch. Er geht
  bei Abbruch, anderer Auswahl, Neuladen und Fahrzeug- oder Adapterwechsel zurück.
- **Anpassungen:** Die bisherigen Werte werden jetzt **vor** dem ersten Schreiben dauerhaft
  gesichert. Klappt das nicht, wird nichts geschrieben. Die Ausgabe unterscheidet:
  geschrieben und kontrolliert, stand schon so, vom Steuergerät abgelehnt, nicht gesendet,
  angenommen mit abweichendem Kontrollwert und „Ergebnis unklar“. Unklar heißt: gesendet,
  aber keine gültige Antwort oder Kontroll-Lesen fehlgeschlagen. Das gilt auch für Codierung
  und TP-2.0-Anpassung.
- **Schreibtest** (`anpassung-schreibtest`) mit denselben Schutzprüfungen wie das
  Zurückschreiben: gesperrte Kennungen (Kilometerstand), Bordspannung, VIN, Sicherung vorher.
- **Ein Auftrag je Adapter:** Laufen zwei Abfragen auf demselben Adapter (z. B. Suchlauf und
  Messwertblöcke, oder die automatische Erkennung), bekommt die zweite eine klare Meldung,
  statt dazwischenzufunken. Nach einem Wechsel von Fahrzeug oder Verbindung starten wartende
  Aufträge nicht mehr (auch nicht nach dem Warten auf den Adapter); sie senden nichts. Offene
  Live-Kanäle werden geschlossen. Ein schon begonnener Schreibvorgang meldet sein Ergebnis
  mit Hinweis.

### Datensicherung
- Das ZIP enthält jetzt eine stimmige Kopie der ganzen Fahrzeug-Datenbank, also auch
  **importierte Diagnosequellen** (ODX/PDX, Textkataloge, DBC). Enthält sie lokale Quellen,
  steht im ZIP ein Hinweis „nicht weitergeben“. Ältere Sicherungen lassen sich weiter einspielen.
  In einen frischen Datenordner wird die Datenbank ohne `--ueberschreiben` eingespielt; die
  leere Standardquelle „Eigene Labels“ und reine Einstellungen zählen nicht als eigene Daten.
  Vorhandene Nutzerdaten bleiben geschützt. Aufruf: `ecu-werkbank datensicherung-zurueck <ZIP>`.
- Vor dem Einspielen wird das ZIP ganz geprüft (Inhaltsverzeichnis, lokale Dateiköpfe gegen
  Inhaltsverzeichnis, Eintragsgrenzen, Größen, Prüfsummen), die Datenbank-Kopie zusätzlich auf
  Beschädigung.
  Eine beschädigte Sicherung bricht mit einer verständlichen Meldung ab, ohne etwas zu übernehmen.

### Behoben
- Plugins im Datenordner wurden beim Umstieg auf die Ablage verschoben und dann nicht mehr
  gefunden. Die Ablage übernimmt jetzt nur bekannte Datenpfade. Schon verschobene Plugins werden
  einmalig aus `vor-datenbank/` zurückgeholt. Nicht lesbare Dateien bleiben liegen.
- Plugins: Dateien, die per symbolischem Link aus dem Plugin-Ordner hinauszeigen, werden abgelehnt.
- Handy-Anzeige: neutraler Titel statt Kennzeichen/VIN (einschaltbar). Namen und Einheiten
  erscheinen nur als Text.
- REST-Schnittstelle: Lokale Quellen erscheinen in keiner Abfrage mehr. Das gilt auch für
  CAN-Signale, die Listen eines Steuergeräts und den Hersteller zur VIN.

### Entwicklung
- CI prüft jetzt auch Windows: clippy für das Windows-Ziel (inkl. J2534) und alle Tests auf
  einem Windows-Rechner.

## 1.3.0 — 29.11.2026

### Neu
- **Plugins** (Roadmap 42/60): Ordner mit `plugin.toml` unter `<Datenordner>/plugins/` — Daten
  für die Fahrzeug-Datenbank, Funktionen als Rhai-Skripte (nur lesen) und Decoder für
  UDS-Kennungen. `plugin liste|start|daten|neu`, in der GUI unter Werkzeuge → Skripte. Codierer
  und Flasher werden abgelehnt.

### Behoben (am Golf 6 gefunden; Auto-Tests A7, A21, A22, B5 und C1–C5 bestanden)
- **Adapter-Übersicht:** kein falscher Hinweis „kein Steuergerät antwortet“ mehr bei einem
  gesunden CAN-Adapter (ERROR-ACTIVE); HEX-USB-Kabel werden als KKL erkannt.
- **Mitschnitt-Auffälligkeiten:** keine ⚠ mehr beim Suchlauf über leere Adressen
  (0x700…0x7FF) und nicht mehr „langsam“, wenn das Steuergerät vorher „Antwort folgt“ (0x78)
  gemeldet hat — dann gelten bis zu 5 s.
- **Mitschnitt-Klartext:** TP-2.0-Identifikation 0x9B wie im Scan („1401 | J388“ statt
  „401 | BJ388“).
- **Kurzcodierung schreiben** (TP 2.0, `kwp-codierung-schreiben`, GUI): zeigt jetzt die vorher
  geprüfte Bordspannung an.
- **Spannungsprüfung:** zeigt die gemessene Spannung mit zwei Nachkommastellen — knapp unter
  12 V stand vorher „12.0 V ist zu niedrig (mindestens 12.0 V)“.
- **Lange Codierung schreiben im Terminal** (`kwp-langcodierung --neu … --ja`): sichert den alten
  Stand vorher wie die Oberfläche (Fahrzeugordner → `codierung/`).

### Dokumentation
- **Handbuch auf Stand 1.2/1.3** (Deutsch und Englisch): Auto-Erkennung, Adapter-Übersicht,
  Textkatalog, Katalog-Hinweise, Hausfarbe, MDF4/BLF, Plugins; neue Bildschirmfotos.

## 1.2.0 — 29.11.2026

### Neu
- **Hausfarbe der Berichte** (Roadmap 61): unter Fahrzeuge → Firmenkopf mit Farbwähler, Vorschau
  und „🎨 aus dem Logo“, oder `firmenkopf --farbe "#8B1A1A"` bzw. `--farbe logo`. Gilt für
  Titelbalken, Überschriften und Tabellenstreifen aller PDF-Berichte; bei heller Farbe wird die
  Schrift im Balken automatisch dunkel. Ampelfarben bleiben fest.
- **MDF4-Export** (Roadmap 45): Messwerte als `.mf4` (ASAM MDF 4.1) für Mess- und
  Auswerteprogramme — in der Live-Grafik „💾 Als MDF4“, für CSV-Aufzeichnungen `csv-mdf`.
  Jede Kurve behält ihre eigenen Zeitpunkte, Name und Einheit.
- **BLF-Export** für CAN-Mitschnitte: `log-export --out mitschnitt.blf` (Vector Binary Logging,
  gepackt; CAN und CAN FD, 11/29 Bit). Zusätzlich zu PCAP und ASC.
- **CAN oder DoIP automatisch erkennen:** `erkennen` bzw. `-t auto`, in der Oberfläche 🔎 neben dem
  Transport. Fragt alle CAN-Adapter und ruft über jede Netzwerkkarte nach DoIP-Gateways (auch über
  einen USB-Ethernet-Adapter); nur lesend.
  Die Fahrzeug-Erkennung der Oberfläche macht das bei SocketCAN und DoIP beim Start und nach dem
  Einstecken selbst und stellt den Zugang um.
- **Adapter-Übersicht:** `adapter` bzw. im Fenster „🔌 Verbindung“ — CAN-Schnittstellen, serielle
  Adapter (FTDI/KKL, ELM327, fester Name unter `/dev/serial/by-id`) und Netzwerkkarten mit
  IP-Adresse, mit Ampel und Hinweis (z. B. „Nur Link-Local“ wählen, Berechtigung `dialout`).

### Verbessert
- **Firmenlogo:** Große PNG-Logos werden beim Übernehmen automatisch verkleinert (höchstens
  800 × 400 Pixel) statt über 2 MB abgelehnt zu werden. Ein Logo mit durchsichtigem Hintergrund
  steht im Berichtskopf direkt auf dem Balken — ohne weißes Kästchen.

## 1.1.0 — 28.11.2026

### Neu
- **Lokaler Textkatalog:** Eine Textsammlung (TOML mit `[quelle]` und Katalogtabellen) lässt sich
  übernehmen — Code-Katalog, Katalogtexte, Einheiten und Labelzeilen mit Originalkennung
  (führende Nullen bleiben) und Quelldatei. Suche nach Kennung, Dateiname und Text in der GUI
  (Fahrzeug-Datenbank → „Textkatalog durchsuchen“) und mit `db katalog`. Nur Referenz: keine
  Zuordnung zu Steuergeräten, keine DIDs, Kanäle oder Rückstellwerte daraus. Bleibt immer lokal.
- **Fehleranzeige:** Unter einem Fehler stehen jetzt Alternativtexte und — nur bei UDS und genau
  der gemeldeten Fehlerart — die Fehlerkombination aus der Datenbank (GUI „ℹ Katalog“, Terminal).
- **Live-Grafik:** Auswahlliste mit Suche für Messwertblöcke und UDS-Kennungen mit ihren Namen;
  „Teilenummer lesen“, damit die Namen aus der Fahrzeug-Datenbank gefunden werden.
- Identifikation zeigt UDS-Anpassungen der Datenbank als Referenz.

### Verbessert
- **Import erkennt Dateien sicherer:** TOML wird ganz gelesen; `["quelle"]` zählt wie `[quelle]`.
  Neuimport ersetzt die gleiche Quelle; geht etwas schief, bleibt der alte Stand vollständig.
- **Gleiche Teilenummer an mehreren Adressen** (z. B. Kombi und Wegfahrsperre im selben Gerät)
  wird nicht mehr vermischt — vorher landeten Codier-Bits der Wegfahrsperre beim Kombi.
  `db teil … --adresse 17`.
- **Mehrere Sollbereiche** je Messwert bleiben erhalten und werden angezeigt; automatisch bewertet
  wird nur bei genau einem Bereich mit passender Einheit.
- **Gleiche DID, verschiedene Umrechnung** in zwei Steuergeräten: Es gilt die des Steuergeräts,
  ohne Gerät nur eine überall gleiche.
- Schnittstelle (API): Der Status zählt nur weitergebbare Daten.

### Hinweis
- Die Fahrzeug-Datenbank bekommt beim ersten Start Schema-Version 8 (vorher wird automatisch eine
  Kopie angelegt). Version 1.0.0 öffnet die umgestellte Datei danach nicht mehr.

## 1.0.0 — 27.11.2026

### Neu
- **Englische Dokumentation:** `README.en.md` und das Handbuch auf Englisch
  (`docs/handbuch/ecu-werkbank-Manual.pdf`, bauen mit `build_handbuch.py --en`). Das Handbuch-Skript
  ist dafür in Layout (`build_handbuch.py`) und Texte (`inhalt_de.py`, `inhalt_en.py`) geteilt.
- **Handbuch-Bilder neu für 1.0** (Deutsch und Englisch): `bilder_erzeugen.sh` erzeugt jetzt auch
  die PDF-Seiten, die Handy-Ansicht (mit chromium), die Rückfrage und Beispiel-Feldnamen.
- Handy-Anzeige und zwei Überschriften im Experten-Reiter sind jetzt übersetzt (vorher fest deutsch).
- **Grundeinstellung (TP 2.0) am Golf 6 bestätigt:** Drosselklappe (Motor, Gruppe 60) mit
  ECUWerkbank selbst angelernt. Das Lernen aus dem Mitschnitt erkennt jetzt auch das
  Einschalten, das erst während des Abfragens kommt (Knopf „ON“). Neuer Befehl
  `kwp-grundeinstellung` (lernen mit `--lernen <Mitschnitt>`, ausführen mit `--ja`).
- **TP 2.0: Anpassung speichern und Gateway-Codierung schreiben freigeschaltet** — am Golf 6
  selbst geschrieben (gleicher Wert), Ablauf wie beim Werkstattgerät: Kanal wählen, Wert testen,
  speichern, Ergebnis prüfen.
- **Werkstattcode** (Betriebsnummer/Importeur/Gerätenummer) unter Fahrzeuge → Firmenkopf bzw.
  `firmenkopf --werkstattcode`. Wird beim Schreiben mitgeschickt (Codierung: vorher `F198`,
  Gateway: in der Codieranfrage, Anpassung: beim Speichern). Das Golf-6-Bordnetz lehnt ohne ihn
  ab — ohne eingetragenen Werkstattcode schreibt ECUWerkbank deshalb nicht.
- **vcan-Tests bestanden:** Mitschnitt abspielen, alle Grundbefehle über echte CAN-Frames gegen
  `mockecu`, CAN FD und BMW-Adressierung.
- **Andere Marken: BMW/Mini-Adressierung** (Tester 0x6F1, Adresse des Steuergeräts im ersten
  Datenbyte — erweiterte Adressierung nach ISO 15765-2). ISO-TP kann das jetzt, die Suche fragt
  diese Adressen mit ab (nur SocketCAN). `mockecu` spielt mit `VAG_MOCK_BMW=1` ein solches
  Steuergerät. Am echten BMW noch nicht geprüft.
- Handbuch: `docs/handbuch/bilder_erzeugen.sh` legt ein Beispielfahrzeug an und fotografiert
  alle Seiten neu (für die Bilder zur Version 1.0).
- **Lange Codierung schreiben freigeschaltet** (TP 2.0, Kennung 0x0600): am Golf 6 mit einem
  Werkstattgerät-Mitschnitt bestätigt.
- Mitschnitt schreibt jede Sekunde auf die Platte (vorher alle 100 Frames — bei Abbruch fehlte das Ende).
- **K-Leitungs-Steuergeräte hinter dem Gateway** (z. B. Polo 6R: ABS und Lenkhilfe): Das Gateway
  tunnelt die K-Leitung über CAN. ECUWerkbank erkennt das am Kanalaufbau und liest Identifikation
  und Fehlerspeicher (KW1281 oder KWP2000) — im Scan und mit `ktunnel --adresse 0x03`. Am Polo 6R
  (2010) geprüft: alle 12 Steuergeräte wie beim Werkstattgerät.
- Umgebungsbedingungen: Hinweis, wenn das Datum ungültig ist (Uhr im Kombi nicht gestellt).
- **Umgebungsbedingungen bei TP 2.0 im Klartext**: Fehlerstatus, Priorität, Häufigkeit,
  Verlernzähler, km-Stand, Datum/Uhrzeit und weitere Messwerte (z. B. Temperatur) zu jedem
  Fehler — in GUI, Terminal, PDF und Historie. Gelesen wie ein Werkstattgerät (Freeze-Frame
  `12 00 04 <Code>`); am Golf 6 Byte für Byte mit einem Werkstattgerät verglichen. Vorher
  waren die Umgebungsdaten bei diesen Steuergeräten leer.
- Mitschnitt-Übersetzer benennt die KWP-Dienste 0x12, 0x17 und 0x22.
- **Spannungswächter bei langen Schreibabläufen**: Beim Zurückschreiben vieler Anpassungen wird
  die Bordspannung zwischendurch gemessen (höchstens alle 10 s) und vor dem nächsten Schreiben
  abgebrochen, wenn sie unter 12,0 V fällt. „Steuergerät stellt Wert“ prüft sie ebenfalls und
  gibt sonst die Kontrolle zurück.

- **Einzelmesswert**: 🔍 an einem Feld des Messwertblocks zeigt diesen Wert groß an (gut ablesbar, läuft live mit).
- **Speicher lesen** (`speicher-lesen`, nur lesen): Steuergeräte-Speicher über UDS 0x23 in Blöcken auslesen und als `.bin` sichern; gesperrte Bereiche werden als Lücke mit Grund vermerkt.
- **REST-Schnittstelle mit Live-Werten**: `api --live` liefert zusätzlich OBD-Werte vom Auto unter `/api/v1/live/obd?pids=0C,0D` (nur lesen, nur dieser Rechner, mit Schlüssel).
- **Fehler-Statistik aus der eigenen Historie**: Prüfplan und Fehleranzeige sagen, wie oft ein Fehler bei deinen Autos auftrat, nach welcher Reparatur er weg war (mit Anteil) und wie oft er wiederkam.
- **DoIP** (Diagnose über Ethernet, ISO 13400): neuer Transport `doip` für neuere Fahrzeuge — Fahrzeugsuche, Routing-Aktivierung, UDS über das Gateway (gegen ein simuliertes Gateway getestet).
- **CAN FD** für ISO-TP: Frames bis 64 Byte und Nachrichten über 4095 Byte (`VAG_CANFD=1`, Schnittstelle mit MTU 72).
- **ODX-Import mit Umrechnung**: Messwerte aus ODX bekommen Faktor, Offset und Einheit (lineare Umrechnung).
- „Andere Marken“ erkennt die Marke an der Fahrgestellnummer und sagt, was bei ihr geht.
- **K-Leitung (KW1281)** für Autos bis etwa 2004 mit KKL-Kabel: `kline --adresse 01 [--gruppe 1]` liest Identifikation, Fehlerspeicher und Messwertgruppen (nur lesen; gegen ein simuliertes Steuergerät getestet).
- **J2534-Adapter unter Windows** (Tactrix, Mongoose …): Transport `j2534`, Adapter aus der Registry oder DLL-Pfad (64-Bit-Treiber nötig; ungetestet).
- GUI: Verbindungsarten „DoIP (Ethernet)“ und — unter Windows — „J2534-Adapter“.
- **Konfiguration vergleichen in der GUI**: Fahrzeug → Codier-Sicherung → „Ganze Konfiguration vergleichen“ (vorher/nachher oder anderes Fahrzeug).

### Behoben
- „Andere Marken“ mit CAN-Adapter: Die VW-Sammeladresse 0x700 (alle UDS-Steuergeräte antworten)
  wird erkannt, jedes Gerät mit seiner eigenen Adresse gelesen; Motoren, die nur OBD sprechen,
  werden gefunden; Systemnamen als Text statt Hex; herstellerspezifische Fehlercodes (P1xxx …)
  bekommen nur einen Text, der zur Teilenummer passt.
- Service-Anzeige: Lesen läuft über die Bus-Warteschlange (stieß beim Start mit der
  Fahrzeugerkennung zusammen).
- GUI: Ergebnisse aus dem Hintergrund erscheinen sofort, nicht erst nach einer Mausbewegung.
- Ein Scan über „Andere Marken“ verdrängt nicht mehr den normalen Steuergeräte-Stand eines
  VW-Konzern-Fahrzeugs (Steuergeräte-Seite, Vergleich mit dem vorigen Scan, Fehlerübersicht,
  Reparatur-Modus, Gebrauchtwagen-Check nehmen den letzten normalen Scan).
- Stellglieddiagnose (TP 2.0) endet beim Bauteil „01195 Ende“ ohne Fehlermeldung.

## 0.5.0 — 24.11.2026

> **Hinweis:** Die Fahrzeug-Datenbank wird beim ersten Start auf Schema 7 umgestellt (mit
> Sicherungskopie vorher). Ältere Versionen können sie danach nicht mehr öffnen.

### Neu
- **Diagnose-Referenzen in der Fahrzeug-Datenbank:** Lokale Datenpakete können Diagnose-Referenzen
  zu Steuergeräten, alternative Fehlertexte und UDS-Fehlerkombinationen importieren
  (`nur_lokal = true` hält eine Quelle vom Export und der Schnittstelle fern). Die Datenbank
  zeigt die Referenzen nach Teilenummer; „Fehler suchen“ bzw. `db fehler <code> --art <hex>`
  sucht Fehlercode und Fehlerart zusammen.
- **Diagnose-Referenzen werden überall genutzt:** Messwertblöcke (TP 2.0) zeigen Feldnamen und
  Sollbereiche aus der Datenbank, passend zur Teilenummer des Steuergeräts — im Reiter TP 2.0,
  im Blockscan, in der Live-Grafik, im Testlauf, im Fahrt-Rekorder und bei `kwp-block`/
  `kwp-blockscan`. Eigene Texte haben Vorrang. Sollwerte mit Bedingung („Leerlauf“, „Warm“)
  werden nur grün markiert, wenn der Wert passt — außerhalb steht nur der Hinweis, weil
  ECUWerkbank nicht weiß, ob die Bedingung gerade erfüllt ist. Ohne vorherigen Scan liest die
  GUI die Teilenummer beim ersten Lesen selbst (nur lesen).
- Fehlercodes ohne eigentlichen Text bekommen den Alternativtext aus der Datenbank.
- **Service-Rückstellung über die Fahrzeug-Datenbank:** Gelernte Service-Kennungen lassen sich
  je Kombi-Teilenummer in der Datenbank speichern („📚 In die Fahrzeug-Datenbank übernehmen“
  bzw. `service in-datenbank`). Jedes Auto mit demselben Kombi findet sie dann automatisch.
  Datenpakete können sie unter `[hersteller.steuergeraet.service]` mitbringen (Schema 7).
  Die Service-Seite zeigt außerdem die Service-Anpassungen, die das Kombi laut Datenbank kennt.
- Experten-Seite „Routine & Stellglied (UDS)“: bekannte Stellfunktionen/Routinen aus der
  Datenbank auswählen statt Kennungen abzutippen; Name der Kennung wird angezeigt.
- Stellglieddiagnose (TP 2.0) nennt das angesteuerte Bauteil beim Namen (Bauteilnummern =
  VAG-Fehlernummern, Text aus der Fahrzeug-Datenbank), z. B. „01482: Motoren für Zentralverriegelung“.
- Fehlersuche in der Datenbank zeigt die Fehlerart mit Text („13 (Unterbrechung)“).
- Erweiterte Identifikation (UDS und TP 2.0) zeigt, was die Datenbank zur Teilenummer weiß,
  samt ASAM-Datensatz zum Vergleich mit dem Wert des Steuergeräts (F19E).
- Werbevideo `werbevideo/ECUWerkbank-Werbespot.mp4`.
- **QR-Code für die Handy-Anzeige:** Beim Einschalten von „📱 Handy-Anzeige“ (Live-Grafik)
  erscheint ein Fenster mit QR-Code — mit der Handy-Kamera scannen, schon laufen die
  Messwerte im Handy-Browser (gleiches WLAN). Knopf „▦ QR-Code“ neben der Adresse; im
  Terminal zeigt `handy` den Code als Textgrafik.

## 0.4.0 — 22.11.2026

### Geändert
- **Andere Marken:** Steuergeräte, die auf den OBD-Adressen nur OBD sprechen (z. B. Golf-6-Motor
  MED17 — kein „Tester Present“), werden jetzt gefunden und über OBD ausgelesen
  (Fahrgestellnummer, gespeicherte und sporadische Fehler); Löschen dort über OBD Mode 04 mit
  Hinweis, dass die Readiness zurückgesetzt wird. Vorher fand die Suche an solchen Autos nichts.
- **ELM327:** `autoscan` und Berichte finden die UDS-Steuergeräte jetzt auch über den ELM327
  (Profil des Fahrzeugs aus früheren Scans, sonst übliche VAG-Kennungen) — vorher wurde
  nur der OBD-Bereich abgefragt. Fehlerspeicher wird bei fehlender Antwort einmal wiederholt
  (Golf-6-Airbag über ELM327). Am Auto geprüft 22.11.2026.
- **Firmenkopf oben statt in der Fußzeile, mit Firmenlogo:** Auf Seite 1 jedes PDF-Berichts
  rechts im Titelbalken (Logo auf weißem Feld), auf Folgeseiten klein oben rechts. Logo als
  PNG (auch mit Transparenz) oder JPG — GUI „🖼 Logo wählen…“, Terminal `firmenkopf --logo`.
  Es wird mit dem Firmenkopf gespeichert und kommt so auch in die Datensicherung.
- Fehlerbericht (PDF): lange Fehlerarten bei UDS-Fehlern überlagerten die Beschreibung —
  sie stehen jetzt als graue Zeile darunter.
- **Softwarestände** zeigen immer nur den Stand des gewählten Fahrzeugs (mit Namen in der
  Überschrift); beim Fahrzeugwechsel wird neu geladen, dazu die Änderungen seit dem vorigen
  gespeicherten Stand. Vorher blieb der Stand des zuvor gezeigten Autos stehen.
- **Aufgeräumte Oberfläche — alles Eigene an einer Stelle (Werkzeuge → Fahrzeug-Datenbank):**
  - Der **Label-Editor** ist entfallen: „Eigene Labels“ ist eine normale Quelle und wird
    unter „Inhalt ansehen und bearbeiten“ bearbeitet — jetzt auch **Sollwerte** und die
    **Codier-Kennung**; „+ Steuergerät“ und „⬇ Aus letztem Scan anlegen“ sind dort.
  - **Eigene Namen** und **Eigene Fehlertexte** sind als Abschnitt **„Eigene Texte“** auf
    die Datenbank-Seite gezogen (dazu Codier-Texte, Kennungs-Namen, Wert-Texte). Benennen
    am Messwertblock (✏) und die Liste „Alle Blöcke lesen“ bleiben im TP-2.0-Reiter.
  - **Rohwerte umrechnen** ist entfallen (das Programm rechnet überall selbst um).
  - **Erweiterte Identifikation** nur noch über den Knopf 🆔 beim gewählten Steuergerät.
  - **Grundeinstellungen (Referenz)** steht unten auf „Fehlerbilder & Referenz“.
  - **Partikelfilter** und **Zielbereich** erscheinen nur, wenn das aktive Fahrzeug ein
    Diesel sein kann (DPF eingetragen, „TDI“ o. ä. in der Bezeichnung, oder unbekannt).
- **Datenpakete** kennen jetzt auch `codier_kennung`, `[[…sollwert]]` und
  `[[…stellfunktion]]`; Sollwerte und Stellfunktionen gelten aus allen Quellen.
- Label-Ordner werden nicht mehr angelegt; Label-Dateien nur noch zum Austausch (Import).
  `labels/beispiel.toml` ist entfallen — Vorlage ist `beispiele/datenpaket-alles.toml`.
- **Datenbank-Wissen wird am Auto genutzt — über die Teilenummer:** Beim Lesen von
  Anpassungskanälen (TP 2.0, GUI und `kwp-anpassung`) stehen die Kanal-Namen aus allen
  Quellen der Fahrzeug-Datenbank dabei, z. B. „Kanal 007 (Abschaltung Standheizung): Wert …“;
  dazu „Bekannte Kanäle … alle eintragen“. Die Codier-Ansicht nimmt Codier-Bits aus der
  Datenbank, wenn kein Label passt. Gesucht wird nach der Teilenummer aus der Kennung
  (genau gleich vor „ohne Index-Buchstaben“ vor „gleiche Grundnummer“), weil die
  TP-2.0-Adressen nicht die gewohnten Diagnoseadressen sind.
- Steuergerätebaum aus der Gateway-Verbauliste: Bus 06 heißt „Kombi-CAN“, Bus 14 „Gateway selbst“;
  UDS-Steuergeräte (Airbag, Klima, Kombi, Radio …) gelten nicht mehr fälschlich als
  „im letzten Scan nicht gefunden“ — am Golf 6 geprüft 22.11.2026.
- `kwp-coding` (Terminal) schlüsselt die Codierung mit Bit-Namen aus der Fahrzeug-Datenbank auf
  (über die Teilenummer). Die Teilenummer wird auch bei Steuergeräten gefunden, die ihre
  Kennung nur über 0x22 liefern (Golf-6-Bordnetz) — am Auto geprüft 22.11.2026.
- **CAN-Monitor** nimmt die CAN-Botschaften aus der Fahrzeug-Datenbank (importierte DBC-Dateien,
  Datenpakete), solange keine eigene DBC-Datei geladen ist; Knopf „🗄 Aus der Datenbank“.
- **UDS-Messwerte** (Kennungen lesen, Freeze-Frame, Live-Grafik) zeigen Name, Einheit und
  Umrechnung auch aus Datenpaketen/CSV/ODX der Fahrzeug-Datenbank, nicht nur aus eigenen Labels.
- Fahrzeug-Datenbank: **Teilenummer nachschlagen** (GUI und `db teil 5K0937086`) und
  **🧹 Aufräumen** (`db aufraeumen`): löscht Anpassungskanäle ohne echten Namen („Kanal 4“);
  solche Platzhalter werden beim Import gar nicht erst übernommen.
- **Die Fahrzeug-Datenbank ist jetzt der einzige Speicher für eigenes Wissen:** eigene Labels
  (Label-Editor), Fehlertexte, Namen für Messwerte, Codier-Bits und Anpassungen sowie
  Messwert-Texte. Beim ersten Start werden Label-Ordner und Text-Dateien einmal übernommen;
  die Dateien bleiben als Sicherung liegen (`*.toml.uebernommen`), gelesen wird nur noch die Datenbank.
- Label-Editor: Einträge statt Dateien; „Als Datei…“ zum Weitergeben, „Löschen…“ mit Rückfrage;
  hineingezogene Label-Dateien werden mit „Speichern“ übernommen.
- **Auch alle übrigen Daten liegen jetzt in der Datenbank:** Fahrzeuge, Scans, Codier-,
  Anpassungs- und Software-Sicherungen, Trends, Profile, Logins, Fehlerbilder, Ansichten,
  Firmenkopf und Einstellungen. Beim ersten Start übernommen; die alten Dateien liegen danach
  in `<Datenordner>/vor-datenbank/`. PDFs, CSV-Aufzeichnungen und Mitschnitte bleiben Dateien,
  die Spracheinstellung ebenfalls.
- **Neue Seite Werkzeuge → Fahrzeug-Datenbank:** Übersicht und Quellen (mit Entfernen), Datei
  importieren (Art wird erkannt: DBC, Datenpaket, Label-Datei, CSV, ODX/PDX), mitgelieferte Daten
  aktualisieren, Messwert-Texte lernen (Block-Export + Lesung am Auto oder gespeichert), Export.
  Datenpakete und ODX/PDX lassen sich auch ins Fenster ziehen. Im Terminal: `db import --datei …`.
- **Vorschau vor dem Import:** Die Datei wird erst in eine leere Datenbank im Speicher übernommen
  und angezeigt (Quelle, Lizenz, Hersteller › Adresse › Steuergerät mit Fehlern, Kennungen,
  Codier-Bits, Anpassungen, CAN-Botschaften). Erst „Übernehmen“ schreibt in die eigene Datenbank.
- **Inhalt ansehen und bearbeiten** (wie im Label-Editor): Quelle wählen, suchen, Steuergerät,
  allgemeine Fehlertexte oder CAN-Botschaft öffnen und ändern, löschen. Eigene Labels öffnen sich
  im Label-Editor.
- `db csv` liest auch Dateien im Windows-Zeichensatz und überspringt Kommentarzeilen (`;`);
  Exporte eines Werkstattprogramms (Messwertblöcke, Anpassungskanäle) werden erkannt und erklärt
  statt falsch eingelesen.
- CSV darf **Fehlertexte und Messwerte gemischt** enthalten: Kopfzeilen (`code;text`,
  `did;name;…`) schalten um, ohne Kopfzeile wird jede Zeile einzeln erkannt.
  Beispiele: `beispiele/datenpaket-alles.toml` (alles in einem Paket) und `beispiele/gemischt.csv`.
- **Fehlerart bei TP 2.0 mit Text:** statt nur „Fehlerart 14“ steht jetzt z. B.
  „Fehlerart 14: Bauteil defekt“ (eingebaut für die Nummern, die an Golf 6 und Polo 6R
  vorkamen). Eigene Fehlerarten lassen sich in der Fahrzeug-Datenbank anlegen
  (Datenpaket `[[fehlerart]]`, CSV-Abschnitt `fehlerart;text;protokoll`, Editor unter
  „Inhalt ansehen und bearbeiten“) — für TP20, UDS und KW1281; eigene haben Vorrang.
- Datensicherung und „Fahrzeug als ZIP“ schreiben alles weiter als lesbare Dateien (auch eigene
  Texte und Labels); Einspielen holt es zurück in die Datenbank. Alte Sicherungen lassen sich
  weiter einspielen.

## 0.3.0 — 19.11.2026

### Neu
- **Ältere Steuergeräte (TP 2.0): lange Codierung schreiben** (Bordnetz, ABS, Einparkhilfe, Gateway) —
  `kwp-langcodierung --neu … --ja`, GUI Seite „Codierung“; vorher Sicherung, danach Kontrolle.
- **TP 2.0: Anpassungskanal ändern** — `kwp-anpassung-schreiben`, GUI „Anpassung → Wert ändern“.
- Beide sind am Auto noch nicht per Mitschnitt bestätigt: **am echten Auto läuft nur ein Probelauf**
  (zeigt die Anfrage, sendet nichts). In der Simulation wird geschrieben.
- UDS-Dienste: ECUReset (`ecu-reset`, nur mit `--ja`), Fehleranzahl (`dtc-anzahl`), erweiterte
  Fehlerdaten, CommunicationControl, ControlDTCSetting, Speicher lesen, Download/Upload-Bausteine.
- Mitschnitte umwandeln: `log-export --out x.pcap` (Wireshark) oder `x.asc` (Vector/SavvyCAN).
- Eigene DBC-Dateien: `dbc-decode --dbc … --log …` zeigt CAN-Signale im Klartext.
- Codier-Helfer: **Rückgängig** und **Alles zurück**.
- **Live-CAN-Monitor** (Werkzeuge → CAN-Monitor): alle IDs mit Daten, Rate und geänderten Bits,
  „Rauschen merken“ zum Finden von Signalen, Mitschnitt speichern, eigene DBC. Nur zuhören.
- DBC-Signale aus dem CAN-Monitor mit 📈 in die **Live-Grafik** übernehmen (mit Grenzwert-Warnung und CSV).
- **Fahrzeug-Datenbank** (SQLite, nur lokal): `ecu-werkbank db` mit `eingebaut`, `labels`, `dbc`,
  `quellen`, `entfernen`, `sichern`. Jede Quelle mit Lizenz; selbst gekaufte Herstellerdaten
  (ODX/PDX, später) bleiben technisch gesperrt für die Weitergabe. Fehlertexte aus der Datenbank
  erscheinen überall (GUI, Befehle) — nach den eigenen Labels, vor der eingebauten Liste.
- Datenpakete (TOML/JSON) und CSV übernehmen, alles Weitergebbare als Paket exportieren
  (`db paket`, `db csv`, `db export`); mitgelieferte Community-Daten unter `daten/community/`.
- **Eigene Texte für Messwerte mit Textnummer** (TP 2.0, Formel F25: „roh F25 02 FD“ → „normal“):
  `wertetexte-lernen` gleicht den Block-Export des eigenen Werkstattgeräts mit den eigenen Rohwerten ab,
  `wertetext` setzt einzelne von Hand. Die Tabelle bleibt nur auf diesem Rechner (`wertetexte.toml`).
- **Armaturen frei belegbar:** je Instrument Rundinstrument, große Zahl oder Balken (Rechtsklick);
  Messwerte samt Darstellung als **Ansicht** speichern und laden (z. B. „Warmfahren“).
- **Steuergerätebaum:** Gateway → Bus (Antrieb, Komfort, Infotainment …) → Steuergeräte, abgeglichen mit
  dem letzten Scan — zeigt, was laut Gateway verbaut ist, aber nicht antwortet.
- **29-Bit-CAN-Adressen** (ISO 15765-4, z. B. `18DA10F1`): SocketCAN, ELM327 und Simulation;
  „Andere Marken“ findet solche Steuergeräte jetzt mit (ein Rundruf „Tester Present“).
- **Skripte** (Rhai): eigene Abläufe mit Lese-Funktionen (OBD, UDS, TP 2.0, Fehler), `skript datei.rhai`
  oder Werkzeuge → Skripte; Beispiel `beispiele/messwerte.rhai`. Keine Schreibfunktionen.
- `db odx --datei … --hersteller …`: ODX/PDX-Dateien (rechtmäßig erworben) übernehmen — Steuergeräte,
  Fehlertexte, Lese-Kennungen. Bleiben immer lokal: kein Export, nicht über die Schnittstelle.
- `ecu-werkbank api`: REST-Schnittstelle auf die Fahrzeug-Datenbank — nur lesen, nur dieser Rechner,
  zufälliger Schlüssel in der Adresse; Python-Beispiel in `beispiele/api_abfrage.py`.
- `konfig-vergleich`: Codierung, Anpassungen und Softwarestände in einem Bericht vergleichen —
  vorher/nachher oder zwei Fahrzeuge (`--a`, `--b`).
- **Codier-Bits mit Abhängigkeiten:** in eigenen Labels `benoetigt = ["1.3"]` / `schliesst_aus = ["1.4"]`;
  der Codier-Helfer und `decode-coding`/`kwp-langcodierung` warnen, wenn eine Regel verletzt ist.
  Fahrzeug-Datenbank dafür auf Schema 2 (Umstellung automatisch, mit Kopie vorher).
- **Firmenkopf für Berichte:** Werkstattname, Anschrift, Telefon in der Fußzeile jeder PDF-Seite
  (`firmenkopf --name …`, GUI Fahrzeug → Fahrzeuge & Wartung).
- Mitschnitt-Prüfbericht mit **Auffälligkeiten**: Antwortzeiten, fehlende Antworten, gehäufte
  Ablehnungen, Pausen (`decode-log`, GUI Mitschnitt).
- `replay`: Mitschnitt auf ein **virtuelles** CAN-Interface (vcan) abspielen, z. B. für den
  CAN-Monitor. Echte Adapter werden abgelehnt.
- **Dateien ins Fenster ziehen:** Mitschnitt (.log/.asc), DBC, Aufzeichnung (.csv) und Label (.toml)
  öffnen sich auf der passenden Seite.
- Dokumentation: ARCHITECTURE, ROADMAP, CONTRIBUTING, PLUGIN_DEVELOPMENT, SECURITY_REVIEW.

### Geändert
- **Bordspannung wird vor jedem Schreiben geprüft** (Codierung, Anpassung, Service-Rückstellung,
  Routinen, Stellglieder): unter 12,0 V wird nichts geschrieben. Ist sie nicht lesbar, wird nicht blockiert.
- **Fenster friert nicht mehr ein**, wenn ein Steuergerät langsam oder gar nicht antwortet: alle
  Abfragen ans Auto laufen im Hintergrund, der Reihe nach. Ein Drehrad unten links zeigt, dass
  gerade gearbeitet wird; doppelte Klicks werden abgewiesen.
- TP-2.0-Adressen werden immer hexadezimal gelesen, mit oder ohne `0x` (`20` = Bordnetz).
- Handy-Anzeige: Adresse enthält einen zufälligen Schlüssel; andere Geräte im WLAN sehen nichts mehr.
- Warten auf „Antwort folgt“ (UDS) höchstens 60 s.

### Für Entwickler
- `tokio` auf 1.54.1 (Sicherheitsmeldung RUSTSEC-2026-0384; kommt über den Datei-Dialog).
- Automatische Prüfung bei jedem Push: Tests, clippy ohne Warnungen, `cargo audit`.

### Behoben
- TP-2.0-Befehle: `--address 22` ohne `0x` sprach Steuergerät 0x16 an statt 0x22.

## 0.2.0 — 17.11.2026
- GUI neu geordnet: Steuergerät wählen, dann Funktion wählen; Menü aufgeräumt.
- TP 2.0: Stellglieddiagnose, Anpassungskanäle lesen, Kurzcodierung schreiben (am Golf 6 geprüft).
- Auto-Scan liest zuerst die Verbauliste aus dem Gateway.
- Eigene Namen für ganze Steuergeräte, Scope mit eigenen Messwertnamen.

## 0.1.6 — 15.11.2026
- Gateway-Verbauliste und Gateway-Codierung, weitere Messwert-Formeln, ELM327 am Auto geprüft.

## 0.1.5 — 15.11.2026
- Keine fremden Label-Dateien mehr; UDS-Fehlercodes als Herstellernummer; Fehlerart bei TP 2.0 korrigiert.

## 0.1.4 — 11.11.2026
- Neuer Name ECUWerkbank (vorher vag-diag); Daten werden automatisch umgezogen.
