"""Inhalt des Handbuchs (Deutsch). Wird von build_handbuch.py ausgeführt —
die Helfer (h1, p, bild, tabelle …) kommen von dort."""
# flake8: noqa
# ---------------------------------------------------------------- Titelseite
story += [Spacer(1, 60 * mm), Paragraph("ECUWerkbank", S["titel"]), Spacer(1, 6 * mm),
          Paragraph("Handbuch", S["unter"]), Spacer(1, 3 * mm),
          Paragraph("Diagnose &amp; Codierung für deutsche Autos — unter Linux, Windows und macOS", S["unter"]),
          Spacer(1, 70 * mm),
          Paragraph(f"Version {VERSION} · Stand {STAND} · geprüft an Golf 6 (2010) und Polo 6R (2013)", S["unter"]),
          PageBreak()]

# ---------------------------------------------------------------- Inhalt
toc = TableOfContents()
toc.levelStyles = [S["toc1"]]
story += [Paragraph("Inhalt", S["h1"]), toc, PageBreak()]

# ---------------------------------------------------------------- 1
h1("1  Was ist ECUWerkbank?")
p("ECUWerkbank ist ein Diagnoseprogramm für Fahrzeuge des VW-Konzerns. Es liest Fehlerspeicher, Messwerte, "
  "Kilometerstand, Software- und Codierungsstände aus allen Steuergeräten — über einen günstigen CAN-Adapter "
  "an der OBD-Buchse. Bedient wird es über eine Oberfläche mit Fenstern (GUI); mehrere Personen können es mit "
  "eigenen Konten nutzen.")
h2("Was es kann")
liste(
    "Alle Steuergeräte finden, auch ältere mit dem Protokoll <b>TP 2.0</b> (etwa 2004–2010) und neuere mit <b>UDS</b>.",
    "Fehler lesen und verständlich anzeigen, als PDF speichern und mit dem letzten Mal vergleichen.",
    "Live-Werte, Messwertblöcke mit eigenen Namen und Favoriten, Batterie- und Starttest, Gemisch-Prüfung, "
    "Abgas-Prüfergebnisse.",
    "Je Fahrzeug einen Ordner führen: Scans, Kilometer, Wartung, Codierungs-Sicherungen, Berichte.",
    "Gebrauchtwagen-Check: gelöschte Fehler? passt der Tacho? gleiche Fahrgestellnummer überall?",
    "Nachschlagen: erweiterte Identifikation, Lexikon der Grundeinstellungen.",
)
h2("Was es bewusst nicht kann")
liste(
    "Keine Eingriffe in Wegfahrsperre, Komponentenschutz oder andere Schutzfunktionen.",
    "<b>Kein Tacho-Verstellen.</b> ECUWerkbank liest den Kilometerstand, schreibt ihn aber nie — jeder "
    "Schreibweg lehnt die Kilometer-Kennungen ab.",
    "Es liefert keinen fremden Programmcode und keine fremden Beschriftungen (Labels) mit. Eigene "
    "Beschreibungen legst du selbst an (Kapitel 12).",
)
kasten("Lesen ist immer sicher",
       "Fast alles in ECUWerkbank <b>liest nur</b>. Funktionen, die etwas am Auto ändern (Fehler löschen, Codierung "
       "schreiben, Grundeinstellung), sind deutlich gekennzeichnet, <b>fragen vorher nach</b> und sichern vorher "
       "den alten Stand. Mehr dazu in Kapitel 13.")

# ---------------------------------------------------------------- 2
h1("2  Was du brauchst")
tabelle(["Teil", "Hinweis"], [
    ["Laptop", "<b>Linux</b> (getestet mit Linux Mint), <b>Windows</b> oder <b>macOS</b>."],
    ["CAN-Adapter", "Linux: jeder SocketCAN-Adapter, z. B. DSD TECH SH-C31x, CANable, candleLight, PCAN. "
                    "Windows und macOS: Adapter mit <b>candleLight-Firmware</b> (z. B. DSD TECH SH-C31x, CANable 2.0), "
                    "oben „USB-CAN (candleLight)“. Er heißt überall <b>can0</b>."],
    ["OBD-Kabel", "Pin 6 = CAN-High, Pin 14 = CAN-Low, Pin 5 = Masse."],
    ["Fahrzeug", "VW, Audi, Seat, Škoda mit CAN-Diagnose (etwa ab 2004)."],
], [40, 130])
h2("CAN-Adapter oder ELM327?")
p("Ein günstiger <b>ELM327</b>-Adapter (USB, Bluetooth, WLAN) geht auch, kann aber deutlich weniger. "
  "Für ältere VW wie den Golf 6 führt am CAN-Adapter kein Weg vorbei.")
tabelle(["Funktion", "CAN-Adapter", "ELM327"], [
    ["OBD-II, Schnell-Check, Batterietest", "ja", "ja"],
    ["UDS-Steuergeräte (Fehler, Codierung, Service …)", "ja", "nur bekannte Geräte"],
    ["Alle Steuergeräte automatisch finden", "ja", "nur OBD-Adressen"],
    ["TP 2.0: Messwertblöcke, Favoriten, Motor-Checks, Grundeinstellung", "ja", "nein"],
    ["CAN-Mitschnitt, Auto-Erkennung", "ja", "nein"],
], [100, 30, 40])
klein("Beide Adapter sind am Golf 6 geprüft, der ELM327 nur lesend.")
h2("Weitere Anschlüsse")
p("<b>Ältere Steuergeräte hinter dem Gateway</b> (z. B. ABS und Lenkhilfe im Polo 6R) hängen an einer "
  "K-Leitung, die das Gateway über CAN durchreicht. Das erkennt ECUWerkbank beim Scan von selbst — "
  "dafür reicht der normale CAN-Adapter (am Polo 6R geprüft).")
tabelle(["Anschluss", "Wofür", "Einstellen"], [
    ["DoIP (Ethernet)", "Neuere Autos mit Diagnose über Netzwerk (etwa ab Golf 8). Braucht ein DoIP-Kabel "
                        "(OBD auf Netzwerkstecker).", "Verbindung → Transport „DoIP“ und IP-Adresse des Autos"],
    ["CAN FD", "Neuere Steuergeräte mit schnellerem CAN. Nur wenn der Adapter CAN FD kann.",
               "Adapter mit <font face='DV-M'>fd on</font> einrichten, dann <font face='DV-M'>VAG_CANFD=1</font>"],
    ["K-Leitung (KKL-Kabel)", "Sehr alte VW (vor etwa 2004) mit KW1281. Bisher im Terminal: Kennung, Fehler, "
                              "Messwertgruppen.", "<font face='DV-M'>ecu-werkbank kline --port /dev/ttyUSB0 --adresse 0x01</font>"],
    ["J2534-Adapter", "Nur unter <b>Windows</b>: Adapter mit J2534-Treiber (64 Bit).",
                      "Verbindung → Transport „J2534-Adapter“"],
], [35, 80, 55])
h2("Welcher Anschluss? Automatisch erkennen (neu in 1.2)")
p("Mehrere Adapter dürfen gleichzeitig stecken, auch über einen <b>USB-Hub</b>: CAN-Adapter, KKL-Kabel und "
  "ein USB-Ethernet-Adapter für DoIP. CAN und DoIP liegen in der OBD-Buchse auf verschiedenen Pins. Mit dem Auto "
  "spricht trotzdem immer nur <b>eine</b> Verbindung.")
liste(
    "<b>🔎</b> neben der Verbindungsart sucht gleichzeitig über alle CAN-Adapter und über jede Netzwerkkarte nach "
    "einem DoIP-Gateway — nur lesend — und stellt die Verbindungsart selbst ein. Antworten beide, wird DoIP genommen.",
    "Ist ein <b>CAN-Adapter</b> oder <b>DoIP</b> gewählt, macht die Fahrzeug-Erkennung das beim Start und nach dem "
    "Einstecken von selbst — auch wenn der CAN-Adapter nach dem Umstecken <b>can1</b> statt can0 heißt.",
    "Das Fenster <b>🔌 Verbindung</b> listet alle <b>angesteckten Adapter</b> mit Ampel: CAN-Schnittstellen, "
    "serielle Adapter (FTDI/KKL, ELM327 — mit festem Namen unter <font face='DV-M'>/dev/serial/by-id</font>) und "
    "Netzwerkkarten mit IP-Adresse. Fehlt etwas, steht dort, was zu tun ist.",
)
klein("Für DoIP braucht der USB-Ethernet-Adapter eine Adresse: in den Netzwerkeinstellungen für diese Karte "
      "„Nur Link-Local“ wählen (ohne sudo). Im Terminal: <font face='DV-M'>ecu-werkbank erkennen</font>, "
      "<font face='DV-M'>ecu-werkbank adapter</font>, oder bei jedem Befehl <font face='DV-M'>-t auto</font>.")
h2("Installieren")
p("Am einfachsten: das fertige Paket von <b>GitHub → Releases</b> laden (github.com/dflow81/ecu-werkbank). "
  "Linux: .deb oder AppImage. Windows: ZIP entpacken und <b>ecu-werkbank-gui.exe</b> starten. macOS: ZIP entpacken, "
  "beim ersten Start Rechtsklick → „Öffnen“. Neue Versionen meldet das Programm danach selbst: oben erscheint eine "
  "Leiste mit <b>„⬇ Jetzt aktualisieren“</b> (die Datei wird vor dem Einspielen geprüft).")
p("Oder unter Linux selbst bauen und für deinen Benutzer installieren (ohne sudo):")
code("cargo build --release", "./packaging/install.sh")
p("Danach steht <b>ECUWerkbank</b> im Startmenü. Optional richtet <font face='DV-M'>./packaging/install.sh --can</font> "
  "den Adapter so ein, dass er beim Einstecken automatisch bereit ist (fragt einmal nach dem Passwort).")

# ---------------------------------------------------------------- 3
h1("3  Adapter anschließen")
schritte(
    "Adapter in den Laptop stecken, Kabel an die OBD-Buchse (beim Golf links unter dem Lenkrad).",
    "<b>Zündung einschalten.</b> Den Motor brauchst du nur für Live-Werte, Gemisch- und Batterietest.",
    "Wenn du <font face='DV-M'>install.sh --can</font> nicht genutzt hast, den Adapter einschalten:",
)
code("sudo ip link set can0 type can bitrate 500000", "sudo ip link set can0 up")
klein("Unter Windows und macOS entfällt das: ECUWerkbank schaltet den Adapter selbst ein (500 kbit/s). "
      "Windows: Erkennt Windows den Adapter nicht, einmal mit dem Programm Zadig den Treiber „WinUSB“ zuweisen.")
p("In der GUI oben auf <b>Verbindung</b> klicken. Der Verbindungs-Assistent prüft Adapter, Bitrate und ob ein "
  "Steuergerät antwortet, und sagt dir, was zu tun ist. Darunter stehen alle angesteckten Adapter mit Ampel "
  "(Kapitel 2).")
kasten("Adapter DSD TECH SH-C31x startet im Update-Modus",
       "Manchmal meldet sich dieser Adapter nach dem Einstecken als „STM Device in DFU Mode“ "
       "(<font face='DV-M'>lsusb</font>). Dann gibt es kein can0. So holst du ihn zurück:"
       "<br/><font face='DV-M'>sudo dfu-util -a 0 -s 0x08000000:leave</font><br/>"
       "Etwa 2 Sekunden warten und dann die beiden <font face='DV-M'>ip link</font>-Befehle von oben.", GELB)

