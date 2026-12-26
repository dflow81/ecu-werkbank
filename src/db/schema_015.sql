-- Schema-Version 15: Bestätigung bei Mehrdeutigkeit einer Web-Diagnosenachweis-
-- Variante (siehe src/db/web_beleg.rs) — wie asam_katalog_beleg (Schema 13),
-- aber über Teilenummer + Diagnoseadresse statt Dateiname: die Gruppierung
-- läuft hier über die Teilenummer (mehrere Belegarten teilen sich eine
-- Variante), nicht über eine einzelne ROD-Datei. Nur Verweise, keine Namen;
-- weder im Export noch in der Schnittstelle.
CREATE TABLE web_beleg_beleg (
    id                 INTEGER PRIMARY KEY,
    part_number        TEXT NOT NULL,
    diagnostic_address INTEGER NOT NULL,
    fingerprint        TEXT NOT NULL,
    created_at         TEXT NOT NULL,
    UNIQUE (part_number, diagnostic_address)
);
