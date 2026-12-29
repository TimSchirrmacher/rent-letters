-- Zahlungserinnerung und Mahnung zu offenen Mieten, ohne neue Miete wie das freie Schreiben
ALTER TABLE rent_letters.letters DROP CONSTRAINT IF EXISTS letters_kind_check;
ALTER TABLE rent_letters.letters ADD CONSTRAINT letters_kind_check
    CHECK (kind IN ('graduated', 'index', 'comparable', 'graduated_agreement', 'index_agreement',
                    'modernization', 'free', 'reminder'));
