-- Schema-Version 14: Web-Diagnosenachweise aus dem Textkatalog-Import (siehe
-- src/db/web_beleg.rs) — Schlüssel `Web/<Tabelle>.tsv/<Zeile>`. Wie bei
-- asam_katalog_eintrag (Schema 12): rein additiv zur normalen
-- Kennung→Text-Zeile, kein Export, keine Schnittstelle, Quelle immer lokal.
CREATE TABLE web_beleg_eintrag (
    id               INTEGER PRIMARY KEY,
    source_id        INTEGER NOT NULL REFERENCES data_source (id) ON DELETE CASCADE,
    tabelle          TEXT NOT NULL,
    zeile            INTEGER NOT NULL,
    kategorie        TEXT NOT NULL,
    adresse          TEXT NOT NULL DEFAULT '',
    part_number      TEXT NOT NULL DEFAULT '',
    asam_kennung     TEXT NOT NULL DEFAULT '',
    asam_version     TEXT NOT NULL DEFAULT '',
    rod              TEXT NOT NULL DEFAULT '',
    belegart         TEXT NOT NULL DEFAULT '',
    vag_fehlernummer TEXT NOT NULL DEFAULT '',
    dtc              TEXT NOT NULL DEFAULT '',
    -- JSON-Array [[Label, Wert], ...] in Originalreihenfolge, für die Anzeige
    felder_json      TEXT NOT NULL
);
CREATE INDEX web_beleg_eintrag_source ON web_beleg_eintrag (source_id);
CREATE INDEX web_beleg_eintrag_teil ON web_beleg_eintrag (part_number);
CREATE INDEX web_beleg_eintrag_rod ON web_beleg_eintrag (rod);