# ---------------------------------------------------------------- 4
h1("4  Die Oberfläche")
p("Ganz oben stehen immer: die <b>Verbindungsart</b> (echter Adapter oder Simulation), das <b>aktive Fahrzeug</b>, "
  "die Knöpfe <b>Verbindung</b>, <b>Schnell-Check</b>, <b>Fehler-PDF</b>, die Sprache, der Schalter Hell/Dunkel "
  "sowie Name und Stufe des angemeldeten Kontos mit <b>Benutzer wechseln</b>. "
  "Darunter die fünf Bereiche:")
tabelle(["Bereich", "Unterseiten"], [
    ["Start", "Fahrzeug auf einen Blick"],
    ["Diagnose", "Steuergeräte · Ältere Steuergeräte (TP 2.0) · OBD-II · Codierung · "
                 "Prüfen &amp; Fehlersuche · Sicherheit &amp; Assistenz · Andere Marken"],
    ["Messen", "Live-Grafik · Batterie · Motor-Checks · Fahrt-Rekorder; bei Dieseln Zielbereich und Partikelfilter"],
    ["Fahrzeug", "Fahrzeuge &amp; Wartung · Service-Anzeige · Historie &amp; Trends · Softwarestände · "
                 "Codier-Sicherung · Nachrüstung"],
    ["Werkzeuge", "Testlauf · CAN-Monitor · Skripte · Mitschnitt &amp; Lernhilfe · Fahrzeug-Datenbank · "
                  "Fehlerbilder &amp; Referenz · Experten: Routine &amp; Stellglied (UDS)"],
], [32, 138])
h2("Sprache")
p("Oben rechts wählst du die Sprache (Feld mit der Weltkugel). Eingebaut sind Deutsch und Englisch. Eine weitere Sprache legst du "
  "im selben Menü mit <b>„Eigene Sprache…“</b> an: Kürzel eingeben (z. B. fr), „Vorlage schreiben“. Die Datei "
  "im Datenordner (Unterordner <font face='DV-M'>sprachen</font>) enthält alle Texte, rechts trägst du die "
  "Übersetzung ein. Leere Zeilen bleiben deutsch. Beim nächsten Start steht die Sprache zur Wahl.")
h2("Ohne Auto ausprobieren")
p("Oben bei der Verbindungsart <b>Demo-Fahrzeug</b> wählen. Daneben kannst du das Modell wählen: "
  "„Demo-Fahrzeug“ (frei erfunden) oder <b>„Golf 6 (2010, nachgebaut)“</b> — ein Nachbau eines echten Golf 6 "
  "mit denselben 17 Steuergeräten und Fehlern. Alle Bilder in diesem Handbuch stammen aus dieser Simulation "
  "(Beispielfahrzeug M-AB 123, erfundene Fahrgestellnummer).")
p("<b>„Polo 6R (2013, aus Mitschnitt)“</b> antwortet wie ein echter Polo 6R bei einer Aufnahme (anonymisiert). "
  "Mit <b>„Aufnahme laden…“</b> wird jeder eigene Mitschnitt zum Auto — die <font face='DV-M'>mitschnitt.log</font>, "
  "der Ordner oder das ZIP eines Diagnose-Pakets. Es antwortet, wie das Auto bei der Aufnahme geantwortet hat; "
  "was dort nie gefragt wurde, bekommt die übliche Ablehnung des Steuergeräts. Im Terminal: "
  "<font face='DV-M'>-t polo6r</font> bzw. <font face='DV-M'>-t aufnahme:&lt;Datei&gt;</font>.")
h2("Benutzer und Stufen")
p("Mehrere Personen können ECUWerkbank an einem PC nutzen. Beim Start wählst du deinen Namen (mit PIN, wenn das "
  "Konto eine hat). Beim allerersten Start legst du das erste Konto an: Es hat die Stufe <b>Codieren</b>, eine PIN "
  "(mindestens 4 Zeichen) und darf Konten verwalten.")
tabelle(["Stufe", "Was sie erlaubt"], [
    ["Lesen &amp; Werkstatt", "Alles lesen und messen, Fehler löschen, Service-Anzeige zurückstellen, Stellglieddiagnose "
                              "und Grundeinstellung aus der Datenbank"],
    ["Codieren", "Zusätzlich Codieren, Anpassen, Sicherungen zurückschreiben, Steuergeräte-Login, Speicher lesen, "
                 "Steuergerät neu starten, Service-Rückstellung anlernen und der freie Bereich „Experten: Routine &amp; "
                 "Stellglied“. Braucht eine PIN."],
    ["Flashen", "Zusätzlich Steuergeräte neu beschreiben (Kapitel 14). Braucht eine PIN."],
], [32, 138])
p("Knöpfe, für die deine Stufe nicht reicht, sind ausgegraut; der Hinweis daran nennt die nötige Stufe. Am "
  "Demo-Fahrzeug und an virtuellem CAN ist alles erlaubt, auch „Flashen“; oben rechts steht dann „Simulation“. "
  "Virtuelles CAN erkennt ECUWerkbank am Namen: jedes Interface, das mit <font face='DV-M'>vcan</font> beginnt — ein "
  "echter Adapter darf nie so heißen.")
p("<b>Verwalten:</b> Wer den Haken „Verwalten“ hat, sieht unter Werkzeuge die Seite <b>Benutzer</b>: Konten anlegen "
  "und löschen, Stufe und PIN ändern, die Leerlaufzeit einstellen. Wer verwaltet, braucht eine PIN, und ein Verwalter "
  "bleibt immer übrig. Solange ein Eingriff läuft (z. B. ein Stellglied), lässt sich der Benutzer nicht wechseln.")
p("<b>Leerlauf:</b> Nach 15 Minuten ohne Eingabe (einstellbar) gilt nur noch „Lesen &amp; Werkstatt“. Oben rechts "
  "erscheint dann 🔓; mit der PIN ist die Stufe sofort zurück. Ab dem dritten falschen PIN in Folge "
  "wartet die Eingabe kurz (5 Sekunden, dann jeweils doppelt so lange, höchstens 5 Minuten). Während ein Schreibvorgang läuft, wird nie "
  "zurückgestuft.")
p("<b>Eingriffsprotokoll:</b> Jeder Schreibvorgang am Auto — wer, wann, welches Steuergerät, alter und neuer Wert, "
  "Ergebnis — und jeder gesperrte Versuch wird im Fahrzeugordner festgehalten (<font face='DV-M'>eingriffe.jsonl</font>, "
  "es wird nur ergänzt). Du siehst es unter Historie &amp; Trends, im Reparaturbericht (Eingriffe zwischen Vorher- und "
  "Nachher-Scan) und in der Fahrzeugakte. Lässt sich das Protokoll nicht schreiben, schreibt ECUWerkbank auch nicht "
  "ans Auto. Was an der Simulation passiert, wird nicht protokolliert.")
kasten("PIN vergessen?",
       "Ein anderer Verwalter setzt unter Werkzeuge → Benutzer eine neue PIN. Gibt es keinen, die Datei "
       "<font face='DV-M'>benutzer.toml</font> im Datenordner löschen (Kapitel 9, „Wo liegen die Dateien?“) und beim "
       "nächsten Start neu einrichten. Fahrzeuge, Scans und Protokolle bleiben dabei erhalten.", GELB)

# ---------------------------------------------------------------- 5
h1("5  Startseite: Fahrzeug auf einen Blick")
bild("start", "Startseite mit dem Beispiel-Golf: vier Karten, Steuergeräte mit Fehlern, offene Wartung "
              "und Fehler-Übersicht.", 132)
liste(
    "<b>Kilometerstand</b> mit Datum und gefahrenen km pro Jahr.",
    "<b>Fehler gespeichert</b> — und ob es mehr oder weniger sind als beim Scan davor.",
    "<b>Letzter Scan</b> und <b>nächste Wartung</b> (gelb = bald fällig).",
    "<b>Steuergeräte mit Fehlern</b> — ein Klick öffnet das Steuergerät zum Lesen oder Löschen.",
    "<b>Fehler-Übersicht</b>: neu, weiterhin, behoben, und welche Fehler immer wiederkommen.",
)
p("Alles auf der Startseite kommt aus dem Fahrzeugordner. Dafür muss das Auto nicht angeschlossen sein. "
  "<b>Kilometerverlauf</b> und <b>Fehler je Scan</b> (ab zwei Scans) stehen unter Fahrzeug → Historie &amp; Trends.")
h2("Auto automatisch erkennen")
p("Oben neben der Adapter-Anzeige steht „kein Auto“. Steckst du den Adapter ans Auto und schaltest die Zündung "
  "ein, erscheint nach ein paar Sekunden ein Auto-Symbol mit dem Fahrzeug, und ECUWerkbank wählt es selbst aus. Gefragt wird "
  "nur lesend und nur, wenn gerade nichts anderes läuft. Ein Klick auf die Anzeige schaltet die Erkennung aus "
  "oder wieder an. Bei CAN-Adapter und DoIP stellt sie auch die Verbindungsart selbst um (Kapitel 2).")

# ---------------------------------------------------------------- 6
h1("6  Fehler lesen")
h2("Am schnellsten: Fehler-PDF")
p("Oben auf <b>Fehler-PDF</b> klicken. ECUWerkbank fragt alle Steuergeräte ab, speichert ein PDF im "
  "Fahrzeugordner und vergleicht mit dem letzten Scan. Beim ersten Mal sucht es alle Adressen ab (Golf 6: "
  "etwa 50 Sekunden). Danach kennt es die Steuergeräte des Autos und braucht nur noch etwa 20 Sekunden "
  "(<b>Schnell-Scan</b>). Mit dem Haken <b>Voll-Scan</b> wird wieder alles abgesucht — sinnvoll nach dem Einbau "
  "eines neuen Steuergeräts.")
bild("steuergeraete", "Diagnose → Steuergeräte: alle Steuergeräte aus dem letzten Scan mit Adresse, "
                      "Teilenummer und Fehlerzahl. Ein Klick liest die Fehler dieses Geräts live.", 140)
h2("Was die Angaben bedeuten")
tabelle(["Angabe", "Bedeutung"], [
    ["aktuell vorhanden", "Der Fehler besteht gerade."],
    ["sporadisch", "War da, ist gerade nicht vorhanden (z. B. Wackelkontakt)."],
    ["wird geprüft", "Noch nicht bestätigt."],
    ["Fehlerart 12 (TP 2.0)", "Nummer der Fehlerart; die Bedeutung legt VW fest."],
    ["Fehlerart 13: Unterbrechung", "Bei UDS-Steuergeräten genormt — ECUWerkbank schreibt sie als Klartext dazu."],
    ["Warnlampe an", "Der Fehler schaltet eine Kontrollleuchte ein."],
    ["NEU / weiterhin / BEHOBEN", "Vergleich mit dem letzten Scan, in dem das Steuergerät lesbar war."],
], [45, 125])
h2("Woher kommen die Fehlertexte?")
p("ECUWerkbank braucht dafür <b>keine Label-Dateien</b>. Es sucht in dieser Reihenfolge:")
schritte(
    "<b>Eigene Fehlertexte</b> — was du selbst eingetragen hast (Fahrzeug-Datenbank → „Eigene Texte“).",
    "<b>Fahrzeug-Datenbank</b> — eigene Labels und importierte Datenpakete (freiwillig, Kapitel 12).",
    "<b>Eingebaute Liste</b> der genormten OBD-Codes (Pxxxx) mit deutschen Texten.",
)
p("Beim Motor rechnet ECUWerkbank die 5-stellige Herstellernummer in den OBD-Code um. Beim Golf 6 ist zum Beispiel "
  "<b>08851 = P2293</b> (Hochdruck-Regelventil). Die übrigen Steuergeräte (Türen, Einparkhilfe …) melden "
  "herstellereigene Bauteil-Nummern wie 01627, für die es keine offene Liste gibt. Hier hilft ein eigener Text: "
  "Neben einem Code ohne Text steht ein <b>✏</b>-Knopf. Klicken, Text schreiben, Enter. Er erscheint danach "
  "überall, auch im PDF.")
