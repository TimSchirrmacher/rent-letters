//! LaTeX-Vorlagen der Schreiben mit minijinja. Damit sich die Syntax nicht mit LaTeX beißt:
//! `<< wert >>` für Werte, `<% if … %>` für Anweisungen und `<# … #>` für Kommentare.
//! Jeder Wert aus den Daten wird für LaTeX maskiert, außer der Ausgabe der Filter unten.
//! Eigene Vorlagen im Datenverzeichnis unter `vorlagen/` ersetzen die mitgelieferten.

use std::path::{Path, PathBuf};

use minijinja::{
    AutoEscape, Environment, Error, ErrorKind, State, UndefinedBehavior, Value, syntax,
};

use crate::{date::Date, format};

pub struct Template {
    pub name: &'static str,
    pub description: &'static str,
    source: &'static str,
}

pub const TEMPLATES: [Template; 16] = [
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
];

pub fn builtin(name: &str) -> Option<&'static str> {
    TEMPLATES
        .iter()
        .find(|template| template.name == name)
        .map(|template| template.source)
}

/// Vorlagen: eigene aus dem Verzeichnis, sonst die mitgelieferten
pub struct Templates {
    dir: PathBuf,
}

impl Templates {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Pfad einer eigenen Vorlage, nur für bekannte Namen
    pub fn custom_path(&self, name: &str) -> Option<PathBuf> {
        builtin(name).map(|_| self.dir.join(name))
    }

    pub fn is_custom(&self, name: &str) -> bool {
        self.custom_path(name).is_some_and(|path| path.is_file())
    }

    pub fn source(&self, name: &str) -> Option<String> {
        let custom = self.custom_path(name)?;
        std::fs::read_to_string(custom)
            .ok()
            .or_else(|| builtin(name).map(str::to_owned))
    }

    /// Rendert eine Vorlage. `replacement` ersetzt eine Vorlage durch einen neuen Text, um ihn
    /// vor dem Speichern zu prüfen.
    pub fn render(
        &self,
        name: &str,
        context: &serde_json::Value,
        replacement: Option<(&str, &str)>,
    ) -> Result<String, String> {
        let env = self.environment(replacement).map_err(describe)?;
        let template = env.get_template(name).map_err(describe)?;
        template
            .render(Value::from_serialize(context))
            .map_err(describe)
    }

    fn environment(
        &self,
        replacement: Option<(&str, &str)>,
    ) -> Result<Environment<'static>, Error> {
        let mut env = Environment::new();
        env.set_syntax(
            syntax::SyntaxConfig::builder()
                .block_delimiters("<%", "%>")
                .variable_delimiters("<<", ">>")
                .comment_delimiters("<#", "#>")
                .build()?,
        );
        env.set_trim_blocks(true);
        env.set_lstrip_blocks(true);
        env.set_keep_trailing_newline(true);
        env.set_undefined_behavior(UndefinedBehavior::Strict);
        // Eigene Art der Maskierung: so gelten auch mitgeschnittene Blöcke (set, Makros) als
        // fertiges LaTeX und werden nicht ein zweites Mal maskiert.
        env.set_auto_escape_callback(|_| AutoEscape::Custom("tex"));
        env.set_formatter(|out, _state, value| {
            if value.is_none() || value.is_undefined() {
                return Ok(());
            }
            let text = value.to_string();
            if value.is_safe() {
                out.write_str(&text)?;
            } else {
                out.write_str(&escape(&text))?;
            }
            Ok(())
        });
        add_filters(&mut env);

        let dir = self.dir.clone();
        let replacement = replacement.map(|(name, source)| (name.to_owned(), source.to_owned()));
        env.set_loader(move |name| {
            if let Some((replaced, source)) = &replacement
                && replaced == name
            {
                return Ok(Some(source.clone()));
            }
            let Some(source) = builtin(name) else {
                return Ok(None);
            };
            match std::fs::read_to_string(dir.join(name)) {
                Ok(custom) => Ok(Some(custom)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    Ok(Some(source.to_owned()))
                }
                Err(error) => Err(Error::new(
                    ErrorKind::InvalidOperation,
                    format!("Vorlage {name} nicht lesbar: {error}"),
                )),
            }
        });
        Ok(env)
    }
}

/// Fehler mit Vorlage und Zeile, z. B. „undefined value (in index.tex:12)“
fn describe(error: Error) -> String {
    let mut text = error.to_string();
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        text.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    text
}

