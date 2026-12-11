-- Wertetexte zu Messwerten (DIDs) eines Steuergeräts: Rohwert → Text
-- („0 = aus, 1 = ein“), aus Datenpaketen und ODX-Texttabellen.
CREATE TABLE did_value_text (
    ecu_id    INTEGER NOT NULL REFERENCES ecu (id) ON DELETE CASCADE,
    did       INTEGER NOT NULL,
    raw       INTEGER NOT NULL,
    text      TEXT NOT NULL,
    source_id INTEGER NOT NULL REFERENCES data_source (id) ON DELETE CASCADE,
    PRIMARY KEY (ecu_id, did, raw)
);