p("Kennt die Fahrzeug-Datenbank mehr zu einem Fehler, steht darunter <b>ℹ Katalog: n Hinweis(e)</b> zum "
  "Aufklappen: Alternativtexte und — nur bei UDS-Steuergeräten und genau der gemeldeten Fehlerart — die "
  "passende Fehlerkombination. Das sind Hinweise zum Nachschlagen; am Fehler selbst ändert sich nichts.")
h2("Umgebungsbedingungen")
p("Zu vielen Fehlern speichert das Steuergerät, <b>wann und unter welchen Umständen</b> er aufgetreten ist: "
  "Kilometerstand, Datum und Uhrzeit, Häufigkeit, Verlernzähler und einige Messwerte. ECUWerkbank zeigt sie "
  "eingerückt unter dem Fehler, auch bei den älteren TP-2.0-Steuergeräten des Golf 6 (geprüft gegen ein Werkstattgerät).")
h2("Erfahrung aus deiner Historie")
p("Ist ein Fehler bei dir schon öfter aufgetreten, steht in der geführten Fehlersuche eine kleine "
  "<b>Statistik</b>: wie oft er da war, wie oft er wieder weg war, wie oft er wiederkam, und nach welcher "
  "Reparatur-Notiz er am häufigsten verschwunden ist. Sie entsteht nur aus deinen eigenen Scans.")
kasten("Gut zu wissen",
       "Antwortet ein Steuergerät nicht (z. B. Radio aus oder gerade beim Hochfahren), steht es als "
       "„nicht lesbar“ im Protokoll. Seine Fehler gelten dann <b>nicht</b> als behoben.")

# ---------------------------------------------------------------- 7
h1("7  Messen")
h2("Live-Werte (OBD-II)")
p("Diagnose → OBD-II zeigt Fahrgestellnummer, Motorkontrollleuchte, Readiness (Abgas-Tests) und Live-Werte. "
  "Haken bei den gewünschten Werten setzen und <b>Live</b> starten; mit „CSV aufzeichnen“ wird mitgeschrieben. "
  "Der Readiness-Assistent sagt dir, wie du offene Abgas-Tests durch Fahren abschließt.")
bild("obd", "Diagnose → OBD-II mit Readiness, Readiness-Assistent und Live-Werten.", 100)
h2("Messwertblöcke (TP 2.0)")
p("Ältere Steuergeräte liefern ihre Werte in <b>Messwertblöcken</b> mit bis zu 8 Feldern. Unter Diagnose → "
  "Ältere Steuergeräte (TP 2.0) <b>Steuergeräte suchen</b>, Adresse wählen (Motor = 0x01) und einen Block lesen — einmal "
  "oder fortlaufend (<b>Live</b>). <b>Alle Blöcke lesen</b> zeigt in einem Durchgang, welche Blöcke ein "
  "Steuergerät überhaupt hat. Mit der <b>🔍</b> neben einem Feld wird nur dieser eine Wert groß angezeigt "
  "(<b>Einzelmesswert</b>) und schneller aktualisiert — praktisch, wenn du beim Schrauben aus der Ferne hinschaust.")
bild("tp20", "Diagnose → Ältere Steuergeräte (TP 2.0): alle gefundenen TP-2.0-Steuergeräte mit Kennung und Fehlerzahl.", 96)
h2("Favoriten und eigene Namen")
p("Ohne Beschriftung zeigt ECUWerkbank nur die <b>Art</b> eines Werts, mit „~“ davor (z. B. „~Drehzahl“). Den "
  "richtigen Namen trägst du einmal selbst ein — mit dem <b>✏</b> neben dem Feld oder dem Blocknamen. Er gilt "
  "danach überall: Live-Werte, Testlauf, Rekorder und Kurven.")
p("Oft gebrauchte Blöcke merkst du dir mit dem <b>Stern</b> (☆ → ★) neben dem Blocknamen. Sie stehen dann als "
  "Leiste <b>★ Favoriten</b> über dem Block; ein Klick öffnet und liest den Block sofort. Entfernen mit ✖ oder "
  "nochmal dem Stern.")
bild("favoriten", "Messwertblock 2 des Motors mit eigenen Feldnamen und der Favoriten-Leiste darüber.", 120)
p("Alle eigenen Namen auf einen Blick — zum Ändern und Löschen — unter Werkzeuge → Fahrzeug-Datenbank → "
  "<b>Eigene Texte</b> → Eigene Messwert-Namen.")
bild("namen", "Werkzeuge → Fahrzeug-Datenbank → Eigene Texte: Liste aller gespeicherten Messwert-Namen.", 80)
h2("Batterie- und Starttest")
schritte("Zündung an, Motor aus.", "Messen → Batterie → <b>Test starten</b>.",
         "Bei „JETZT MOTOR STARTEN“ den Motor starten und laufen lassen.")
bild("batterie", "Messen → Batterie: Spannungsverlauf beim Anlassen (Simulation).", 76)
tabelle(["Messpunkt", "Gut", "Gemessen am echten Golf 6 (29.10.2026)"], [
    ["Vor dem Start", "12,2–12,6 V", "11,7 V"],
    ["Tiefster Wert beim Anlassen", "über ca. 10 V", "<b>9,4 V — Batterie schwach</b>"],
    ["Nach dem Start", "13,5–14,5 V", "13,8 V — Lichtmaschine lädt"],
], [55, 40, 75])
p("Bricht die Spannung so stark ein, starten manche Steuergeräte (z. B. das Radio) neu. Sie antworten dann ein "
  "paar Sekunden lang nicht oder verspätet.")
h2("Live-Grafik und Armaturen")
p("Messen → <b>Live-Grafik</b> zeichnet beliebige Werte gleichzeitig auf: OBD-Werte, Messwertblöcke älterer "
  "Steuergeräte und UDS-Kennungen. Mit <b>🕓 Armaturen</b> werden daraus Rundinstrumente, große Zahlen oder "
  "Balken (Rechtsklick auf ein Instrument). Eine Zusammenstellung speicherst du als <b>Ansicht</b>. "
  "<b>⚠ Warnen bei Grenzwert</b> meldet Überschreitungen und zeichnet die 30 Sekunden davor und danach auf; "
  "<b>⏺ CSV aufzeichnen</b> schreibt alles mit.")
p("Messwertblöcke und UDS-Kennungen wählst du aus einer <b>Liste mit Namen und Suche</b> (▾ neben dem Feld). "
  "Die Namen kommen aus deinen eigenen Texten und aus der Fahrzeug-Datenbank; <b>Teilenummer lesen</b> holt sie "
  "für das gewählte Steuergerät. Hat ein Messwert mehrere Sollbereiche (z. B. je nach Betriebszustand), werden "
  "alle angezeigt; die Ampel bewertet nur, wenn genau ein Bereich mit passender Einheit gilt.")
p("<b>💾 Als MDF4</b> speichert die sichtbaren Kurven als <font face='DV-M'>.mf4</font> (ASAM MDF 4) — das "
  "Austauschformat vieler Mess- und Auswerteprogramme. Jede Kurve behält ihre eigenen Zeitpunkte, Name und "
  "Einheit. Eine CSV-Aufzeichnung wandelt <font face='DV-M'>ecu-werkbank csv-mdf fahrt.csv</font> um.")
bild("scope", "Messen → Live-Grafik mit einem Messwertblock des Motors (Simulation).", 120)
bild("armaturen", "Dieselben Werte als Armaturen.", 120)
h2("Probefahrt: Ereignisse markieren und Fahrten vergleichen")
p("Ruckelt das Auto oder geht eine Warnlampe an, drückst du während der Messung <b>📍 Ruckeln</b>, "
  "<b>📍 Warnlampe</b>, <b>📍 Lastwechsel</b> oder schreibst einen eigenen Text. Bei eingeschalteter Handy-Anzeige "
  "stehen dieselben Knöpfe auf dem Handy — praktisch für den Beifahrer. Grenzwert-Warnungen werden von selbst "
  "markiert. Die Marker kommen in die CSV (Spalte „Ereignis“) und erscheinen als senkrechte Linien in der Grafik "
  "und im PDF. Im Terminal markiert Enter (vorher Text tippen) bei <font face='DV-M'>obd-live</font> und "
  "<font face='DV-M'>kwp-block</font> mit <font face='DV-M'>--csv</font>.")
p("<b>🔀 Mit zweiter Fahrt vergleichen…</b> lädt zu einer geladenen Aufzeichnung eine zweite und legt beide so "
  "übereinander, dass das gewählte Ereignis bei t = 0 liegt — z. B. „Ruckeln“ vor und nach der Reparatur. Oben "
  "wählst du das Ereignis je Fahrt (oder den Beginn). Im Terminal: "
  "<font face='DV-M'>csv-vergleich vorher.csv nachher.csv --ereignis Ruckeln</font> schreibt ein PDF, in dem A "
  "und B im selben Diagramm stehen.")
bild("vergleich", "Fahrtvergleich: zwei Simulationsfahrten, am Marker „Ruckeln“ ausgerichtet.", 120)
h2("Live-Werte auf dem Handy (QR-Code)")
schritte("In der Live-Grafik die gewünschten Werte starten.",
         "Haken bei <b>📱 Handy-Anzeige</b> setzen — es öffnet sich ein Fenster mit einem QR-Code.",
         "Den QR-Code mit der <b>Handy-Kamera</b> scannen und den Link öffnen. Die Werte laufen im Browser mit.")
bild("handy-qr", "Live-Grafik mit eingeschalteter Handy-Anzeige und QR-Code zum Scannen.", 120)
bild("handy", "So sieht die Handy-Anzeige im Browser des Handys aus.", 140)
kasten("Gut zu wissen",
       "Handy und Laptop müssen im <b>gleichen WLAN</b> sein — im Auto am einfachsten über den Hotspot des Handys. "
       "Ist die Firewall ufw aktiv, einmal freigeben: <font name='DV-M'>sudo ufw allow from 192.168.0.0/16 to any "
       "port 8088 proto tcp</font>. Das Handy kann nur ansehen, nichts steuern. Die Adresse enthält einen geheimen "
       "Schlüssel — den QR-Code nicht weitergeben.")

# ---------------------------------------------------------------- 8
story.append(PageBreak())
h1("8  Prüfen und Fehlersuche")
bild("diagnose", "Diagnose → Prüfen &amp; Fehlersuche: Gebrauchtwagen-Check, geführte Fehlersuche, "
                 "Reparatur-Modus, Abgas-Prüfergebnisse und Gemisch-Assistent.", 150)
h2("Gemisch-Assistent")
p("Findet Falschluft oder Probleme mit dem Kraftstoffdruck. Motor <b>betriebswarm</b> (über 80 °C), alle Verbraucher "
  "aus, Auto steht. Phase 1: 20 Sekunden Leerlauf. Phase 2: 20 Sekunden etwa 2500 1/min halten — der "
  "Assistent zeigt „mehr Gas“ oder „weniger Gas“. Danach erscheint die wahrscheinliche Ursache.")
h2("Abgas-Prüfergebnisse (Mode 06)")
p("Zeigt, wie knapp Katalysator, Lambdasonden und Zündung an ihren Grenzen liegen — bevor die Motorleuchte "
  "angeht. „Reserve“ heißt: so weit ist der Wert noch von der Grenze weg.")
