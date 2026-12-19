-- Versand per Mail über den Service mail: letzter Versand, abgeglichen aus mail.messages
-- (Verweis 'letter:<id>'). tasks liest damit, ob die Aufgabe zum Verschicken erledigt ist.
ALTER TABLE rent_letters.letters
    ADD COLUMN mailed_at timestamptz,
    ADD COLUMN mailed_to text NOT NULL DEFAULT '';
