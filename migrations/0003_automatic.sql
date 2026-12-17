-- Schreiben, die rent-letters selbst erzeugt: Erinnerungen an die nächste Stufe einer
-- Staffelmiete und Anpassungen einer Indexmiete, jeweils mit Vorlauf vor dem Termin.
ALTER TABLE rent_letters.letters ADD COLUMN automatic boolean NOT NULL DEFAULT false;
-- Bis dann soll das Schreiben beim Mieter sein: bei Index und Vergleichsmiete der Zugang aus
-- dem Formular, bei einer Staffel ein Monat vor der Stufe. NULL bei Vereinbarungen.
-- Der Aufgaben-Service legt daraus die Aufgabe zum Verschicken an.
ALTER TABLE rent_letters.letters ADD COLUMN send_by date;
UPDATE rent_letters.letters
SET send_by = CASE
    WHEN kind IN ('index', 'comparable') AND inputs->>'zugang' ~ '^\d{4}-\d{2}-\d{2}$'
        THEN (inputs->>'zugang')::date
    WHEN kind = 'graduated' THEN (effective_month - interval '1 month')::date
END;

-- Einstellungen der Automatik, genau eine Zeile
CREATE TABLE rent_letters.automation (
    id                  boolean PRIMARY KEY DEFAULT true CHECK (id),
    graduated           boolean NOT NULL DEFAULT true,
    -- Tage vor der Stufe
    graduated_lead_days integer NOT NULL DEFAULT 60 CHECK (graduated_lead_days BETWEEN 0 AND 365),
    indexed             boolean NOT NULL DEFAULT true,
    -- Tage vor dem letzten Zugangstag für die frühestmögliche Anpassung
    index_lead_days     integer NOT NULL DEFAULT 30 CHECK (index_lead_days BETWEEN 0 AND 365),
    last_run            timestamptz,
    last_result         text NOT NULL DEFAULT ''
);
INSERT INTO rent_letters.automation DEFAULT VALUES;