h2("Gebrauchtwagen-Check")
p("Ein Durchgang: alle Steuergeräte, Fehler, wann zuletzt gelöscht, Fahrgestellnummern in allen Steuergeräten, "
  "Readiness, Abgas-Tests, Batterie und Kilometerstand aus allen Quellen. Ergebnis als PDF „Kaufberatung“. "
  "Mit <b>Aus letztem Scan</b> geht das auch ohne Auto.")
h2("Reparatur-Modus")
p("Vorher-Stand sichern → reparieren → Fehler löschen → Probefahrt → nachher prüfen. Das PDF zeigt, was "
  "behoben ist und was noch da ist. War ein Steuergerät nachher nicht lesbar, stehen seine Fehler unter "
  "„nicht nachgeprüft“ — der Bericht sagt dann nie „alle Fehler behoben“.")
p("Löschen und Vergleich gehen nur, wenn die Fahrgestellnummer des angeschlossenen Autos zum Vorher-Stand passt. "
  "Der Reparaturfall bleibt im Fahrzeugordner gespeichert: Nach einem Neustart oder am nächsten Tag geht es "
  "an derselben Stelle weiter, Probefahrten lassen sich mit Notiz eintragen, und der Bericht zeigt den ganzen "
  "Ablauf. Ein fortgesetzter Fall gibt keine Freigabe — jede Aktion am Auto prüft die VIN neu. Ist die VIN nicht lesbar, gibt es den Bericht "
  "nur mit dem Haken <b>ohne VIN</b> (Terminal: <font face='DV-M'>--ohne-vin</font>); er ist dann als "
  "„nicht bestätigt“ gekennzeichnet. Löschen bleibt ohne VIN gesperrt.")

# ---------------------------------------------------------------- 9
h1("9  Fahrzeug, Wartung und Verlauf")
h2("Fahrzeuge &amp; Wartung")
p("Jedes Auto hat einen eigenen Ordner, benannt nach der Fahrgestellnummer. Ein Kennzeichen hilft beim Finden. "
  "Scans werden automatisch dem richtigen Auto zugeordnet — so bleiben z. B. dein Auto und das deines Partners "
  "sauber getrennt.")
bild("fahrzeuge", "Fahrzeug → Fahrzeuge &amp; Wartung: Angaben, Kilometerstand, Wartungsplan mit Ampel "
                  "und Inhalt des Fahrzeugordners.", 145)
liste(
    "<b>Vorlage</b> legt die üblichen Posten an (Öl, Filter, Kerzen, Bremsflüssigkeit, Zahnriemen, HU/AU).",
    "Bei jedem Posten <b>heute erledigt</b> klicken — ECUWerkbank rechnet aus, wann er wieder fällig ist. "
    "Gelb = bald fällig, rot = überfällig. Beim Programmstart erscheint ein Hinweis, wenn etwas fällig ist.",
    "<b>Fahrzeugakte (PDF)</b> und <b>ZIP-Sicherung</b> des ganzen Ordners.",
)
h2("Firmenkopf und Logo für Berichte")
p("Für Werkstätten: unter Fahrzeug → Fahrzeuge &amp; Wartung → <b>Firmenkopf für Berichte</b> Name, Anschrift, "
  "Telefon, E-Mail und eine Zusatzzeile eintragen, mit <b>🖼 Logo wählen…</b> ein Firmenlogo (PNG oder JPG) "
  "hinzufügen und speichern. Der Firmenkopf steht dann oben auf jeder Seite aller PDF-Berichte — auf Seite 1 "
  "rechts im Titelbalken mit dem Logo.")
p("Große Logos verkleinert ECUWerkbank beim Übernehmen selbst (höchstens 800 × 400 Pixel). Ein PNG mit "
  "<b>durchsichtigem Hintergrund</b> steht direkt auf dem Titelbalken. Mit der <b>Hausfarbe</b> bekommen "
  "Titelbalken, Überschriften und Tabellenstreifen aller Berichte deine Farbe: Farbwähler mit Vorschau, "
  "<b>🎨 aus dem Logo</b> übernimmt die kräftigste Farbe des Logos, <b>↺ Standard</b> stellt das Blau wieder her. "
  "Bei heller Farbe wird die Schrift im Balken automatisch dunkel. Die Ampelfarben bleiben immer gleich.")
p("Im selben Abschnitt steht der <b>Werkstattcode</b> (Betriebsnummer/Importeur/Gerätenummer, z. B. 12345/123/12345). "
  "Ihn schickt ECUWerkbank beim Codieren und Anpassen mit, so wie ein Werkstattgerät. Viele Steuergeräte "
  "(z. B. das Bordnetz im Golf 6) lehnen ohne ihn ab — ohne eingetragenen Werkstattcode schreibt ECUWerkbank "
  "deshalb nicht. In Berichten erscheint er nicht.")
bild("bericht", "Fehlerspeicher-Protokoll (PDF) mit Firmenkopf und Logo (Beispieldaten).", 150)
h2("Alle PDF-Berichte im Überblick")
p("ECUWerkbank schreibt diese Berichte als PDF in den Ordner <i>berichte</i> des Fahrzeugs. Alle haben "
  "denselben Aufbau: Titelbalken mit Firmenkopf, Fahrzeugangaben, dann der Inhalt. Die Bilder zeigen jeweils "
  "die erste Seite mit den Beispieldaten der Simulation.")
tabelle(["Bericht", "Wo erstellen", "Inhalt"],
        [["Fehlerspeicher-Protokoll", "Diagnose → Steuergeräte, „Als PDF speichern“", "alle Steuergeräte, Fehler mit Umgebungsdaten, Vergleich mit dem letzten Scan"],
         ["Gebrauchtwagen-Check", "Diagnose → Prüfen &amp; Fehlersuche", "Ampel-Urteil, Prüfpunkte, km-Stände, Readiness, Abgas-Prüfwerte"],
         ["Fahrzeugakte", "Fahrzeug → Fahrzeuge &amp; Wartung", "Wartung, Teile, Kosten, Verlauf aller Scans, Softwarestände"],
         ["Messwert-Aufzeichnung", "Messen → Live-Grafik, „Als PDF“", "Tabelle min/max/Mittel und Diagramm jeder Kurve"],
         ["Reparaturbericht", "Diagnose → Prüfen &amp; Fehlersuche, Reparatur-Modus", "vorher/nachher, erledigte und noch offene Fehler"],
         ["Nachrüstprotokoll", "Fahrzeug → Nachrüstung", "was sich durch den Einbau geändert hat"],
         ["Ersatzteil-Pass", "Fahrzeug → Codier-Sicherung, Notfall-Sicherung", "Teilenummern, Software, Codierung aller Steuergeräte"]],
        [36, 60, 74])


def bilder_paar(links, rechts):
    """Zwei PDF-Seiten nebeneinander: je (name, unterschrift)."""
    from PIL import Image as PILImage
    zellen = []
    for name, text in (links, rechts):
        if not name:
            zellen.append("")
            continue
        pfad = BILDER / f"{name}.png"
        w, h = PILImage.open(pfad).size
        breite = 80 * mm
        img = Image(str(pfad), width=breite, height=breite * h / w)
        innen = Table([[img]], colWidths=[breite + 2])
        innen.setStyle(TableStyle([("BOX", (0, 0), (-1, -1), 0.6, colors.HexColor("#999999")),
                                   ("LEFTPADDING", (0, 0), (-1, -1), 0), ("RIGHTPADDING", (0, 0), (-1, -1), 0),
                                   ("TOPPADDING", (0, 0), (-1, -1), 0), ("BOTTOMPADDING", (0, 0), (-1, -1), 0)]))
        zellen.append([innen, Paragraph(text, S["klein"])])
    t = Table([zellen], colWidths=[85 * mm, 85 * mm])
    t.setStyle(TableStyle([("VALIGN", (0, 0), (-1, -1), "TOP"),
                           ("LEFTPADDING", (0, 0), (-1, -1), 0), ("RIGHTPADDING", (0, 0), (-1, -1), 0)]))
    story.append(KeepTogether([Spacer(1, 4), t]))
    story.append(Spacer(1, 6))


bilder_paar(("pdf-kaufcheck", "Gebrauchtwagen-Check"), ("pdf-fahrzeugakte", "Fahrzeugakte"))
bilder_paar(("pdf-messwerte", "Messwert-Aufzeichnung (CSV aus der Live-Grafik)"), ("pdf-reparaturbericht", "Reparaturbericht"))
bilder_paar(("pdf-nachruestung", "Nachrüstprotokoll"), ("pdf-ersatzteilpass", "Ersatzteil-Pass aus der Notfall-Sicherung"))
h2("Kilometerstand")
p("Der Scan liest den Kilometerstand selbst. Beim Golf 6 gibt ihn das Kombiinstrument nur "
  "<b>auf 10 km abgerundet</b> heraus (Tacho 242 488 km → 242 480 km). Den genauen Wert kannst du von Hand "
  "eintragen — oder mit <b>Genau aus dem Kombi lesen</b> einmal die Stelle suchen lassen, an der das Kombi ihn "
  "km-genau führt (nur lesen). Ein späterer Scan überschreibt den Stand nur, wenn er höher ist.")
h2("Service-Anzeige (Inspektion / Ölwechsel)")
bild("service", "Fahrzeug → Service-Anzeige: Anleitung für die Rückstellung mit den Tasten und das "
                "einmalige Einrichten.", 130)
p("Die Seite liest aus dem Kombi, in wie vielen km und Tagen Inspektion und Ölwechsel fällig sind. "
  "Überfällige Werte sind rot, bald fällige (unter 1000 km oder 30 Tage) gelb.")
p("VW veröffentlicht nicht, unter welchen Kennungen das Kombi diese Werte speichert. ECUWerkbank lernt sie deshalb "
  "<b>einmal je Fahrzeug</b> — am besten beim nächsten Ölwechsel:")
schritte(
    "Zündung an. „Rückstellung einrichten“ aufklappen, <b>Stand „vorher“ merken</b> (liest etwa eine Minute, nur lesen).",
    "Den Service ganz normal <b>mit den Tasten am Kombi</b> zurückstellen (Anleitung steht auf der Seite).",
    "<b>Stand „nachher“ merken</b>, dann <b>Vergleichen</b>.",
    "ECUWerkbank zeigt die Kennungen, die sich geändert haben, und schlägt vor, was sie bedeuten. Mit der Anzeige "
    "im Kombi vergleichen, dann <b>Ins Fahrzeug übernehmen</b>.",
)
p("Danach kann ECUWerkbank den Service selbst zurückstellen: Haken setzen, <b>Service zurückstellen</b>. "
  "Vorher werden die alten Werte gesichert, danach nachgelesen; der Ölwechsel wird im Wartungsplan als "
  "erledigt eingetragen (abschaltbar). <b>Letzte Rückstellung rückgängig</b> schreibt die gesicherten Werte "
  "zurück. Verlangt das Kombi eine Anmeldung, bricht ECUWerkbank ab — dann bleibt der Weg über die Tasten.")
h2("Historie &amp; Trends")
bild("historie", "Fahrzeug → Historie &amp; Trends: Kilometer- und Fehlerverlauf, alle Scans mit Datum, km und "
                 "Fehlerzahl, Vergleich zweier Scans.", 110)
p("Unter dem gewählten Scan steht seine <b>Abdeckung</b>: wie viele Steuergeräte gelesen wurden, bei welchen "
  "der Fehlerspeicher nicht lesbar war und welche bekannten Steuergeräte gar nicht geantwortet haben. "
  "<b>🔁 Offene erneut prüfen</b> fragt nur diese Geräte noch einmal ab und ergänzt den Scan; dazu entsteht ein "
  "neues PDF. Vorher prüft ECUWerkbank die Fahrgestellnummer — an einem anderen Auto wird nichts ergänzt. "
  "Im Terminal: <font face='DV-M'>report --nachholen</font>.")
