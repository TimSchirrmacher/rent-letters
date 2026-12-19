-- Freies Schreiben mit eigenem Betreff und Text, ohne Miete. Monat und Beträge bleiben Pflicht:
-- Das Schreiben speichert den Monat des Schreibens und 0.
ALTER TABLE rent_letters.letters DROP CONSTRAINT IF EXISTS letters_kind_check;
ALTER TABLE rent_letters.letters ADD CONSTRAINT letters_kind_check
    CHECK (kind IN ('graduated', 'index', 'comparable', 'graduated_agreement', 'index_agreement',
                    'modernization', 'free'));
