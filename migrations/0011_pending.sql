-- Verschickt auf anderem Weg als per Mail (Post, Einwurf): der Tag. Zusammen mit mailed_at
-- zeigt das, ob ein Schreiben beim Mieter ist.
-- Nicht weiterverfolgt: abgelehnt oder aufgegeben, die neue Miete kommt nicht.
ALTER TABLE rent_letters.letters
    ADD COLUMN posted_on date,
    ADD COLUMN dropped_at timestamptz;

-- In rent_letters.due steht jetzt auch die Art 'record': Erinnerung, die neue Miete eines
-- Schreibens zu hinterlegen. ref_id ist dort letters.id, occasion der Monat der neuen Miete.
COMMENT ON COLUMN rent_letters.due.ref_id IS
    'rent_check.contracts.id, bei kind = ''record'' rent_letters.letters.id';
