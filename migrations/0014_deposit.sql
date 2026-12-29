-- Kautionsabrechnung nach dem Auszug. Das Schreiben steht im Monat seines Datums, ohne Miete.
-- Eingänge und Zinsen kommen aus rent_check.deposit_entries, die Abzüge trägt es dort ein.
ALTER TABLE rent_letters.letters DROP CONSTRAINT letters_kind_check;
ALTER TABLE rent_letters.letters ADD CONSTRAINT letters_kind_check
    CHECK (kind IN ('graduated', 'index', 'comparable', 'graduated_agreement', 'index_agreement',
                    'modernization', 'free', 'reminder', 'deposit'));