p("Darunter, als eigener Befund, die <b>📚 Datenabdeckung</b>: welche Messwertfelder, Anpassungskanäle und "
  "Codierbeschreibungen die Datenbank für jedes Steuergerät dieses Scans kennt, mit Quelle. Geräte ohne "
  "Teilenummer oder Adresse und mehrdeutige Zuordnungen werden benannt. Im Terminal: "
  "<font face='DV-M'>-f &lt;Fahrzeug&gt; datenabdeckung</font>.")
p("Fehlen dort Namen, speichert <b>📤 Labelauftrag exportieren …</b> einen <b>Labelauftrag</b> für einen separaten "
  "Konverter: eine kleine TOML-Datei mit den eindeutig identifizierten Steuergeräten (Teilenummer mit Index und "
  "belegte Diagnoseadresse) und den fehlenden Kategorien. Sie enthält keine Fahrgestellnummer, kein Kennzeichen "
  "und keine Notizen. Geräte mit nur angenommener TP-2.0-Adresse oder mehrdeutiger Zuordnung werden mit Grund "
  "übersprungen. Das Datenpaket, das der Konverter schreibt, kommt danach über die normale Import-Vorschau "
  "(Kapitel 12). Im Terminal: <font face='DV-M'>datenabdeckung --labelauftrag auftrag.toml</font>, einzelne "
  "Geräte mit <font face='DV-M'>--adresse 19</font>.")
p("<b>🕶 Anonym teilen</b> macht aus dem Scan einen Text für Forum oder Support: Die laufende Nummer der "
  "Fahrgestellnummer, Kennzeichen, Notizen, Seriennummern, Werkstattdaten und Benutzernamen in Pfaden werden "
  "ersetzt; Teilenummern, Fehlercodes und Messwerte bleiben. Das Fenster zeigt vorher, was ersetzt wird. "
  "<b>Andere Textdatei</b> bereinigt genauso ein Protokoll oder eine CSV-Aufzeichnung. "
  "Im Terminal: <font face='DV-M'>anonym</font>.")
h2("Softwarestände und Codier-Sicherung")
p("<b>Softwarestände</b> listet Teilenummer, Software- und Hardwarestand jedes Steuergeräts und vergleicht mit "
  "dem letzten Mal — so siehst du, ob in der Werkstatt etwas getauscht oder neu programmiert wurde.")
bild("software", "Fahrzeug → Softwarestände.", 72)
p("<b>Codier-Sicherung</b> speichert die Codierung aller Steuergeräte und vergleicht zwei Sicherungen. Vor jeder "
  "Änderung am Auto: erst sichern. Einzelne Steuergeräte lassen sich daraus zurückschreiben. "
  "<b>🔀 Ganze Konfiguration vergleichen</b> stellt Codierung, Anpassungen und Softwarestand eines Steuergeräts "
  "aus zwei Sicherungen nebeneinander und zeigt nur, was sich unterscheidet.")
bild("sicherung", "Fahrzeug → Codier-Sicherung: Sicherungen vergleichen und einzeln zurückschreiben.", 145)
h2("Wo liegen die Dateien?")
p("Seit Version 0.4 liegen alle Angaben, Scans, Sicherungen und Einstellungen in <b>einer Datei</b>, der "
  "Fahrzeug-Datenbank. Nur Dokumente (PDF, CSV-Aufzeichnungen, Mitschnitte) bleiben einzelne Dateien in den "
  "Fahrzeugordnern.")
code("~/.local/share/ecu-werkbank/",
     "    fahrzeugdaten.sqlite   Fahrzeuge, Scans, Sicherungen, eigene Labels und Texte",
     "    benutzer.toml          Konten und Stufen (PIN nur als Prüfwert)",
     "    fahrzeuge/<Fahrgestellnummer>/berichte/   PDFs und Protokolle",
     "    fahrzeuge/<Fahrgestellnummer>/eingriffe.jsonl   Eingriffsprotokoll",
     "    vor-datenbank/         die Dateien von vor Version 0.4 (nur zur Sicherheit)")
p("Fahrzeug → Fahrzeuge &amp; Wartung → <b>Datensicherung</b> schreibt alles als ZIP mit lesbaren Dateien, z. B. "
  "auf einen USB-Stick, und spielt es auch zurück. <b>🔍 Sicherung ansehen</b> zeigt vorher je Fahrzeug, ob es hier "
  "neu, gleich oder anders ist; einzelne Fahrzeuge lassen sich gezielt einspielen oder erst in einen eigenen Ordner "
  "legen. Vorhandene Dateien bleiben beim Einspielen immer unverändert. Für den <b>Umzug auf einen neuen Rechner</b> "
  "lassen sich auch einzelne Diagnosequellen übernehmen (Kataloge, Pakete): Die Ansicht zeigt je Quelle, ob sie "
  "neu, gleich oder ein Konflikt ist; Herkunft, Lizenz und „nur lokal“ bleiben erhalten, ersetzt wird nur mit "
  "<b>⇄ ersetzen</b>.")

# ---------------------------------------------------------------- 10
h1("10  Testlauf und Sicherheit &amp; Assistenz")
h2("Testlauf")
p("Werkzeuge → Testlauf fragt in einem Durchgang alles Wichtige ab und schreibt ein Protokoll mit Rohdaten: "
  "Verbindung, Fahrgestellnummer, alle Steuergeräte mit Fehlerspeicher, Messwertblöcke 1–30 des Motors und den "
  "Kilometerstand im Kombi. Den Tachostand eintragen, dann vergleicht ECUWerkbank ihn mit dem Kombi. "
  "Der Testlauf liest nur und dauert etwa eine Minute.")
bild("testlauf", "Werkzeuge → Testlauf.", 45)
h2("Diagnose-Paket für später")
p("Unter dem Testlauf: <b>📦 Diagnose-Paket</b> sammelt am Auto ohne Internet alles für eine spätere Auswertung "
  "ein — nur lesen: Scan mit PDF, Verbauliste, OBD, Softwarestände, Codierung und mit dem CAN-Adapter den ganzen "
  "CAN-Verkehr als Mitschnitt, dazu ein Protokoll mit Uhrzeit je Schritt. <b>Gründlich</b> liest zusätzlich je "
  "Steuergerät alle Kennungen und Messwertblöcke (20–60 Minuten). Eine <b>Auftragsdatei</b> bringt gezielte "
  "Abfragen und Anweisungen mit („jetzt im Werkstattgerät die Verbauliste öffnen“); ein schreibender Dienst darin "
  "wird vor dem Start abgelehnt. Ergebnis: Ordner und ZIP unter <font face='DV-M'>diagnosepakete/</font>. "
  "Terminal: <font face='DV-M'>ecu-werkbank paket --gruendlich --auftrag auftrag.toml --km …</font>.")
h2("Sicherheit &amp; Assistenz")
p("Fasst Airbag, ABS/ESP, Lenkung, Einparkhilfe und Assistenzsysteme mit ihren Fehlern zusammen — nur lesend. "
  "Arbeiten an Airbag-Systemen gehören in die Fachwerkstatt.")
bild("sicherheit", "Diagnose → Sicherheit &amp; Assistenz.", 60)

# ---------------------------------------------------------------- 11
story.append(PageBreak())
h1("11  Werkzeuge und Nachschlagen")
p("Diese Seiten helfen beim Verstehen und Untersuchen, ohne etwas am Auto zu ändern.")
h2("CAN-Monitor")
p("Werkzeuge → <b>CAN-Monitor</b> zeigt live alle Botschaften auf dem Bus: je CAN-ID die Daten, wie oft sie "
  "kommen und welche Bits sich ändern. Es wird nur zugehört, nichts gesendet. Zum Finden eines Signals erst "
  "<b>Rauschen merken</b>, dann am Auto etwas betätigen (Blinker, Fenster) — hervorgehoben bleiben nur die Bits, "
  "die sich dadurch ändern. Namen und Signale kommen aus der Fahrzeug-Datenbank (importierte DBC-Dateien) oder "
  "aus einer eigenen DBC-Datei. Braucht den CAN-Adapter; am Golf 6 kommt am OBD-Stecker meist nur der "
  "Diagnose-Verkehr an.")
bild("canmonitor", "Werkzeuge → CAN-Monitor (Simulation).", 120)
p("Einen CAN-Mitschnitt wandelt <font face='DV-M'>log-export</font> für andere Programme um: "
  "<font face='DV-M'>.pcap</font> (Wireshark), <font face='DV-M'>.asc</font> oder <font face='DV-M'>.blf</font> "
  "(Vector) — die Art ergibt sich aus der Dateiendung, z. B. "
  "<font face='DV-M'>ecu-werkbank log-export --log mitschnitt.log --out mitschnitt.blf</font>.")
h2("Skripte")
p("Für eigene Abläufe: kleine Programme in der Sprache Rhai, z. B. „lies diese drei Werte, vergleiche, "
  "wiederhole“. Skripte können <b>nur lesen</b> — schreiben ans Auto geht nur über die normalen Seiten mit "
  "Rückfrage.")
bild("skripte", "Werkzeuge → Skripte mit dem mitgelieferten Beispiel.", 110)
h2("Plugins")
p("Ein <b>Plugin</b> ist ein Ordner im Plugin-Ordner (Werkzeuge → Skripte → <b>🧩 Plugins</b> → „📁 Plugin-Ordner“) "
  "mit einer Beschreibung <font face='DV-M'>plugin.toml</font>. Es kann <b>Funktionen</b> mitbringen (Skripte wie oben, "
  "die ▶-Knöpfe starten sie), <b>Decoder</b>, die die Rohbytes einer UDS-Kennung in Klartext umrechnen, und "
  "<b>Daten</b> für die Fahrzeug-Datenbank („📦 Daten übernehmen“). Ein <b>Importer</b> liest ein eigenes Dateiformat "
  "(eigene Endung) und wandelt es in ein Datenpaket um; solche Dateien gehen dann wie jede andere über Import oder "
  "Ablegen. <b>+ Vorlage anlegen</b> erzeugt ein Beispiel zum Abwandeln.")
kasten("Plugins können nur lesen",
       "Funktionen eines Plugins haben dieselben lesenden Befehle wie Skripte, Decoder und Importer gar keinen Zugriff aufs Auto. "
       "Plugins zum <b>Codieren oder Flashen werden abgelehnt</b>, ebenso Dateien außerhalb des Plugin-Ordners. "
       "Trotzdem: nur Plugins aus vertrauenswürdiger Quelle einsetzen.")
h2("Erweiterte Identifikation")
p("Der Knopf <b>🆔 Erweiterte Identifikation</b> beim gewählten Steuergerät liest alle genormten Kennungen eines "
  "<b>UDS</b>-Steuergeräts (Fahrgestellnummer, Teilenummern, Software- und Hardwarestand, Seriennummer, "
  "Codierung …) und benennt sie. Für TP-2.0-Steuergeräte steht die Identifikation "
  "im Reiter TP 2.0.")
bild("ident", "Erweiterte Identifikation des Kombiinstruments (0x714).", 80)
h2("Andere Marken")
p("Unter Verbindung → <b>Andere Marken</b> sucht ECUWerkbank auch bei Mercedes, Opel, Ford &amp; Co. die "
  "Steuergeräte und liest Kennung und Fehlerspeicher (genormte UDS- und OBD-Diagnose). Aus der "
  "Fahrgestellnummer wird die Marke erkannt, mit einem Hinweis, was bei ihr geht. Herstellertexte gibt es "
  "dabei nur aus eigenen Datenpaketen. Solche Scans werden getrennt geführt und stören den Verlauf des Autos nicht.")