/// Maskiert Text für LaTeX. Zeilenumbrüche werden zu Leerzeichen, dafür gibt es den Filter
/// `zeilen`.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '\\' => out.push_str(r"\textbackslash{}"),
            '{' | '}' | '$' | '&' | '#' | '_' | '%' => {
                out.push('\\');
                out.push(c);
            }
            '^' => out.push_str(r"\textasciicircum{}"),
            '~' => out.push_str(r"\textasciitilde{}"),
            // Mit babel ngerman ist " ein Kürzel für Umlaute und Trennhilfen
            '"' => out.push_str(r"\textquotedbl{}"),
            '<' => out.push_str(r"\textless{}"),
            '>' => out.push_str(r"\textgreater{}"),
            '|' => out.push_str(r"\textbar{}"),
            '€' => out.push_str(r"\euro{}"),
            // Sonderleerzeichen und unsichtbare Zeichen aus Word/Excel kennt pdflatex nicht
            '\u{a0}' => out.push('~'),
            '\u{2009}' | '\u{200a}' | '\u{202f}' => out.push_str(r"\,"),
            '\u{2000}'..='\u{2008}' | '\u{205f}' | '\u{3000}' => out.push(' '),
            '\u{ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}' => {}
            '\u{2010}' | '\u{2011}' => out.push('-'),
            '\u{2212}' => out.push_str(r"\textminus{}"),
            '\n' | '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn safe(text: String) -> Value {
    Value::from_safe_string(text)
}

fn date_arg(value: &str) -> Result<Date, Error> {
    Date::parse(value)
        .or_else(|| Date::parse_month(value))
        .ok_or_else(|| {
            Error::new(
                ErrorKind::InvalidOperation,
                format!("„{value}“ ist kein Datum (JJJJ-MM-TT)"),
            )
        })
}

/// Englisches Schreiben: die Vorlage setzt `sprache` auf "en"
fn english(state: &State) -> bool {
    state
        .lookup("sprache")
        .is_some_and(|value| value.as_str() == Some("en"))
}

/// Deutsche Zahl in englische Schreibweise: 1.234,56 → 1,234.56
fn swap_separators(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '.' => ',',
            ',' => '.',
            c => c,
        })
        .collect()
}

fn number(state: &State, text: String) -> String {
    if english(state) {
        swap_separators(&text)
    } else {
        text
    }
}

/// Die Filter richten sich nach `sprache`: Deutsch „1.234,56 €“, „16.12.2026“, Englisch
/// „€1,234.56“, „16 December 2026“.
fn add_filters(env: &mut Environment<'static>) {
    // Cent als Betrag mit Euro-Zeichen: 123456 → 1.234,56 €
    env.add_filter("euro", |state: &State, cents: i64| {
        let amount = number(state, format::amount(cents));
        safe(if english(state) {
            format!(r"\euro{{}}{amount}")
        } else {
            format!(r"{amount}~\euro{{}}")
        })
    });
    // Cent als Betrag ohne Zeichen: 123456 → 1.234,56
    env.add_filter("betrag", |state: &State, cents: i64| {
        number(state, format::amount(cents))
    });
    // Hundertstel ohne überflüssige Nullen: 12140 → 121,4
    env.add_filter("zahl", |state: &State, hundredths: i64| {
        number(state, format::decimal(hundredths))
    });
    // Hundertstel Prozent: 297 → 2,97 %
    env.add_filter("prozent", |state: &State, hundredths: i64| {
        safe(format!(
            r"{}~\%",
            number(state, format::decimal(hundredths))
        ))
    });
    // Hundertstel m²: 7250 → 72,5 m²
    env.add_filter("flaeche", |state: &State, hundredths: i64| {
        safe(format!(
            r"{}~m\textsuperscript{{2}}",
            number(state, format::decimal(hundredths))
        ))
    });
    // 2026-12-16 → 16.12.2026, englisch 16 December 2026
    env.add_filter(
        "datum",
        |state: &State, value: &str| -> Result<String, Error> {
            let date = date_arg(value)?;
            Ok(if english(state) {
                date.long_en()
            } else {
                date.to_string()
            })
        },
    );
    // 2026-12-16 → 16. Dezember 2026
    env.add_filter(
        "datum_lang",
        |state: &State, value: &str| -> Result<String, Error> {
            let date = date_arg(value)?;
            Ok(if english(state) {
                date.long_en()
            } else {
                date.long()
            })
        },
    );
    // 2027-03-01 oder 2027-03 → März 2027
    env.add_filter(
        "monat",
        |state: &State, value: &str| -> Result<String, Error> {
            let date = date_arg(value)?;
            Ok(if english(state) {
                date.month_name_en()
            } else {
                date.month_name()
            })
        },
    );
    // Mehrzeiliger Text mit Zeilenumbrüchen, z. B. die Anschrift
    env.add_filter("zeilen", |value: &str| {
        let lines: Vec<String> = value
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(escape)
            .collect();
        safe(lines.join("\\\\\n"))
    });
    // Mehrzeiliger Text als Absätze: Leerzeilen trennen Absätze, einfache Umbrüche bleiben
    env.add_filter("absaetze", |value: &str| {
        let paragraphs: Vec<String> = value
            .replace("\r\n", "\n")
            .split("\n\n")
            .map(|paragraph| {
                paragraph
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(escape)
                    .collect::<Vec<_>>()
                    .join("\\\\\n")
            })
            .filter(|paragraph| !paragraph.is_empty())
            .collect();
        safe(paragraphs.join("\n\n"))
    });
    // Freier Text: Absätze, Zeilenumbrüche und Aufzählungen mit „- “
    env.add_filter("text", |value: &str| safe(free_text(value)));
}

