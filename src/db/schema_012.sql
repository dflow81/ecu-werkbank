-- Schema-Version 12: ASAM-Katalogeinträge aus dem Textkatalog-Import (siehe
-- src/db/asam_katalog.rs) — welche .rod-Datei mit welcher ASAM-Kennung und
-- welchem Datensatz vorliegt, und welche Abschnitte schon bzw. noch nicht
-- lesbar sind. Grundlage für die Zuordnung „Diagnosekataloge Steuergeräten
-- zuordnen" (spätere Schritte). Kein Export, keine Schnittstelle — die
-- zugehörige Quelle ist wie beim Textkatalog immer lokal.
CREATE TABLE asam_katalog_eintrag (
    id           INTEGER PRIMARY KEY,
    source_id    INTEGER NOT NULL REFERENCES data_source (id) ON DELETE CASCADE,
    sammlung     TEXT NOT NULL,
    dateiname    TEXT NOT NULL,
    asam_kennung TEXT NOT NULL,
    -- Text, keine Zahl: führende Nullen bleiben erhalten
    datensatz_id TEXT NOT NULL,
    -- Komma-getrennt (wie andere Listenfelder im Projekt)
    vorhanden    TEXT NOT NULL DEFAULT '',
    offen        TEXT NOT NULL DEFAULT ''
);
CREATE INDEX asam_katalog_eintrag_source ON asam_katalog_eintrag (source_id);
CREATE INDEX asam_katalog_eintrag_dateiname ON asam_katalog_eintrag (dateiname);