h2("Speicher auslesen (Experten)")
p("Im Terminal liest <font face='DV-M'>speicher-lesen</font> einen Speicherbereich eines UDS-Steuergeräts und "
  "sichert ihn als Datei — <b>nur lesen</b>. Viele Steuergeräte lehnen das ab; nach mehreren Ablehnungen hört "
  "ECUWerkbank von selbst auf.")
h2("Schnittstelle für eigene Programme (REST)")
p("<font face='DV-M'>ecu-werkbank api</font> stellt die Fahrzeug-Datenbank im Heimnetz als Schnittstelle bereit "
  "(mit geheimem Schlüssel). Mit <font face='DV-M'>--live</font> kommen auch OBD-Live-Werte vom Auto dazu, z. B. "
  "<font face='DV-M'>/api/v1/live/obd?pids=0C,0D</font>. Nur lesen.")
h2("Grundeinstellungen (Referenz)")
p("Ein Lexikon der üblichen Werkstattfunktionen je System: Drosselklappe anlernen, Lenkwinkelsensor, "
  "ABS entlüften, Parkbremse, Service-Intervall … Zu jeder steht, wozu sie dient, worauf du achten musst und "
  "wie heikel sie ist (harmlos / mit Bedacht / sicherheitsrelevant). <b>Hier wird nichts ausgeführt.</b>")
bild("lexikon", "Werkzeuge → Fehlerbilder &amp; Referenz: Grundeinstellungen nach System, durchsuchbar.", 140)

# ---------------------------------------------------------------- 12
h1("12  Fahrzeug-Datenbank und eigene Beschriftungen")
p("Werkzeuge → <b>Fahrzeug-Datenbank</b> ist der Ort für alles Wissen zu Fahrzeugen: was ECUWerkbank mitbringt, "
  "was du importierst und was du selbst einträgst. Jede <b>Quelle</b> steht mit Art und Lizenz in der Liste und "
  "lässt sich als Ganzes wieder entfernen. Daten ohne Lizenzangabe bleiben immer nur auf deinem Rechner.")
bild("datenbank", "Werkzeuge → Fahrzeug-Datenbank: Übersicht, Quellen, Import und Teilenummer-Suche.", 130)
h2("Daten importieren — mit Vorschau")
p("<b>📂 Datei importieren…</b> nimmt DBC-Dateien (CAN-Botschaften), Datenpakete (TOML oder JSON), CSV-Listen, "
  "Label-Dateien und selbst gekaufte ODX/PDX-Daten. Die Art wird erkannt. Vor dem Übernehmen zeigt eine "
  "<b>Vorschau</b>, was wohin eingetragen würde: Hersteller, Adresse, Steuergerät mit Fehlertexten, Messwerten, "
  "Codier-Bits und Anpassungen. Erst <b>Übernehmen</b> schreibt in die Datenbank. Dateien lassen sich auch einfach "
  "ins Fenster ziehen. Eine Vorlage mit allem, was ein Datenpaket enthalten kann, liegt bei: "
  "<font name='DV-M'>datenpaket-alles.toml</font>.")
bild("datenbank-vorschau", "Vorschau vor dem Import der Vorlage datenpaket-alles.toml.", 130)
p("Für Datenpakete vergleicht die Vorschau außerdem <b>je Steuergerät</b> (Teilenummer mit Index und Adresse), "
  "welche Namen von Messwertfeldern, Anpassungskanälen und Codierbits neu sind, sich ändern oder wegfallen. "
  "<b>Paket</b> heißt: Änderung gegenüber der Quelle, die der Import ersetzen würde. <b>Sichtbar</b> heißt: was "
  "danach tatsächlich angezeigt wird — ein Name, der aus der alten Quelle wegfällt, kann aus einer anderen Quelle "
  "sichtbar bleiben. Bei mehreren Dateien wird jede mit dem Stand nach den Dateien davor verglichen. Hat sich die "
  "Datenbank seit der Vorschau geändert, übernimmt <b>Übernehmen</b> nichts und erstellt die Vorschau neu. "
  "Im Terminal: <font face='DV-M'>db import --vorschau --datei …</font> zeigt den Vergleich und übernimmt nichts.")
p("Messwerte können <b>Wertetexte</b> haben: Passt der gelesene Rohwert, steht ein Text statt der Zahl da "
  "(„0 = aus“). Aus ODX/PDX kommen sie aus Texttabellen; dazu Umrechnungen und Codierbits. Was sich nicht "
  "abbilden lässt, etwa abschnittsweise verschiedene Umrechnungen, nennt der Import einzeln. Teilenummer, "
  "Diagnoseadresse und CAN-IDs stehen nicht im ODX: Trag sie im Editor nach. Codierbits erscheinen erst mit "
  "Teilenummer und Adresse, die Wertetexte des Geräts erst mit der Anfrage-ID.")
h2("Inhalt ansehen und bearbeiten")
p("Quelle wählen, links einen Eintrag anklicken, rechts ändern: Name, Adresse, Teilenummer, CAN-Kennungen, "
  "Codier-Kennung, Fehlertexte, Messwerte, Codier-Bits (auch „braucht“ und „nicht mit“), Anpassungskanäle und "
  "<b>Sollwerte</b> für die Ampel bei Messwerten. <b>+ Steuergerät</b> legt ein neues an.")
bild("datenbank-inhalt", "Ein Steuergerät der Vorlage im Editor.", 130)
h2("Textkatalog (nur zum Nachschlagen)")
p("Eine eigene Textsammlung (TOML mit <font face='DV-M'>[quelle]</font> und Katalogtabellen) übernimmt der Import "
  "als <b>Textkatalog</b>: Codes, Katalogtexte, Einheiten und Labelzeilen mit Originalkennung (führende Nullen "
  "bleiben) und Quelldatei. <b>Textkatalog durchsuchen</b> findet Einträge nach Kennung, Dateiname oder Text "
  "(im Terminal: <font face='DV-M'>db katalog</font>). Ein Textkatalog wird keinem Steuergerät zugeordnet und "
  "liefert keine Kennungen, Kanäle oder Rückstellwerte. Er bleibt immer auf deinem Rechner und geht nie in "
  "Exporte oder die Schnittstelle. Ein neuer Import derselben Quelle ersetzt die alte ohne Doppelte.")
kasten("Die Teilenummer ist der Schlüssel",
       "Am Auto sucht ECUWerkbank die Namen von Anpassungskanälen und Codier-Bits über die <b>Teilenummer</b> des "
       "Steuergeräts (z. B. 5K0937086) — die steht in jeder Kennung. Darum beim Eintragen die Teilenummer nicht "
       "vergessen. Mit <b>🔎 Teilenummer</b> siehst du, was die Datenbank zu einem Steuergerät weiß. Steckt dieselbe "
       "Teilenummer an zwei Adressen (z. B. Kombi und Wegfahrsperre in einem Gerät), hält ECUWerkbank die Angaben "
       "je Adresse getrennt. Kennt das Programm die Diagnoseadresse nicht (UDS-Gerät nur mit CAN-ID, "
       "TP-2.0-Gerät ohne gelesene Verbauliste), nimmt ECUWerkbank die Adresse, an der die Teilenummer in der "
       "Datenbank steht; bei zwei Adressen die, deren Name zum Gerät passt. Mit Adresse zeigt die Ansicht auch die <b>Labelzuordnung</b>: welche Labeldatei "
       "aus welcher Quelle verwendet wird oder warum keine. Einen Kandidaten kannst du ausdrücklich "
       "<b>bestätigen</b>; ändert sich die Datei oder verschwindet sie, wird die Wahl nicht mehr verwendet, bis du "
       "sie neu bestätigst.")
p("Du kannst dir auch selbst Beschriftungen anlegen — so viel oder so wenig du willst. Es gibt drei Wege:")
tabelle(["Weg", "Wofür", "Wo"], [
    ["Eigene Namen", "Namen von Messwertblöcken und ihren Feldern", "✏ am Messwertblock; Liste: Fahrzeug-Datenbank → Eigene Texte"],
    ["Eigene Fehlertexte", "Klartext zu einem Fehlercode", "✏ neben dem Code; Liste: Fahrzeug-Datenbank → Eigene Texte"],
    ["Eigene Labels", "Alles zu einem Steuergerät: Name, Fehlertexte, Messwerte, Codier-Bits, Sollwerte", "Fahrzeug-Datenbank → Inhalt ansehen und bearbeiten"],
], [35, 65, 70])
h2("Eigene Labels und „Aus letztem Scan anlegen“")
p("Der Knopf <b>⬇ Aus letztem Scan anlegen</b> legt für jedes Steuergerät aus dem letzten Scan des aktiven "
  "Fahrzeugs einen Eintrag in der Quelle „Eigene Labels“ an — mit Adresse, Name und Teilenummer aus <b>deinem</b> "
  "Scan. Steuergeräte, die schon einen Eintrag haben, werden übersprungen; überschrieben wird nichts. Danach "
  "Eintrag wählen, Fehlertexte, Messwerte und Sollwerte ergänzen, <b>Speichern</b>.")
bild("editor", "Werkzeuge → Fahrzeug-Datenbank, Quelle „Eigene Labels“ mit den aus dem Scan angelegten Einträgen.", 75)
kasten("Gut zu wissen",
       "Eigene Labels ordnen nach <b>Adresse</b> zu, nicht nach Auto. Haben zwei Autos an derselben Adresse "
       "verschiedene Steuergeräte, können sich Messwert-Namen überschneiden. Fehlertexte und Codierung sind davon "
       "meist nicht betroffen.")
# ---------------------------------------------------------------- 13
story.append(PageBreak())
h1("13  Funktionen, die etwas am Auto ändern")
kasten("Vorsicht",
       "Die folgenden Funktionen <b>schreiben</b> ins Steuergerät. Nur im Stand, Zündung an, Motor aus (außer "
       "Grundeinstellungen, die etwas anderes verlangen), Batterie gut geladen — bei schwacher Batterie ein "
       "Ladegerät anschließen. ECUWerkbank sichert vorher automatisch und <b>fragt immer vorher nach</b>. Im "
       "Terminal zeigen schreibende Befehle ohne <font face='DV-M'>--ja</font> nur, was sie tun würden.", ROT)
p("Fehler löschen, Service-Anzeige zurückstellen sowie Stellglieder und Grundeinstellungen aus der Datenbank gehen mit "
  "„Lesen &amp; Werkstatt“; alles Weitere braucht die Stufe „Codieren“ (Kapitel 4, „Benutzer und Stufen“). Jeder "
  "Eingriff landet im Eingriffsprotokoll.")
