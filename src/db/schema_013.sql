-- Schema-Version 13: Bestätigung bei Mehrdeutigkeit eines ASAM-Katalogeintrags
-- (siehe src/db/asam_katalog.rs) — wie label_beleg/BESTAETIGT, aber ohne
-- source_id-Bezug: die Quelle kann sich beim Reimport ändern (neue
-- source_id), ohne dass die Bestätigung automatisch verfällt. Stattdessen
-- wird sie über den Fingerabdruck erneut geprüft (siehe asam_katalog_zuordnung).
-- Nur Verweise, keine Namen; weder im Export noch in der Schnittstelle.
CREATE TABLE asam_katalog_beleg (
    id                 INTEGER PRIMARY KEY,
    part_number        TEXT NOT NULL,
    diagnostic_address INTEGER NOT NULL,
    dateiname          TEXT NOT NULL,
    fingerprint        TEXT NOT NULL,
    created_at         TEXT NOT NULL,
    UNIQUE (part_number, diagnostic_address, dateiname)
);
