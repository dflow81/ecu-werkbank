# Prüfsummen-Plugins — Design

**Warum:** Vor dem Flashen soll eine Datei (BIN) auf ihre eigenen, internen
Prüfsummen geprüft und korrigiert werden können — unabhängig von der
Prüfsumme, die das Flash-Modul an das Steuergerät schickt (die prüft nur die
Übertragung, nicht den Dateiinhalt selbst). Nutzer hat entschieden: als
Plugin-System, Daten statt fest eingebauter Formeln, zuerst das, was ohne
erfundene Werte sicher geht.

## Ziele
- Generisches, getestetes Prüfsummen-Werkzeug: CRC16/CRC32 (parametrisiert:
  Polynom, Init, Reflektion, XorOut) und additive/XOR-Summen über benannte
  Adressbereiche.
- Familien kommen als Daten (Plugin, `[pruefsumme]` in `plugin.toml`): Name,
  Bereiche (von/bis), Algorithmus + Parameter, wo im Bild die Summe steht.
- CLI-Befehl `pruefsumme pruefen <bin> --profil <name>` (nur lesen) und
  `pruefsumme korrigieren <bin> --profil <name>` (schreibt die Summe ins
  Byte-Bild, nicht ans Auto).

## Nicht-Ziele / Anti-Ziele
- **Kein mitgeliefertes Profil für eine echte VAG-Steuergeräte-Familie.**
  Es gibt keine verlässliche öffentliche Quelle für z. B. die genauen
  ME7.1-Parameter; ein erfundenes Profil wäre gefährlicher als keins (falsche
  Sicherheit, könnte ein echtes Gerät unbrauchbar machen). Profile kommen vom
  Nutzer selbst oder aus verifizierten Community-Daten, wie Labels heute.
- Kein Bezug zum Übertragungs-Prüfsummen-Dienst im Flash-Ablauf (0x0202) —
  der bleibt unverändert.
- Keine Entschlüsselung — arbeitet nur auf bereits unverschlüsselten Bytes.

## Architektur
- `src/pruefsumme.rs`: `enum Algorithmus { Crc16{poly,init,refin,refout,xorout}, Crc32{...}, Additiv{breite:u8}, Xor }`,
  `fn berechnen(algo, bytes) -> u64`, `fn pruefen(bild, profil) -> Vec<Befund>`,
  `fn korrigieren(bild, profil) -> Ergebnis`.
- `struct Profil { name, bereiche: Vec<(u32,u32)>, algorithmus, summe_bei: u32, breite: u8, endian }`
  — kommt aus `plugin.toml` (serde, wie `Decoder`/`Importer` in `plugins.rs`).
- `plugins.rs`: `[[pruefsumme]]`-Abschnitt analog zu `[[decoder]]`; entfernt
  die reine Ablehnung für diesen Fall, bleibt aber für `[flasher]`/`[codierer]`
  bestehen (die bleiben abgelehnt — kein Rhai-Schreibzugriff ans Auto).
- CLI: `src/cli/pruefsumme.rs`, Befehle `pruefsumme pruefen`/`pruefsumme korrigieren`.

## Prüfung
- Testvektoren: öffentlich dokumentierte CRC-Standards (CRC-16/ARC, CRC-32/ISO-HDLC)
  — synthetische Daten, keine Fremddatei nötig.
- `plugin.toml` mit `[[pruefsumme]]`-Beispielprofil in den Tests laden.
- Keine echte Fahrzeugdatei nötig für dieses Modul (reine Datei-Mathematik).

## Dem Umsetzer überlassen
Genaue CLI-Flag-Namen, Byte-Reihenfolge-Konvention in `Profil`, Fehlertexte.
