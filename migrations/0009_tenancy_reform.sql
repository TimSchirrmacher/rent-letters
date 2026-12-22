-- Einstellungen, genau eine Zeile
CREATE TABLE rent_letters.settings (
    id             boolean PRIMARY KEY DEFAULT true CHECK (id),
    -- Seit wann „Mietrecht II“ gilt (Gesetz zur Änderung des Rechts der Wohn- und
    -- Geschäftsraummiete, BT-Drs. 21/6807 und 21/9936): der Tag nach der Verkündung. Leer: noch
    -- nicht in Kraft.
    tenancy_reform date CHECK (tenancy_reform > '2026-12-17')
);
INSERT INTO rent_letters.settings DEFAULT VALUES;
