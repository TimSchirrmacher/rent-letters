//! Mitgelieferte LaTeX-Vorlagen, Syntax und Filter siehe common::tex

use common::tex::Template;

pub static TEMPLATES: [Template; 20] = [
    Template {
        name: "rahmen.tex",
        description: "Briefbogen aller Schreiben: Absender, Anschrift, Datum, Betreff, Gruß und Fußzeile",
        source: include_str!("../vorlagen/rahmen.tex"),
    },
    Template {
        name: "staffel.tex",
        description: "Erinnerung an die nächste Stufe einer Staffelmiete (§ 557a BGB)",
        source: include_str!("../vorlagen/staffel.tex"),
    },
    Template {
        name: "index.tex",
        description: "Erklärung der Anpassung einer Indexmiete (§ 557b BGB)",
        source: include_str!("../vorlagen/index.tex"),
    },
    Template {
        name: "vergleich.tex",
        description: "Mieterhöhungsverlangen bis zur ortsüblichen Vergleichsmiete (§§ 558 ff. BGB) mit Zustimmungserklärung",
        source: include_str!("../vorlagen/vergleich.tex"),
    },
    Template {
        name: "staffelvereinbarung.tex",
        description: "Vereinbarung einer Staffelmiete als Nachtrag zum Mietvertrag, mit Anschreiben (§ 557a BGB)",
        source: include_str!("../vorlagen/staffelvereinbarung.tex"),
    },
    Template {
        name: "indexvereinbarung.tex",
        description: "Vereinbarung einer Indexmiete als Nachtrag zum Mietvertrag, mit Anschreiben (§ 557b BGB)",
        source: include_str!("../vorlagen/indexvereinbarung.tex"),
    },
    Template {
        name: "modernisierung.tex",
        description: "Mieterhöhung nach Modernisierung mit Berechnung der Kosten (§§ 559 bis 559b BGB)",
        source: include_str!("../vorlagen/modernisierung.tex"),
    },
    Template {
        name: "frei.tex",
        description: "Freies Schreiben mit eigenem Betreff, Text und Gruß, für jedes Mietverhältnis",
        source: include_str!("../vorlagen/frei.tex"),
    },
    Template {
        name: "mahnung.tex",
        description: "Zahlungserinnerung und Mahnung zu offenen Mieten, auf Wunsch mit Verzugszinsen (§ 288 BGB)",
        source: include_str!("../vorlagen/mahnung.tex"),
    },
    Template {
        name: "kaution.tex",
        description: "Abrechnung der Kaution nach dem Auszug mit Zinsen, Abzügen und Einbehalt",
        source: include_str!("../vorlagen/kaution.tex"),
    },
    Template {
        name: "rahmen.en.tex",
        description: "Englisch: Briefbogen aller Schreiben: Absender, Anschrift, Datum, Betreff, Gruß und Fußzeile",
        source: include_str!("../vorlagen/rahmen.en.tex"),
    },
    Template {
        name: "staffel.en.tex",
        description: "Englisch: Erinnerung an die nächste Stufe einer Staffelmiete (§ 557a BGB)",
        source: include_str!("../vorlagen/staffel.en.tex"),
    },
    Template {
        name: "index.en.tex",
        description: "Englisch: Erklärung der Anpassung einer Indexmiete (§ 557b BGB)",
        source: include_str!("../vorlagen/index.en.tex"),
    },
    Template {
        name: "vergleich.en.tex",
        description: "Englisch: Mieterhöhungsverlangen bis zur ortsüblichen Vergleichsmiete (§§ 558 ff. BGB) mit Zustimmungserklärung",
        source: include_str!("../vorlagen/vergleich.en.tex"),
    },
    Template {
        name: "staffelvereinbarung.en.tex",
        description: "Englisch: Vereinbarung einer Staffelmiete als Nachtrag zum Mietvertrag, mit Anschreiben (§ 557a BGB)",
        source: include_str!("../vorlagen/staffelvereinbarung.en.tex"),
    },
    Template {
        name: "indexvereinbarung.en.tex",
        description: "Englisch: Vereinbarung einer Indexmiete als Nachtrag zum Mietvertrag, mit Anschreiben (§ 557b BGB)",
        source: include_str!("../vorlagen/indexvereinbarung.en.tex"),
    },
    Template {
        name: "modernisierung.en.tex",
        description: "Englisch: Mieterhöhung nach Modernisierung mit Berechnung der Kosten (§§ 559 bis 559b BGB)",
        source: include_str!("../vorlagen/modernisierung.en.tex"),
    },
    Template {
        name: "frei.en.tex",
        description: "Englisch: Freies Schreiben mit eigenem Betreff, Text und Gruß, für jedes Mietverhältnis",
        source: include_str!("../vorlagen/frei.en.tex"),
    },
    Template {
        name: "mahnung.en.tex",
        description: "Englisch: Zahlungserinnerung und Mahnung zu offenen Mieten, auf Wunsch mit Verzugszinsen (§ 288 BGB)",
        source: include_str!("../vorlagen/mahnung.en.tex"),
    },
    Template {
        name: "kaution.en.tex",
        description: "Englisch: Abrechnung der Kaution nach dem Auszug mit Zinsen, Abzügen und Einbehalt",
        source: include_str!("../vorlagen/kaution.en.tex"),
    },
];
