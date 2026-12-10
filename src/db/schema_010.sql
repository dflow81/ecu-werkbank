-- Labeldateien großer Textkataloge: Dateiliste und Zeilen einer Datei ohne
-- Durchsuchen aller Katalogzeilen einer Quelle (Teilindex nur über Labelzeilen).
CREATE INDEX text_catalog_label ON text_catalog (source_id, file, line_no) WHERE kind = 'LABEL';
