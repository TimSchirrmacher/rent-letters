-- Mietanpassungsschreiben. Mietverhältnisse und Sollmieten gehören rent-check, Einheiten und
-- Anschriften properties; gelesen wird über deren Leserollen, daher ohne Fremdschlüssel.

-- Absender im Briefkopf, genau eine Zeile
CREATE TABLE rent_letters.sender (
    id          boolean PRIMARY KEY DEFAULT true CHECK (id),
    name        text NOT NULL DEFAULT '',
    street      text NOT NULL DEFAULT '',
    postal_code text NOT NULL DEFAULT '',
    city        text NOT NULL DEFAULT '',
    phone       text NOT NULL DEFAULT '',
    email       text NOT NULL DEFAULT '',
    iban        text NOT NULL DEFAULT '',
    bank        text NOT NULL DEFAULT '',
    -- Name oder Namen unter dem Gruß, leer = name
    signature   text NOT NULL DEFAULT '',
    -- Mehrere Vermieter: "wir" statt "ich"
    plural      boolean NOT NULL DEFAULT false
);
INSERT INTO rent_letters.sender DEFAULT VALUES;

CREATE TABLE rent_letters.letters (
    id              integer GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- rent_check.contracts
    contract_id     integer NOT NULL,
    -- graduated: Staffelmiete (§ 557a BGB), index: Indexmiete (§ 557b BGB),
    -- comparable: Erhöhung bis zur ortsüblichen Vergleichsmiete (§ 558 BGB)
    kind            text NOT NULL CHECK (kind IN ('graduated', 'index', 'comparable')),
    -- Stand beim Erzeugen, damit die Liste auch nach Änderungen am Mietverhältnis stimmt
    tenant          text NOT NULL,
    unit            text NOT NULL DEFAULT '',
    property        text NOT NULL DEFAULT '',
    letter_date     date NOT NULL,
    -- Ab diesem Monat gilt die neue Kaltmiete
    effective_month date NOT NULL CHECK (effective_month = date_trunc('month', effective_month)),
    old_base        numeric NOT NULL,
    new_base        numeric NOT NULL,
    prepayment      numeric NOT NULL,
    -- Alle Eingaben des Formulars, zum Ändern und neu Erzeugen
    inputs          jsonb NOT NULL,
    -- Vermerk zur Sollmiete in der Eingangskontrolle
    note            text NOT NULL DEFAULT '',
    -- Pfad im Datenverzeichnis ohne Endung, dazu gehören .tex und .pdf
    file            text NOT NULL,
    -- Die neue Kaltmiete steht in der Eingangskontrolle
    recorded        boolean NOT NULL DEFAULT false,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX ON rent_letters.letters (contract_id);
