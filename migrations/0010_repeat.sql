-- Wiedervorlage: So viele Monate nach dem Abhaken legt der Aufgaben-Service dieselbe Aufgabe
-- wieder an, solange der Anlass besteht. Leer: nur einmal. Eine Erhöhung bis zur
-- Vergleichsmiete bleibt möglich, bis sich die Miete ändert, und wird jährlich geprüft.
ALTER TABLE rent_letters.due ADD COLUMN repeat_months integer CHECK (repeat_months > 0);
UPDATE rent_letters.due SET repeat_months = 12 WHERE kind = 'comparable';
