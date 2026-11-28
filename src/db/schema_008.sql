-- Schema-Version 8: Lokaler Textkatalog — durchsuchbare Referenztexte mit
-- Originalkennung (führende Nullen bleiben), Quelldatei und Katalogart.
-- Kein Bezug zu Steuergeräten, DIDs, Kanälen oder Rückstellwerten: die Texte
-- sind nur zum Nachschlagen da. Quellen dieser Art bleiben immer lokal
-- (data_source.local_only = 1) und gehen weder in Exporte noch in die API.
CREATE TABLE text_catalog (
    id        INTEGER PRIMARY KEY,
    source_id INTEGER NOT NULL REFERENCES data_source (id) ON DELETE CASCADE,
    -- CODE | TEXT | EINHEIT | LABEL
    kind      TEXT NOT NULL CHECK (kind IN ('CODE', 'TEXT', 'EINHEIT', 'LABEL')),
    file      TEXT NOT NULL,
    category  TEXT NOT NULL DEFAULT '',
    -- Originalkennung, unverändert
    ident     TEXT NOT NULL,
    -- Kennung ohne führende Nullen, groß (nur für die Suche)
    ident_key TEXT NOT NULL,
    -- Zeile innerhalb der Quelldatei (Labelzeilen), sonst 0
    line_no   INTEGER NOT NULL DEFAULT 0,
    text      TEXT NOT NULL,
    -- Text klein geschrieben (nur für die Suche)
    text_key  TEXT NOT NULL
);
CREATE INDEX text_catalog_source ON text_catalog (source_id);
CREATE INDEX text_catalog_ident ON text_catalog (ident_key);
CREATE INDEX text_catalog_file ON text_catalog (file);

-- Angaben zum Umfang einer Katalogquelle (Schlüssel → Text, z. B. welche
-- Datei fehlte oder wie zugeordnet wurde).
CREATE TABLE text_catalog_info (
    source_id INTEGER NOT NULL REFERENCES data_source (id) ON DELETE CASCADE,
    key       TEXT NOT NULL,
    value     TEXT NOT NULL,
    PRIMARY KEY (source_id, key)
);
