-- Zusammensetzung einer hinterlegten Sollmiete, soweit rent_check.amount_parts sie nicht
-- aufnimmt: Teile der Nettokaltmiete ohne Komponente der Einheit (dort Teil der Wohnung) und
-- die Teile der Vorauszahlung (Vorauszahlungen, Pauschalen). Die nächsten Schreiben zum selben
-- Mietverhältnis übernehmen sie von hier.
CREATE TABLE rent_letters.compositions (
    -- rent_check.contracts.id
    contract_id integer NOT NULL,
    -- Monat der Sollmiete (rent_check.amounts.valid_from)
    valid_from  date NOT NULL CHECK (valid_from = date_trunc('month', valid_from)),
    -- Beträge der Sollmiete beim Hinterlegen. Wurde sie danach in der Eingangskontrolle
    -- geändert, passt die Zusammensetzung nicht mehr und zählt nicht.
    base_rent   numeric NOT NULL,
    prepayment  numeric NOT NULL,
    -- Liste aus {"name", "art" (kalt, vorauszahlung, pauschale), "betrag" (Cent)}
    items       jsonb NOT NULL,
    PRIMARY KEY (contract_id, valid_from)
);