tabelle(["Funktion", "Wo", "Hinweis"], [
    ["Fehler löschen (ein Steuergerät)", "Diagnose → Steuergeräte", "Fehler erst notieren oder als PDF sichern."],
    ["Alle Fehler löschen", "Diagnose → Steuergeräte", "Löscht auch die OBD-Readiness. Danach erst mehrere Fahrten "
                                                        "bis zur AU."],
    ["Codierung schreiben / zurückspielen", "Diagnose → Codierung, Fahrzeug → Codier-Sicherung", "Nur mit Sicherung vorher. "
                                                                                              "Werkstattcode nötig (Kapitel 9)."],
    ["Anpassung ändern (TP 2.0)", "Diagnose → Ältere Steuergeräte (TP 2.0) → Anpassung", "Werkstattcode nötig. Am Golf 6 "
                                                                                        "(Bordnetz) geprüft."],
    ["Routine, Stellglied (UDS)", "Werkzeuge → Experten: Routine & Stellglied (UDS)", "Nur, wenn du weißt, was "
                                                                              "das Steuergerät dabei tut."],
    ["Grundeinstellung (TP 2.0)", "Diagnose → Ältere Steuergeräte (TP 2.0)", "Erst nach einem eigenen Mitschnitt freigeschaltet. "
                                                                              "Drosselklappe am Golf 6 geprüft."],
    ["Service zurückstellen", "Fahrzeug → Service-Anzeige", "Erst nach dem Lernen. Alte Werte werden gesichert, "
                                                            "Rückgängig ist möglich."],
], [50, 55, 65])
kasten("Kilometerstand",
       "ECUWerkbank schreibt den Kilometerstand <b>nie</b>. Jeder Schreibweg — Codierung, Anpassungen, "
       "Service-Werte und der allgemeine Schreibbefehl — lehnt die Kilometer-Kennungen ab, auch mit "
       "<font face='DV-M'>--ja</font>. Tachomanipulation ist strafbar.", GELB)
kasten("Spannungswächter",
       "Bei Abläufen mit vielen Schreibvorgängen (z. B. mehrere Anpassungen zurückschreiben) misst ECUWerkbank die "
       "Bordspannung nicht nur am Anfang, sondern höchstens alle 10 Sekunden erneut. Sinkt sie unter 12 V, wird "
       "<b>vor</b> dem nächsten Schreiben abgebrochen — nichts bleibt halb geschrieben.")
h2("Routine und Stellglied (UDS)")
p("Im Reiter Werkzeuge → Experten: Routine & Stellglied (UDS) gibst du Steuergerät, Routine-ID bzw. Kennung und Werte "
  "von Hand ein. Bei <b>Sub</b> bedeutet 1 = starten, 2 = stoppen, 3 = Ergebnis abfragen. Vor dem Senden "
  "erscheint immer ein gelber Kasten mit genau dem, was gesendet wird. Erst <b>Ja, senden</b> schickt es ab.")
bild("rueckfrage", "Die Rückfrage vor dem Senden einer Routine.", 70)
h2("Grundeinstellung an TP-2.0-Steuergeräten (Funktion 04)")
p("Welche Anfragen VW dafür über TP 2.0 schickt, ist nicht verlässlich veröffentlicht. ECUWerkbank rät das nicht, "
  "sondern <b>lernt den Ablauf aus deinem eigenen Mitschnitt</b>. Bis dahin ist das Senden für dieses "
  "Steuergerät gesperrt (Schloss-Symbol).")
bild("grundeinstellung", "Diagnose → Ältere Steuergeräte (TP 2.0): der Abschnitt „Grundeinstellung“, noch gesperrt für den Motor (0x01).", 100,
     ausschnitt=GRUND_AUSSCHNITT)
schritte(
    "CAN-Adapter und das Kabel eines Werkstatt-Diagnosegeräts gleichzeitig ans Auto — dafür braucht es ein <b>OBD-Y-Kabel</b>.",
    "Werkzeuge → Mitschnitt &amp; Lernhilfe: <b>Mitschnitt aufzeichnen</b>.",
    "Mit dem Diagnosegerät an diesem Steuergerät die Grundeinstellung (Funktion 04) wählen, eine harmlose Gruppe einschalten "
    "(z. B. Drosselklappe anlernen), ein paar Sekunden laufen lassen, ausschalten.",
    "Aufnahme stoppen. In ECUWerkbank dieselbe Gruppe eintragen, <b>Mitschnitt auswerten…</b>, das Ergebnis "
    "prüfen und <b>Übernehmen</b>.",
)
p("Danach lässt sich jede Gruppe dieses Steuergeräts starten (mit Rückfrage), die Werte laufen live mit, "
  "<b>Aus</b> beendet sie. Übernommen wird nur, was das Steuergerät im Mitschnitt bestätigt hat; beim Starten "
  "wird nur die Gruppennummer ausgetauscht. Der Ablauf gilt nur für <b>dieses</b> Fahrzeug.")
p("Manche Werkstattgeräte schalten die Grundeinstellung erst ein, wenn die Werte schon laufen (Knopf „ON“). "
  "Auch das lernt ECUWerkbank mit und schickt es nach der ersten Abfrage. Am Golf 6 so geprüft: "
  "<b>Drosselklappe anlernen</b> (Motor, Gruppe 60) — gleicher Verlauf wie beim Werkstattgerät, am Ende „ADP OK“. "
  "Im Terminal geht es mit <font face='DV-M'>kwp-grundeinstellung</font> (Kapitel 16).")
bild("mitschnitt", "Werkzeuge → Mitschnitt &amp; Lernhilfe mit einem Beispiel-Mitschnitt.", 95)

# ---------------------------------------------------------------- 14
h1("14  Flashen (neue Software aufspielen)")
kasten("Erst lesen, dann flashen",
       "Ein Fehler beim Flashen kann ein Steuergerät <b>unbrauchbar</b> machen. Darum gilt hier besonders: "
       "Sicherheit vor Umfang. Die Funktion ist derzeit vollständig an einem <b>simulierten Steuergerät</b> "
       "geprüft; am echten Auto ist sie noch nicht erprobt. Nur im Stand, Zündung an, Motor aus, mit "
       "angeschlossenem Ladegerät.", ROT)
p("Mit der Stufe <b>Flashen</b> lässt sich neue Software in ein Steuergerät schreiben. Die Seite liegt unter "
  "<b>Werkzeuge → Flashen</b> und ist nur ab dieser Stufe sichtbar (sonst ausgegraut mit Hinweis); jeder Lauf "
  "braucht die PIN.")
h2("Welche Dateien gehen")
liste(
    "<b>Freie/offene Dateien</b> — selbst gebaute Firmware als BIN (mit Startadresse), Intel-HEX oder "
    "Motorola-S19. Was die Datei nicht selbst trägt (Steuergerät, Löschbereich, Freischaltung, erwartete "
    "Kennung), steht in einer kleinen Beschreibung daneben (<font face='DV-M'>&lt;datei&gt;.flash.toml</font>) "
    "Fehlt dort die erwartete Kennung, bestätigst du das in der Oberfläche einmal ausdrücklich; eintragen "
    "lässt sie sich nur in der Beschreibung.",
    "<b>Unverschlüsselte Hersteller-Dateien, die du selbst besitzt</b> (ODX/PDX, z. B. über erWin gekauft) — "
    "samt vorherigem Auslesen und Sichern der vorhandenen Software, soweit das Steuergerät es zulässt. ODX/PDX "
    "nennen keine CAN-IDs: Anfrage- und Antwort-ID des Steuergeräts gibst du in der Oberfläche an.",
)
kasten("Was ECUWerkbank nie tut",
       "Verschlüsselte Container (FRF o. Ä.) entschlüsseln, Signaturprüfungen umgehen, die Online-Freigabe "
       "des Herstellers (SVM/GeKo/SFD) nachbauen oder Hersteller-Dateien bzw. -Verfahren mitliefern. Das "
       "Freischaltverfahren (SA2) stammt immer nur aus <b>deiner</b> Datei; Schlüssel liefert das Programm "
       "keine mit. Verschlüsselte Blöcke einer ODX-Datei gehen unverändert ans Steuergerät, das sie selbst "
       "entpackt.", GELB)
h2("In drei Schritten")
schritte(
    "<b>Datei wählen</b> — das Format wird erkannt; bei ODX/PDX das Steuergerät (Anfrage-/Antwort-ID) angeben, "
    "bei freien Dateien eine fehlende Kennung einmal bestätigen.",
    "<b>Plan prüfen</b> — Blöcke, Adressen und Größen, dazu jede Vorprüfung mit grün/rot: Stufe und Freigabe; "
    "Datei in Ordnung (Daten vorhanden, keine Überlappung, Blöcke im Löschbereich, Verfahren bekannt); "
    "Steuergerät antwortet und die Kennung (Teilenummer, Hard- und Softwarestand) passt zur Datei; Spannung "
    "≥ 12,5 V; eine Sicherung des Steuergeräts liegt im Fahrzeugordner (sonst „Sicherung anlegen“, nur lesen). "
    "Erst wenn alles grün ist, ist der Plan „bereit“. Wechselst du Verbindung oder Fahrzeug, verfallen die "
    "Befunde; direkt vor dem Schreiben prüft der Ablauf die Kennung noch einmal selbst. Die Prüfsummen prüft "
    "das Steuergerät nach jedem Block. Eine geschätzte Dauer zeigt die Seite noch nicht.",
    "<b>Flashen</b> — mit PIN bestätigen, Fortschritt je Block, am Ende ein Vergleich vorher/nachher.",
)
bild("flashen-plan", "Werkzeuge → Flashen: der geprüfte Plan mit Blöcken und den Vorprüfungen in grün/rot.", 120)
bild("flashen", "Werkzeuge → Flashen: der Fortschritt während des Schreibens (Simulation).", 120)
p("Jeder Lauf steht im <b>Eingriffsprotokoll</b> (wer, wann, Steuergerät, Software alt → neu, Datei mit "
  "Prüfsumme, Ergebnis). Daneben gibt es <b>Software auslesen</b>: es speichert ein Abbild mit Beschreibung, "
  "das sich wieder flashen lässt; ein geladener Plan bleibt dabei unverändert.")
h2("Abbruch und Wiederaufnahme")
p("Abbrechen geht nur <b>zwischen zwei Blöcken</b>; danach bleibt das Steuergerät im Bootloader. Der Stand "
  "wird im Fahrzeugordner gesichert. Beim nächsten Versuch erkennt ECUWerkbank, dass das Gerät nur noch in "
  "der Programmiersitzung antwortet, und bietet an, denselben Plan erneut auszuführen (immer alle Blöcke). "
  "Die Kennungsprüfung entfällt dann (im Bootloader fehlt sie); die Vorprüfung zeigt das zum Bestätigen.")
p("Im Terminal zeigt <font face='DV-M'>flash plan &lt;datei&gt;</font> Plan und Vorprüfung (nur lesen); "
  "<font face='DV-M'>flash</font> selbst flasht nur die Simulation (<font face='DV-M'>-t demo</font>) — am "
  "echten Auto geht Flashen nur über die Oberfläche.")
kasten("Noch nicht am echten Gerät geprüft",
       "Einige Feinheiten folgen der offenen Norm (ISO 14229), sind aber <b>Annahmen</b> und am echten "
       "Steuergerät noch nicht bestätigt: die Kennung für den Fingerprint, die Parameter der Löschroutine und "
       "die Status-Regel der Prüfsummen-Routine, die Standard-Routinen (0xFF00, 0xFF01, 0x0202). Zwischen den "
       "Blöcken wird die Spannung nur mit einem ELM327-Adapter nachgemessen, über dieselbe Verbindung; an "
       "anderen Adaptern gilt nur die eine Prüfung vor dem Start.")

