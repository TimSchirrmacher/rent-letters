-- Anstehende Mietanpassungen je Mietverhältnis: Erinnerung an die nächste Staffelstufe,
-- nächste Indexanpassung, Prüfung einer Erhöhung bis zur Vergleichsmiete (src/due.rs).
-- rent-letters ersetzt den Inhalt bei jedem Lauf, der Aufgaben-Service (tasks) liest ihn über
-- rent_letters_reader und legt daraus Aufgaben an.
CREATE TABLE rent_letters.due (
    -- graduated, index oder comparable
    kind       text NOT NULL,
    -- rent_check.contracts.id
    ref_id     integer NOT NULL,
    -- Anlass, JJJJ-MM: Monat der Stufe, sonst Monat, seit dem die Kaltmiete unverändert ist
    occasion   text NOT NULL,
    title      text NOT NULL,
    note       text NOT NULL DEFAULT '',
    due_date   date,
    -- [{"label": "Schreiben erstellen", "href": "/objekte/schreiben/neu?vertrag=3&art=index"}]
    links      jsonb NOT NULL DEFAULT '[]',
    -- Letzte Änderung von Titel, Notiz, Termin oder Links
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (kind, ref_id, occasion)
);
