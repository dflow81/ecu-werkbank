-- Schema-Version 9: Importart einer Quelle. Textkatalog und Datenpaket mit
-- gleichem Namen (beide USER) ersetzen sich nicht mehr gegenseitig; ersetzt
-- wird nur bei gleicher Art, gleichem Namen und gleicher Importart.
-- '' = andere bzw. ältere Quelle (CSV, Labels, DBC … oder vor Version 9 als
-- Datenpaket übernommen). Additiv: vorhandene Quellen behalten ihre Nummer.
ALTER TABLE data_source ADD COLUMN import_kind TEXT NOT NULL DEFAULT '';
UPDATE data_source SET import_kind = 'TEXTKATALOG' WHERE id IN (SELECT DISTINCT source_id FROM text_catalog);

-- Belege, welche VCDS-Labeldatei zu einem Steuergerät gehört (Teilenummer
-- normalisiert einschließlich Index, Diagnoseadresse):
--   SCAN       aus einem importierten Auto-Scan-Protokoll („Labeldatei:“/„Labels:“),
--              gehört zur Protokoll-Quelle und verschwindet mit ihr;
--   BESTAETIGT vom Nutzer ausdrücklich gewählter Katalogkandidat. Mit der
--              Variante (Motorkennung, leer = keine) und einem Fingerabdruck
--              des Dateiinhalts, damit ein ersetzter Katalog erneut geprüft wird.
-- Nur Verweise, keine Namen; weder im Export noch in der Schnittstelle.
CREATE TABLE label_beleg (
    id                 INTEGER PRIMARY KEY,
    part_number        TEXT NOT NULL,
    diagnostic_address INTEGER NOT NULL,
    variant            TEXT NOT NULL DEFAULT '',
    kind               TEXT NOT NULL CHECK (kind IN ('SCAN', 'BESTAETIGT')),
    label_file         TEXT NOT NULL,
    fingerprint        TEXT NOT NULL DEFAULT '',
    source_id          INTEGER REFERENCES data_source (id) ON DELETE CASCADE,
    created_at         TEXT NOT NULL,
    UNIQUE (part_number, diagnostic_address, variant, kind)
);