# ---------------------------------------------------------------- 15
h1("15  Probleme und Lösungen")
tabelle(["Problem", "Ursache und Lösung"], [
    ["Kein can0", "Adapter im Update-Modus → <font face='DV-M'>sudo dfu-util -a 0 -s 0x08000000:leave</font>, dann "
                  "<font face='DV-M'>ip link</font>-Befehle (Kapitel 3)."],
    ["Bus-Off sofort beim ersten Senden", "CAN-High und CAN-Low vertauscht (Pin 6 / Pin 14) oder falsche Bitrate."],
    ["„ERROR-PASSIVE“, keine Antwort", "Zündung aus oder Stecker nicht richtig drin."],
    ["Nur wenige Steuergeräte gefunden", "Zündung aus: Beim Golf 6 sind dann nur 4 von 17 wach. Zündung an und neu "
                                         "scannen. Die Liste für den Schnell-Scan wird dabei nie kleiner."],
    ["„vorübergehend nicht verfügbar“", "Das Steuergerät ist kurz belegt (Golf-6-Motor bis 3 s nach einer OBD-"
                                        "Abfrage). ECUWerkbank wartet und versucht es erneut."],
    ["Radio antwortet nicht", "Radio ist aus oder startet nach dem Anlassen neu. Einschalten, kurz warten, neu lesen."],
    ["Kilometer weicht um bis zu 9 km ab", "Das Kombi rundet auf 10 km ab. Genau aus dem Kombi lesen oder von Hand "
                                           "eintragen (Kapitel 9)."],
    ["Keine Umgebungsdaten bei einem Fehler", "Nicht jedes Steuergerät speichert sie zu jedem Fehler. Das ist kein Fehler."],
    ["Abbruch „Spannung zu niedrig“", "Ladegerät anschließen, kurz warten und den Ablauf neu starten (Kapitel 13)."],
    ["Grundeinstellung gesperrt", "Für dieses Steuergerät gibt es noch keinen gelernten Ablauf (Kapitel 13)."],
    ["Schreiben abgelehnt („Bedingungen nicht erfüllt“)", "Meist fehlt der Werkstattcode — unter Fahrzeug → Fahrzeuge "
                                                          "&amp; Wartung → Firmenkopf eintragen (Kapitel 9)."],
    ["Feld heißt „~Drehzahl“ statt eines Namens", "Noch kein eigener Name eingetragen — ✏ am Feld (Kapitel 7)."],
    ["🔎 findet kein DoIP-Auto", "USB-Ethernet-Adapter ohne IP-Adresse → für diese Karte „Nur Link-Local“ "
                                 "wählen; DoIP-Kabel mit Aktivierung (Pin 8) und Zündung an. „🔌 Verbindung“ zeigt, was fehlt."],
    ["Adapter heißt nach dem Umstecken anders", "can1 statt can0 findet die Erkennung selbst. Für KKL-Kabel den "
                                                "festen Namen unter /dev/serial/by-id nehmen (steht in „🔌 Verbindung“)."],
    ["GUI hängt / zeigt nichts Neues", "Statuszeile unten lesen. Notfalls GUI schließen und neu starten; Daten "
                                       "gehen dabei nicht verloren."],
], [55, 115])

# ---------------------------------------------------------------- 16
h1("16  Befehle für das Terminal")
p("Das Terminal-Programm <font face='DV-M'>ecu-werkbank</font> ist ein Entwicklungs- und Testwerkzeug: Es liegt "
  "keinem Paket bei, man baut es aus dem Quellcode. Es kennt keine Konten — am echten Auto erlaubt es nur „Lesen "
  "&amp; Werkstatt“, an der Simulation alles (auch „Flashen“).")
p("Alles aus der GUI geht auch im Terminal. Ohne Adapter: <font face='DV-M'>-t demo</font> oder "
  "<font face='DV-M'>-t golf6</font> anhängen. Hilfe zu jedem Befehl: <font face='DV-M'>ecu-werkbank &lt;befehl&gt; --help</font>.")
tabelle(["Befehl", "Was er tut"], [
    ["verbindung / detect", "Verbindungs-Assistent / welche Diagnose-Art das Auto spricht"],
    ["erkennen / adapter", "CAN oder DoIP automatisch finden / angesteckte Adapter auflisten (sendet nichts); "
                           "<font face='DV-M'>-t auto</font> bei jedem Befehl nimmt den gefundenen Weg"],
    ["report", "Fehlerspeicher aller Steuergeräte als PDF (Schnell-Scan; <font face='DV-M'>--voll</font> = alles; <font face='DV-M'>--nachholen</font> = offene Steuergeräte des letzten Scans erneut)"],
    ["check", "Schnell-Check mit Ampel und PDF"],
    ["testlauf --km 242488", "Testlauf mit Tachostand"],
    ["obd-info / obd-live", "OBD-II: Readiness / Live-Werte (<font face='DV-M'>--pids 0C,0D,05</font>, hexadezimal)"],
    ["kwp-dtc / kwp-block", "TP 2.0: Fehler / Messwertblöcke (<font face='DV-M'>--address 0x01 --block 1,2</font>)"],
    ["ident --geraet 714", "Erweiterte Identifikation eines UDS-Steuergeräts"],
    ["grundeinstellung", "Lexikon der Grundeinstellungen (nur Nachschlagen)"],
    ["batterie", "Batterie- und Starttest"],
    ["gemisch", "Gemisch-Assistent"],
    ["obd-tests", "Abgas-Prüfergebnisse (Mode 06)"],
    ["kaufcheck", "Gebrauchtwagen-Check mit PDF"],
    ["software", "Softwarestände aller Steuergeräte"],
    ["sicherheit", "Sicherheit &amp; Assistenz"],
    ["coding-backup / coding-compare", "Codierung sichern / Sicherungen vergleichen"],
    ["km 242488 / km-genau", "Kilometerstand von Hand eintragen / genau aus dem Kombi lesen"],
    ["service", "Service-Anzeige lesen; <font face='DV-M'>service merken --name vorher</font>, "
                "<font face='DV-M'>service vergleich --uebernehmen</font>, <font face='DV-M'>service anleitung</font>"],
    ["wartung / wartung-vorlage / wartung-erledigt", "Wartungsplan"],
    ["history / compare", "Scans eines Fahrzeugs / zwei Scans vergleichen"],
    ["sprache --vorlage fr", "Vorlage für eine neue Sprache; <font face='DV-M'>--verwaist</font> / "
                             "<font face='DV-M'>--aufraeumen</font> pflegen eine Sprachdatei"],
    ["rdid-scan --tx 0x714 --rx 0x77E --von 0x2200 --bis 0x22FF", "Kennungen eines Steuergeräts lesen (nur lesen)"],
    ["fremd", "Andere Marken: Steuergeräte suchen, Kennung und Fehler lesen"],
    ["kline --adresse 0x01 --gruppe 1", "Sehr alte VW über K-Leitung (KKL-Kabel)"],
    ["speicher-lesen --geraet 0x7E0 --von 0x0 --laenge 256", "Speicher eines UDS-Steuergeräts lesen (Experten)"],
    ["api --live", "REST-Schnittstelle mit Datenbank und Live-Werten"],
    ["plugin liste / start / daten / neu", "Plugins auflisten, Funktion starten, Daten übernehmen, Vorlage anlegen"],
    ["pruefplan --code P0300", "Prüfplan zu einem Fehler, mit Statistik aus deiner Historie"],
    ["firmenkopf --werkstattcode 12345/123/12345", "Werkstattcode zum Schreiben eintragen"],
    ["firmenkopf --farbe \"#8B1A1A\"", "Hausfarbe der Berichte (<font face='DV-M'>--farbe logo</font> = aus dem Logo)"],
    ["csv-mdf fahrt.csv", "CSV-Aufzeichnung als MDF4 (.mf4) speichern"],
    ["log-export --log x.log --out x.blf", "CAN-Mitschnitt als BLF, ASC oder PCAP"],
    ["db katalog 01234 / db teil 5K0920860F", "Textkatalog durchsuchen / Wissen zu einer Teilenummer "
                                                     "(<font face='DV-M'>--adresse 17</font> für eine Adresse)"],
    ["db import --vorschau --datei paket.toml", "Import nur prüfen und je Steuergerät vergleichen, nichts übernehmen"],
    ["-f &lt;Fahrzeug&gt; datenabdeckung --labelauftrag auftrag.toml", "Fehlende Namen als Labelauftrag für den Konverter "
                                                     "speichern (<font face='DV-M'>--adresse 19</font> für einzelne Geräte)"],
], [72, 98])
h2("Befehle, die schreiben")
p("Diese Befehle zeigen <b>ohne</b> <font face='DV-M'>--ja</font> nur eine Vorschau dessen, was sie senden würden:")
code("ecu-werkbank routine   --tx 0x7E0 --rx 0x7E8 --id 0x0203 --sub 1      # Vorschau",
     "ecu-werkbank routine   --tx 0x7E0 --rx 0x7E8 --id 0x0203 --sub 1 --ja # wirklich senden",
     "ecu-werkbank iocontrol --tx 0x7E0 --rx 0x7E8 --did 0x0101 --control 0x03 --state 01",
     "ecu-werkbank code-write --tx 0x714 --rx 0x77E --did 0x0600 --bytes 01",
     "ecu-werkbank service zuruecksetzen",
     "ecu-werkbank kwp-langcodierung      --address 20 --neu <hex>      # lange Codierung (TP 2.0)",
     "ecu-werkbank kwp-anpassung-schreiben --address 20 --kanal 23 --wert 10",
     "ecu-werkbank kwp-grundeinstellung   --address 01 --gruppe 60      # gelernt mit --lernen <Mitschnitt>")
klein("Ebenso fragen clear, kwp-clear, obd-clear, fehler-loeschen, coding-restore, codier-bit, anpassung-zurueck "
      "und stellen vorher nach. Kilometer-Kennungen lehnt jeder dieser Wege ab. Siehe Kapitel 13.")

# ---------------------------------------------------------------- Anhang
story.append(PageBreak())
h1("Anhang: Steuergeräte im Golf 6 (2010)")
p("So meldet sich der Golf 6 (1.4 TSI, Baujahr 2010), an dem ECUWerkbank geprüft wurde. Bei TP 2.0 ist die "
  "„Adresse“ eine Logikadresse; sie ist nicht dieselbe wie die übliche Diagnoseadresse.")
tabelle(["Protokoll", "Adresse / ID", "Steuergerät", "Teilenummer"], [
    ["UDS", "0x711", "Wegfahrsperre", "5K0920860F"],
    ["UDS", "0x714", "Kombiinstrument (km: Kennung 0x2203)", "5K0920860F"],
    ["UDS", "0x715", "Airbag", "5K0959655"],
    ["UDS", "0x746", "Klimaanlage (Climatronic)", "5K0907044BD"],
    ["UDS", "0x76C", "Radio/Navigation (RNS 310)", "3C0035270"],
    ["TP 2.0", "0x01", "Motorsteuergerät (MED17.5.5)", "03C906016"],
    ["TP 2.0", "0x03", "ABS/ESP (MK60EC1)", "1K0907379CD"],
    ["TP 2.0", "0x09", "Servolenkung", "1K0909144H"],
    ["TP 2.0", "0x1D", "Einparkhilfe", "1K9919475"],
    ["TP 2.0", "0x1F", "Gateway (J533)", "1K0907530AA"],
    ["TP 2.0", "0x20", "Bordnetzsteuergerät", "5K0937086"],
    ["TP 2.0", "0x22–0x25", "Türsteuergeräte (4×)", "1K0959701AE …704AG"],
    ["TP 2.0", "0x2A", "Lenksäulenelektronik (J527)", "1K0953549CQ"],
    ["TP 2.0", "0x43", "Anhängersteuergerät", "1K0907383F"],
], [22, 27, 71, 50])
klein("Diese Teilenummern gelten für das geprüfte Auto. Andere Ausstattungen haben andere Steuergeräte.")
klein("ECUWerkbank ist ein unabhängiges Projekt und nicht mit der Volkswagen AG oder Ross-Tech verbunden. Genannte "
      "Marken gehören ihren Inhabern. Lizenz: MIT oder Apache-2.0, © 2026 dflow81.")
