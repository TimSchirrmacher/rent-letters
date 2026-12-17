-- Vereinbarungen einer Staffel- oder Indexmiete, z. B. statt eines normalen Mietvertrags.
-- graduated_agreement: Staffelmiete (§ 557a BGB), index_agreement: Indexmiete (§ 557b BGB).
-- „Hinterlegen“ trägt die Vertragsart (rent_check.terms) und bei einer Staffel ihre Stufen als
-- Sollmieten ein.
ALTER TABLE rent_letters.letters DROP CONSTRAINT letters_kind_check;
ALTER TABLE rent_letters.letters ADD CONSTRAINT letters_kind_check
    CHECK (kind IN ('graduated', 'index', 'comparable', 'graduated_agreement', 'index_agreement'));