/// Marke einer Aufzählung am Zeilenanfang: „- “, „* “, „• “ oder „– “
fn bullet(line: &str) -> Option<&str> {
    ["- ", "* ", "• ", "– "]
        .iter()
        .find_map(|mark| line.strip_prefix(mark))
        .map(str::trim)
}

/// Freier Text als LaTeX: Leerzeilen trennen Absätze, einfache Zeilenumbrüche bleiben, Zeilen
/// mit „- “ am Anfang werden zur Aufzählung. Alles andere wird maskiert. Umbrüche als `\\{}` und
/// Punkte als `\item{}`, damit eine Zeile mit „[“ am Anfang kein optionales Argument wird.
pub fn free_text(value: &str) -> String {
    let text = value.replace("\r\n", "\n").replace('\r', "\n");
    let mut paragraphs = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            if !current.is_empty() {
                paragraphs.push(paragraph(&current));
                current.clear();
            }
        } else {
            current.push(line);
        }
    }
    if !current.is_empty() {
        paragraphs.push(paragraph(&current));
    }
    paragraphs.join("\n\n")
}

/// Ein Absatz aus Textzeilen und Aufzählungen
fn paragraph(lines: &[&str]) -> String {
    let mut out = String::new();
    let mut text: Vec<String> = Vec::new();
    let mut items: Vec<String> = Vec::new();
    let flush_text = |out: &mut String, text: &mut Vec<String>| {
        if !text.is_empty() {
            out.push_str(&text.join("\\\\{}\n"));
            out.push('\n');
            text.clear();
        }
    };
    let flush_items = |out: &mut String, items: &mut Vec<String>| {
        if !items.is_empty() {
            out.push_str("\\begin{itemize}\n");
            for item in items.iter() {
                out.push_str(&format!("\\item{{}} {item}\n"));
            }
            out.push_str("\\end{itemize}\n");
            items.clear();
        }
    };
    for line in lines {
        match bullet(line) {
            Some(item) => {
                flush_text(&mut out, &mut text);
                items.push(escape(item));
            }
            None => {
                flush_items(&mut out, &mut items);
                text.push(escape(line));
            }
        }
    }
    flush_text(&mut out, &mut text);
    flush_items(&mut out, &mut items);
    out.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_latex() {
        assert_eq!(
            escape(r"50% & $5 #1 a_b {x} \ ~ ^ €"),
            r"50\% \& \$5 \#1 a\_b \{x\} \textbackslash{} \textasciitilde{} \textasciicircum{} \euro{}"
        );
        assert_eq!(escape("Zeile\nzwei"), "Zeile zwei");
        assert_eq!(
            escape("z.\u{202f}B. 5\u{a0}m² a\u{200b}b \u{2212}3"),
            r"z.\,B. 5~m² ab \textminus{}3"
        );
    }

    #[test]
    fn free_text_paragraphs_and_lists() {
        assert_eq!(
            free_text(
                "Erste Zeile\r\n[zweite] & 50 %\n\n\nListe:\n- eins\n-  zwei #2\nDanach\n\n  "
            ),
            "Erste Zeile\\\\{}\n[zweite] \\& 50 \\%\n\nListe:\n\\begin{itemize}\n\\item{} eins\n\\item{} zwei \\#2\n\\end{itemize}\nDanach"
        );
        assert_eq!(
            free_text("-5 Grad\n- \\x"),
            "-5 Grad\n\\begin{itemize}\n\\item{} \\textbackslash{}x\n\\end{itemize}"
        );
        assert_eq!(free_text(" \n\n"), "");
    }

    #[test]
    fn renders_with_custom_syntax_and_filters() {
        let templates = Templates::new(PathBuf::from("/nicht/vorhanden"));
        let source = "<# Kommentar #>\n<% set x %><< name >>!<% endset %>\n<< x >>|<< name >>|<< 123456|euro >>|<< \"2027-03-01\"|monat >>|<< text|zeilen >>\n";
        let context = serde_json::json!({ "name": "M & M", "text": "Herr X\n\nWeg_1" });
        let rendered = templates
            .render("index.tex", &context, Some(("index.tex", source)))
            .unwrap();
        assert_eq!(
            rendered,
            "M \\& M!|M \\& M|1.234,56~\\euro{}|März 2027|Herr X\\\\\nWeg\\_1\n"
        );
        let error = templates
            .render("index.tex", &context, Some(("index.tex", "<< fehlt >>")))
            .unwrap_err();
        assert!(error.contains("undefined"), "{error}");
    }
}
