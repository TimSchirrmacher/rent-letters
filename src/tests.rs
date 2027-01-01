//! Schreiben, Automatik, Vorlagen und Versand gegen eine echte Datenbank mit Beispieldaten. Das
//! PDF liefert meist ein Ersatz; wo es auf den Satz ankommt, baut es pdflatex.

use common::{
    config::LetterConfig,
    date::Date,
    session::encode,
    testing::{Browser, Form, Page, TempDir, TestDb, latex},
};

use crate::{MIGRATIONS, auto, contract, due, form, mail, pages, tex::TEMPLATES, web};

const START: &str = "/objekte/schreiben/";

struct Service {
    browser: Browser,
    state: web::Shared,
    db: TestDb,
    dir: TempDir,
}

async fn open(db: TestDb) -> Service {
    open_with(db, latex::builder().await).await
}

async fn open_with(db: TestDb, builder_url: String) -> Service {
    let dir = TempDir::new();
    let config = LetterConfig {
        base: db.config("rent-letters"),
        data_dir: dir.path(),
        builder_url,
    };
    let state = web::AppState::new(&config).unwrap();
    state.files.prepare().await.unwrap();
    let app = web::app(&web::UI, pages::router(), state.clone());
    Service {
        browser: Browser::new(app),
        state,
        db,
        dir,
    }
}

fn new_letter(contract: i32, art: &str) -> String {
    format!("/objekte/schreiben/neu?vertrag={contract}&art={art}")
}

/// Füllt mehrere Felder mit demselben Namen der Reihe nach aus
fn fill_all(form: &mut Form, name: &str, values: &[&str]) {
    let fields = form.fields.iter_mut().filter(|(key, _)| key == name);
    let filled = fields
        .zip(values)
        .map(|(field, value)| field.1 = (*value).to_owned())
        .count();
    assert_eq!(filled, values.len(), "Felder {name}");
}

fn values(form: &Form, name: &str) -> Vec<String> {
    let fields = form.fields.iter().filter(|(key, _)| key == name);
    fields.map(|(_, value)| value.clone()).collect()
}

impl Service {
    /// Leeres Formular für ein neues Schreiben
    async fn form(&self, contract: i32, art: &str) -> Form {
        let path = new_letter(contract, art);
        self.browser.get(&path).await.ok().form(&path)
    }

    /// Drückt einen Knopf, nach dem das Formular wieder erscheint
    async fn press(&self, form: &Form, button: &str) -> Page {
        let mut form = form.clone();
        form.press(button);
        self.browser.submit(&form).await.ok()
    }

    /// Wie `press`, mit dem Wert eines Knopfs
    async fn act(&self, form: &Form, action: &str) -> Page {
        let mut form = form.clone();
        form.fields.push(("aktion".into(), action.into()));
        self.browser.submit(&form).await.ok()
    }

    /// Erzeugt das Schreiben und öffnet seine Seite
    async fn write(&self, form: &Form) -> Page {
        let mut form = form.clone();
        form.press("Schreiben erzeugen");
        let page = self.browser.submit(&form).await;
        self.browser.follow(&page).await.ok()
    }

    /// Freies Schreiben, das keine Fristen kennt
    async fn free_letter(&self, contract: i32) -> Page {
        let mut form = self.form(contract, "frei").await;
        form.set("betreff", "Wartung der Heizung")
            .set("freitext", "am Montag kommt die Firma Muster.");
        self.write(&form).await
    }

    async fn tex(&self, letter: i32) -> String {
        let page = self.browser.get(&format!("{START}{letter}/tex")).await;
        assert_eq!(
            page.header("content-type"),
            "application/x-tex; charset=utf-8"
        );
        page.html()
    }

    /// Dateien der Schreiben im Datenverzeichnis
    fn files(&self) -> Vec<String> {
        let mut found = Vec::new();
        let mut open = vec![self.dir.path().join("schreiben")];
        while let Some(path) = open.pop() {
            if path.is_dir() {
                open.extend(std::fs::read_dir(path).unwrap().map(|e| e.unwrap().path()));
            } else {
                found.push(path.file_name().unwrap().to_str().unwrap().to_owned());
            }
        }
        found.sort();
        found
    }

    /// Künftige Sollmieten: „2027-03 646.25 170.00 comparable“
    fn future_rents(&self, contract: i32) -> Vec<String> {
        self.db.list(&format!(
            "SELECT to_char(valid_from, 'YYYY-MM') || ' ' || round(base_rent, 2) || ' '
                    || round(prepayment, 2) || ' ' || reason
             FROM rent_check.amounts WHERE contract_id = {contract} AND valid_from > current_date
             ORDER BY valid_from"
        ))
    }

    fn letters(&self) -> i64 {
        self.db.get("SELECT count(*) FROM rent_letters.letters")
    }

    /// Ergebnis eines Laufs der Automatik
    async fn automatic(&self) -> String {
        auto::run_logged(&self.state).await;
        self.db
            .get("SELECT last_result FROM rent_letters.automation WHERE last_run IS NOT NULL")
    }
}

#[tokio::test]
async fn migrates() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
    TestDb::check_migrations("rent-letters", "rent_letters", MIGRATIONS, dir).await;
}

#[tokio::test]
async fn keeps_the_sender() {
    let s = open(TestDb::new()).await;
    let missing = "Vor dem ersten Schreiben bitte den Absender eintragen";
    s.browser.get(START).await.ok().shows(missing);

    let page = "/objekte/schreiben/absender";
    let back = new_letter(1, "index");
    let from_letter = format!("{page}?zurueck={}", encode(&back));
    let opened = s.browser.get(&from_letter).await.ok();
    assert!(opened.links().contains(&back));
    let mut form = opened.form(page);
    form.set("name", "  Max Vermieter ")
        .set("unterschrift", "Max Vermieter\n\n Mia Vermieter \n3\n4\n5")
        .set("mietrecht_ab", "31.02.2027");
    let failed = s.browser.submit(&form).await.ok();
    assert_eq!(
        failed.errors(),
        "Name, Straße, PLZ und Ort werden für den Briefkopf gebraucht. \
         Mietrecht II: „31.02.2027“ ist kein gültiges Datum (TT.MM.JJJJ)."
    );
    let mut form = failed.form(page);
    assert_eq!(form.get("name"), "Max Vermieter");
    assert_eq!(form.get("mietrecht_ab"), "31.02.2027");
    assert_eq!(form.get("zurueck"), back);
    form.set("strasse", "Hauptstraße 3")
        .set("plz", "12345")
        .set("ort", "Musterstadt")
        .set("mietrecht_ab", "17.12.2026")
        .check("mehrere", "ja");
    let failed = s.browser.submit(&form).await.ok();
    assert!(
        failed.errors().starts_with(
            "Mietrecht II: Der Bundestag hat das Gesetz erst am 17.12.2026 beschlossen"
        )
    );
    let mut form = failed.form(page);
    form.set("mietrecht_ab", "1.2.2027");
    assert_eq!(s.browser.submit(&form).await.redirect(), back);

    let page = s.browser.get(page).await.ok();
    let mut form = page.form("/objekte/schreiben/absender");
    assert_eq!(
        form.get("unterschrift"),
        "Max Vermieter\nMia Vermieter\n3\n4"
    );
    assert_eq!(form.get("mehrere"), "ja");
    assert_eq!(form.get("mietrecht_ab"), "01.02.2027");
    s.browser.get(START).await.ok().hides(missing);

    // Zurück geht es nur zu eigenen Seiten
    form.set("zurueck", "https://example.org/")
        .set("mietrecht_ab", "")
        .uncheck("mehrere");
    let saved = s.browser.submit(&form).await;
    s.browser
        .follow(&saved)
        .await
        .ok()
        .shows("Absender gespeichert.");
    assert!(s.db.get::<bool>("SELECT tenancy_reform IS NULL FROM rent_letters.settings"));
}

#[tokio::test]
async fn asks_for_the_comparative_rent() {
    let s = open(TestDb::with_sample_data()).await;
    due::refresh_logged(&s.state).await;
    let waiting = "SELECT count(*) FROM rent_letters.due WHERE ref_id = 1";
    assert_eq!(s.db.get::<i64>(waiting), 1);

    let mut form = s.form(1, "vergleich").await;
    assert_eq!(form.get("flaeche"), "62,50");
    let receipt = Date::parse(form.get("zugang")).unwrap();
    // Dritter Monat nach Zugang, Zustimmung bis zum Tag davor
    let from = receipt.first_of_month().add_months(3);
    let page = s.press(&form, "Schreiben erzeugen").await;
    page.shows("Ortsübliche Vergleichsmiete je m² fehlt.")
        .shows("Mindestens drei vergleichbare Wohnungen angeben");

    // Drei Wohnungen aus dem eigenen Bestand, die ähnlichste Fläche zuerst, ohne Mieternamen
    for _ in 0..3 {
        let page = s.press(&form, "Übernehmen").await;
        form = page.form(&form.action);
    }
    let homes = form.get("wohnungen").to_owned();
    let homes: Vec<&str> = homes.lines().collect();
    assert_eq!(homes.len(), 3);
    assert!(homes[0].starts_with("Musterweg 1, 12345 Musterstadt, Wohnung EG rechts"));
    assert!(homes[0].contains("71 m²") && homes[0].ends_with("Nettokaltmiete 11,01 € je m²"));
    assert!(homes[1].contains("48,5 m²") && homes[1].ends_with("Nettokaltmiete 10,72 € je m²"));
    // 960 € ohne die Einbauküche von 50 €, geteilt durch 88 m²
    assert!(homes[2].contains("88 m²") && homes[2].ends_with("Nettokaltmiete 10,34 € je m²"));
    assert!(
        !homes
            .iter()
            .any(|home| home.contains("Beispiel") || home.contains("Berg"))
    );

    let page = s.press(&form, "Prüfen").await;
    assert_eq!(page.errors(), "");
    // 10,34 € × 62,5 m², die Kappungsgrenze sind 590 € + 20 %
    page.shows("Prüfung: alles in Ordnung")
        .shows("10,34 € je m² (niedrigste Miete der Vergleichswohnungen)")
        .shows("Höchstens möglich 646,25 € (+4,23 %)")
        .shows(&format!("Neue Miete ab {from}"))
        .shows(&format!("Zustimmung bis {}", from.add_days(-1)));
    assert!(page.with_class("computed-values")[0].contains("Kappungsgrenze 708,00 €"));
    assert_eq!(s.letters(), 0);

    let page = s.write(&page.form(&form.action)).await;
    let month = from.short_month();
    page.shows(&format!(
        "Schreiben erzeugt. Die neue Kaltmiete ab {month} steht in der Eingangskontrolle."
    ))
    .shows("620,00 € → 646,25 € (+26,25 €)")
    .shows("816,25 € mit 170,00 € Vorauszahlung");
    assert_eq!(
        s.future_rents(1),
        [format!("{} 646.25 170.00 comparable", from.iso_month())]
    );
    let note: String = s.db.get(
        "SELECT note FROM rent_check.amounts WHERE contract_id = 1 AND valid_from > current_date",
    );
    assert!(note.starts_with("Mieterhöhungsverlangen vom "), "{note}");
    assert_eq!(s.db.get::<i64>(waiting), 0);
    let send_by: String = s.db.get("SELECT send_by::text FROM rent_letters.letters");
    assert_eq!(send_by, receipt.iso());

    let tex = s.tex(1).await;
    assert!(tex.contains("646,25") && tex.contains("Erika Muster"));
    let pdf = s.browser.get("/objekte/schreiben/1/pdf").await;
    assert_eq!(
        (pdf.status.as_u16(), pdf.header("content-type")),
        (200, "application/pdf")
    );
    assert!(
        pdf.header("content-disposition")
            .starts_with("inline; filename=\"0001_")
    );
    assert_eq!(pdf.html().as_bytes(), latex::PDF);
    let pdf = s.browser.get("/objekte/schreiben/1/pdf?download=1").await;
    assert!(
        pdf.header("content-disposition")
            .starts_with("attachment; ")
    );
    let row = s
        .browser
        .get(START)
        .await
        .ok()
        .row(&s.db.day(0).to_string());
    assert_eq!(row[1], format!("Vergleichsmiete zustellen bis {receipt}"));
    assert_eq!(row[5..8], ["620,00 € → 646,25 €", "hinterlegt", "–"]);

    // Bearbeiten ersetzt die Dateien und die Sollmiete
    let before = s.files();
    assert_eq!(before.len(), 2);
    let edit = "/objekte/schreiben/1/bearbeiten";
    let mut form = s.browser.get(edit).await.ok().form(edit);
    assert_eq!(form.get("hinterlegen"), "ja");
    form.set("prozent", "3")
        .set("datum", &s.db.day(1).to_string());
    form.press("Neu erzeugen");
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows("620,00 € → 638,60 € (+18,60 €)");
    assert_eq!(s.letters(), 1);
    let after = s.files();
    assert!(after.len() == 2 && after.iter().all(|file| !before.contains(file)));
    assert_eq!(
        s.future_rents(1),
        [format!("{} 638.60 170.00 comparable", from.iso_month())]
    );

    // Löschen nur mit Haken, die Sollmiete bleibt
    let form = page.form("/objekte/schreiben/1/loeschen");
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows("Zum Löschen bitte das Häkchen setzen.");
    let mut form = page.form("/objekte/schreiben/1/loeschen");
    form.check("bestaetigt", "ja");
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows("Schreiben und Dateien gelöscht.")
        .shows("Noch keine Schreiben.");
    assert!(s.files().is_empty());
    assert_eq!(s.future_rents(1).len(), 1);
}

#[tokio::test]
async fn reminds_of_the_next_step() {
    let s = open(TestDb::with_sample_data()).await;
    let form = s.form(3, "staffel").await;
    let step = s.db.month(10);
    assert_eq!(form.get("ab"), step.iso_month());
    assert_eq!(
        form.options("ab"),
        [
            (
                s.db.month(-2).iso_month(),
                format!(
                    "{}: 960,00 € (+30,00 €), zuletzt",
                    s.db.month(-2).short_month()
                )
            ),
            (
                step.iso_month(),
                format!("{}: 990,00 € (+30,00 €)", step.short_month())
            ),
        ]
    );
    // Andere Stufe gewählt: htmx lädt ihre Miete nach
    let mut other = form.clone();
    other.set("ab", &s.db.month(-2).iso_month());
    other.fields.push(("aktion".into(), "vorschau".into()));
    let page = s.browser.submit(&other).await.ok();
    assert_eq!(
        page.with_class("computed-values"),
        ["Neue Kaltmiete 960,00 € bisher 930,00 €"]
    );

    let page = s.write(&form).await;
    page.shows("Stufe steht schon als vereinbarte Sollmiete in der Eingangskontrolle")
        .shows("960,00 € → 990,00 € (+30,00 €)")
        .hides("In der Eingangskontrolle hinterlegen");
    let tex = s.tex(1).await;
    assert!(
        tex.contains("Einbauküche") && tex.contains("940,00"),
        "Wohnung ohne Küche"
    );
    // Hinterlegen geht auch von Hand nicht: die Stufe steht schon dort
    let direct = s
        .browser
        .post("/objekte/schreiben/1/hinterlegen", &[])
        .await;
    assert_eq!(direct.redirect(), "/objekte/schreiben/1");
    assert!(
        !s.db
            .get::<bool>("SELECT recorded FROM rent_letters.letters")
    );
    let send_by: String = s.db.get("SELECT send_by::text FROM rent_letters.letters");
    assert_eq!(send_by, step.add_months(-1).iso());
    // Eine Art, die nicht zur Staffelmiete passt
    let wrong = new_letter(3, "vergleich");
    s.browser
        .get(&wrong)
        .await
        .ok()
        .form(&new_letter(3, "staffel"));
    let posted = s.browser.post(&wrong, &[("aktion", "erzeugen")]).await;
    assert_eq!(posted.redirect(), "/objekte/schreiben/neu?vertrag=3");
}

#[tokio::test]
async fn adjusts_an_index_rent() {
    let s = open(TestDb::with_sample_data()).await;
    let new_rent: String = s.db.insert(
        "SELECT replace(round(781.50 * new.value / old.value, 2)::text, '.', ',')
         FROM indices.vpi old, indices.vpi new
         WHERE old.month = $1::text::date AND new.month = $2::text::date",
        &[&s.db.month(-17).iso(), &s.db.month(-2).iso()],
    );
    let form = s.form(2, "index").await;
    assert_eq!(form.get("index_alt_monat"), s.db.month(-17).short_month());
    assert_eq!(form.get("index_neu_monat"), s.db.month(-2).short_month());
    let from = Date::parse(form.get("zugang"))
        .unwrap()
        .first_of_month()
        .add_months(2);

    let mut wrong = form.clone();
    wrong.set("index_neu_monat", &s.db.month(-18).short_month());
    s.press(&wrong, "Prüfen")
        .await
        .shows("Der neue Indexwert muss aus einem späteren Monat stammen als der bisherige.");

    let page = s.write(&form).await;
    page.shows(&format!("781,50 € → {new_rent} €"));
    assert_eq!(
        s.future_rents(2),
        [format!(
            "{} {} 170.00 index",
            from.iso_month(),
            new_rent.replace(',', ".")
        )]
    );
    let index_month: String = s.db.get(
        "SELECT index_month::text FROM rent_check.amounts
         WHERE contract_id = 2 AND valid_from > current_date",
    );
    assert_eq!(index_month, s.db.month(-2).iso());

    // Danach ist erst wieder ein neuer Indexwert nötig
    let page = s
        .press(&s.form(2, "index").await, "Schreiben erzeugen")
        .await;
    assert!(page.errors().contains("Es gibt nichts anzupassen."));
    let overview = s.browser.get(START).await.ok();
    overview.shows(&format!(
        "vereinbart ab {}: {new_rent} €",
        from.short_month()
    ));
}

#[tokio::test]
async fn limits_an_index_rent_since_the_reform() {
    let s = open(TestDb::with_sample_data()).await;
    // Im ersten der 15 Monate seit der letzten Anpassung um 5 %, danach unverändert
    s.db.run(&format!(
        "UPDATE indices.vpi SET value = 100 WHERE month = '{}';
         UPDATE indices.vpi SET value = 105 WHERE month > '{}';
         UPDATE rent_letters.settings SET tenancy_reform = current_date",
        s.db.month(-17).iso(),
        s.db.month(-17).iso()
    ));
    let page = s
        .press(&s.form(2, "index").await, "Schreiben erzeugen")
        .await;
    assert!(
        page.errors().contains("„Gesenkte Kappungsgrenze“"),
        "{}",
        page.errors()
    );
    s.db.run("UPDATE properties.properties SET reduced_cap = true");
    let form = s.form(2, "index").await;
    let page = s.press(&form, "Prüfen").await;
    page.shows("+5 %, davon zählt +4 %");
    // 781,50 € × 1,04
    s.write(&form).await.shows("781,50 € → 812,76 €");
}

#[tokio::test]
async fn passes_on_a_falling_index() {
    let s = open(TestDb::with_sample_data()).await;
    s.db.run(
        "UPDATE indices.vpi SET value = 100 WHERE month = (SELECT max(month) FROM indices.vpi);
              UPDATE indices.vpi SET value = 110 WHERE month = (SELECT index_month
                  FROM rent_check.amounts WHERE contract_id = 2 ORDER BY valid_from DESC LIMIT 1)",
    );
    // Eine Senkung verlangt der Mieter, die Automatik erklärt sie nicht
    assert_eq!(s.automatic().await, "nichts fällig");
    let form = s.form(2, "index").await;
    s.press(&form, "Prüfen")
        .await
        .shows("Der Index ist gesunken (110 → 100): Die Kaltmiete sinkt.");
    // 781,50 € × 100 / 110
    s.write(&form).await.shows("781,50 € → 710,45 € (−71,05 €)");
}

#[tokio::test]
async fn takes_index_values_by_hand_without_the_official_ones() {
    let s = open(TestDb::with_sample_data()).await;
    s.db.lock("indices");
    let mut form = s.form(2, "index").await;
    form.set("index_neu_monat", &s.db.month(-1).short_month())
        .set("index_alt", "118,0")
        .set("index_neu", "120,5");
    // 781,50 € × 120,5 / 118
    let page = s.write(&form).await;
    page.shows("781,50 € → 798,06 € (+16,56 €)");
}

#[tokio::test]
async fn agrees_on_a_graduated_rent() {
    let s = open_with(TestDb::with_sample_data(), latex::real_builder().await).await;
    let mut form = s.form(7, "staffelvereinbarung").await;
    assert_eq!(form.get("sprache"), "en");
    let months = |list: &[i32]| -> Vec<String> {
        list.iter()
            .map(|month| s.db.month(*month).short_month())
            .collect()
    };
    assert_eq!(values(&form, "staffel_monat"), months(&[2, 14, 26]));
    s.press(&form, "Prüfen").await.shows(&format!(
        "Stufe ab {}: bitte die Miete angeben.",
        months(&[2])[0]
    ));

    // Zeilen hinzufügen und entfernen geht auch ohne JavaScript
    fill_all(&mut form, "staffel_betrag", &["540", "560", "580"]);
    form = s.press(&form, "+ Stufe").await.form(&form.action);
    fill_all(
        &mut form,
        "staffel_monat",
        &[&months(&[2, 14, 26])[..], &months(&[31])]
            .concat()
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    );
    fill_all(&mut form, "staffel_betrag", &["540", "560", "580", "600"]);
    form = s.press(&form, "Entfernen").await.form(&form.action);
    assert_eq!(values(&form, "staffel_betrag"), ["560", "580", "600"]);
    s.press(&form, "Prüfen")
        .await
        .shows("liegt weniger als ein Jahr.");
    let last = s.db.month(38).short_month();
    fill_all(
        &mut form,
        "staffel_monat",
        &[&months(&[14])[0], &months(&[26])[0], &last],
    );

    let page = s.write(&form).await;
    page.shows("Eingangskontrolle nicht hinterlegt")
        .shows(&format!("ab {last}: 600,00 €"));
    assert!(
        s.future_rents(7).is_empty(),
        "gilt erst mit der Unterschrift"
    );
    let form = page.form("/objekte/schreiben/1/hinterlegen");
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows(&format!(
        "Die Staffelmiete ab {} steht mit 3 Stufen in der Eingangskontrolle.",
        months(&[14])[0]
    ))
    .shows("Eingangskontrolle hinterlegt");
    let step = |month: i32, rent: &str| {
        format!(
            "{} {rent}.00 140.00 graduated",
            s.db.month(month).iso_month()
        )
    };
    assert_eq!(
        s.future_rents(7),
        [step(14, "560"), step(26, "580"), step(38, "600")]
    );
    let term =
        "SELECT kind || ' ' || valid_from || ' ' || agreed_on || ' ' || (valid_until IS NULL)
                FROM rent_check.terms WHERE contract_id = 7";
    assert_eq!(
        s.db.get::<String>(term),
        format!(
            "graduated {} {} true",
            s.db.month(14).iso(),
            s.db.day(0).iso()
        )
    );
}

#[tokio::test]
async fn agrees_on_a_graduated_rent_with_components() {
    let s = open_with(TestDb::with_sample_data(), latex::real_builder().await).await;
    let mut form = s.form(1, "staffelvereinbarung").await;
    form = s.press(&form, "+ Komponente").await.form(&form.action);
    form.set("komponente_bezeichnung", "Gartennutzung & Schuppen")
        .set("komponente_betrag", "20")
        .set("grundmiete", "630")
        .set("vorauszahlung", "180")
        .set("ab", &s.db.month(1).short_month())
        .set("laufzeit_bis", &s.db.month(36).short_month())
        .check("hinterlegen", "ja");
    form = s.press(&form, "Entfernen").await.form(&form.action);
    assert!(
        !form.has("komponente_betrag"),
        "die einzige Komponente ist weg"
    );
    form = s.press(&form, "+ Komponente").await.form(&form.action);
    form.set("komponente_bezeichnung", "Gartennutzung & Schuppen")
        .set("komponente_betrag", "20");
    fill_all(
        &mut form,
        "staffel_monat",
        &[
            &s.db.month(13).short_month(),
            &s.db.month(25).short_month(),
            "",
        ],
    );
    fill_all(&mut form, "staffel_betrag", &["670", "690,50"]);

    let page = s.write(&form).await;
    page.shows("steht mit 3 Stufen in der Eingangskontrolle.");
    let row = |month: i32, rent: &str| {
        format!("{} {rent} 180.00 graduated", s.db.month(month).iso_month())
    };
    assert_eq!(
        s.future_rents(1),
        [row(1, "650.00"), row(13, "670.00"), row(25, "690.50")]
    );
    let until: String =
        s.db.get("SELECT valid_until::text FROM rent_check.terms WHERE contract_id = 1");
    assert_eq!(until, s.db.month(36).iso());
    // Die Eingangskontrolle hat für freie Teile keinen Platz, sie stehen im Vermerk
    let note: String = s.db.insert(
        "SELECT note FROM rent_check.amounts WHERE contract_id = 1 AND valid_from = $1::text::date",
        &[&s.db.month(1).iso()],
    );
    assert!(
        note.contains("[Zusammensetzung: ") && note.contains("Gartennutzung"),
        "{note}"
    );
    let kept: i64 =
        s.db.get("SELECT count(*) FROM rent_letters.compositions WHERE contract_id = 1");
    assert_eq!(kept, 3);
}

#[tokio::test]
async fn agrees_on_an_index_rent() {
    let s = open_with(TestDb::with_sample_data(), latex::real_builder().await).await;
    let part: i32 = s.db.get(
        "INSERT INTO properties.unit_parts (unit_id, kind, name)
         VALUES (1, 'garden', 'Gartenanteil') RETURNING id",
    );
    // Ohne Änderung der Miete bekommt nur die Vertragsart einen Eintrag
    let mut form = s.form(1, "indexvereinbarung").await;
    let latest = s.db.month(-2);
    assert_eq!(form.get("index_alt_monat"), latest.short_month());
    form.check("hinterlegen", "ja");
    let start = s.db.month(1);
    let page = s.write(&form).await;
    page.shows(&format!(
        "Die Indexmiete ab {} steht als Vertragsart in der Eingangskontrolle.",
        start.short_month()
    ));
    assert!(s.future_rents(1).is_empty());
    let term = "SELECT kind || ' ' || valid_from FROM rent_check.terms WHERE contract_id = 1";
    assert_eq!(s.db.get::<String>(term), format!("index {}", start.iso()));
    let base: String = s.db.get(
        "SELECT index_month::text FROM rent_check.amounts
         WHERE contract_id = 1 ORDER BY valid_from DESC LIMIT 1",
    );
    assert_eq!(base, latest.iso());

    // Dieselbe Vereinbarung mit einer Komponente der Einheit, ihr Name kommt aus den Objekten
    let edit = "/objekte/schreiben/1/bearbeiten";
    let mut form = s.browser.get(edit).await.ok().form(edit);
    form = s.press(&form, "+ Komponente").await.form(edit);
    form.set("komponente_betrag", "20")
        .set("komponente_teil", &part.to_string());
    form.press("Neu erzeugen");
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows("steht als Vertragsart mit ihrer Miete in der Eingangskontrolle.");
    assert_eq!(
        s.future_rents(1),
        [format!("{} 640.00 170.00 index", start.iso_month())]
    );
    let parts: String = s.db.get(
        "SELECT part_id || ' ' || valid_from || ' ' || round(rent, 2)
         FROM rent_check.amount_parts WHERE contract_id = 1",
    );
    assert_eq!(parts, format!("{part} {} 20.00", start.iso()));
    assert!(s.tex(1).await.contains("Gartenanteil"));
}

#[tokio::test]
async fn passes_on_the_costs_of_a_modernisation() {
    let s = open(TestDb::with_sample_data()).await;
    let mut form = s.form(1, "modernisierung").await;
    let from = Date::parse(form.get("zugang"))
        .unwrap()
        .first_of_month()
        .add_months(3);
    form.set("mod_massnahmen", "Dämmung der Fassade\nNeue Fenster")
        .set("mod_abschluss", &s.db.month(-1).to_string())
        .set("mod_kosten", "30.000")
        .set("mod_instandhaltung", "5000")
        .set("mod_drittmittel", "1000")
        .set("mod_flaeche_gesamt", "620");
    // 24.000 € × 62,5 / 620 m² = 2.419,35 €, davon 8 % im Jahr
    let page = s.press(&form, "Prüfen").await;
    page.shows("Umlagefähige Kosten 24.000,00 €")
        .shows("Anteil der Wohnung 2.419,35 €")
        .shows("8 % im Jahr 193,55 € = 16,13 € im Monat");
    s.write(&form).await.shows("620,00 € → 636,13 € (+16,13 €)");
    assert_eq!(
        s.future_rents(1),
        [format!("{} 636.13 170.00 modernization", from.iso_month())]
    );

    // Beim Heizungstausch mit Förderung fragt das Formular nach der Gas- oder Ölheizung
    let mut form = s.form(1, "modernisierung").await;
    form.set("mod_heizung", "foerderung")
        .check("mod_vereinfacht", "ja");
    form.fields.push(("aktion".into(), "vorschau".into()));
    let page = s.browser.submit(&form).await.ok();
    page.shows("Ankündigung nennt das vereinfachte Verfahren")
        .hides("Davon Gas- oder Ölheizung");
    assert_eq!(page.errors(), "", "die Vorschau prüft noch nicht");
    let mut form = page.form(&form.action);
    form.uncheck("mod_vereinfacht");
    form.fields.push(("aktion".into(), "vorschau".into()));
    s.browser
        .submit(&form)
        .await
        .ok()
        .shows("Davon Gas- oder Ölheizung");
}

#[tokio::test]
async fn writes_a_free_letter() {
    let s = open_with(TestDb::with_sample_data(), latex::real_builder().await).await;
    // Geht auch nach dem Ende des Mietverhältnisses
    let mut form = s.form(4, "frei").await;
    assert_eq!(form.get("ort"), "Musterstadt");
    s.press(&form, "Schreiben erzeugen")
        .await
        .shows("Betreff fehlt.")
        .shows("Text des Schreibens fehlt.");
    form.set("betreff", "Kaution & Schlüssel").set(
        "freitext",
        "wir zahlen 100 % der Kaution zurück.\n\n- Schlüssel #1\n- Schlüssel_2",
    );
    let page = s.write(&form).await;
    page.shows("Betreff Kaution & Schlüssel").hides("Kaltmiete");
    assert_eq!(
        page.forms()
            .iter()
            .filter(|f| f.action.ends_with("hinterlegen"))
            .count(),
        0
    );
    assert!(s.tex(1).await.contains(r"Kaution \& Schlüssel"));
    let pdf = s.browser.get("/objekte/schreiben/1/pdf").await;
    assert!(pdf.html().starts_with("%PDF"));
    let direct = s
        .browser
        .post("/objekte/schreiben/1/hinterlegen", &[])
        .await;
    assert_eq!(direct.redirect(), "/objekte/schreiben/1");
    let row = s.browser.get(START).await.ok().row("Sara Winter");
    assert_eq!(row[1], "Freies Schreiben Kaution & Schlüssel");
    assert_eq!(row[4..7], ["–", "–", "nicht nötig"]);
}

/// Die Ansprache kommt vom Mietverhältnis und gilt für Brief und Mail, im Formular wechselt die
/// Anrede gleich mit
#[tokio::test]
async fn addresses_tenants_personally() {
    let s = open(TestDb::with_sample_data()).await;
    s.db.run(
        "UPDATE rent_check.contracts SET informal = true WHERE id = 3;
         UPDATE mail.status SET configured = true",
    );
    let formal = s.form(4, "frei").await;
    assert_eq!(formal.get("ansprache"), "sie");
    let mut form = s.form(3, "frei").await;
    form.set("betreff", "Wartung")
        .set("freitext", "am Montag kommt die Firma Muster.");
    let greeting = form.get("anrede").to_owned();
    assert!(greeting.starts_with("Hallo Jonas"), "{greeting}");
    assert_eq!(
        (form.get("ansprache"), form.get("gruss")),
        ("du", "Viele Grüße")
    );

    form.set("ansprache", "sie");
    let changed = s.act(&form, "vorschau").await.form(&form.action);
    assert!(changed.get("anrede").contains("Berg"));
    assert!(!changed.get("anrede").starts_with("Hallo"));
    assert_eq!(changed.get("gruss"), "Mit freundlichen Grüßen");
    let mut changed = changed;
    changed.set("ansprache", "du");
    let back = s.act(&changed, "vorschau").await.form(&form.action);
    assert_eq!(back.get("anrede"), greeting);

    s.write(&back).await;
    assert!(s.tex(1).await.contains(&greeting));
    let page = s.browser.get("/objekte/schreiben/1").await.ok();
    let send = page.form("/objekte/schreiben/1/mail");
    s.browser.submit(&send).await.redirect();
    let body: String =
        s.db.get("SELECT body FROM mail.messages WHERE service = 'rent_letters'");
    assert!(body.starts_with(&greeting), "{body}");
    assert!(body.contains("anbei erhältst du") && body.contains("Viele Grüße"));

    // Eine eigene Vorlage von vorher schreibt weiter „Sie“, das Programm sagt es
    let path = "/objekte/schreiben/vorlagen/staffel.tex";
    s.browser
        .upload(path, "staffel.tex", b"Ihre Miete steigt.")
        .await
        .redirect();
    let page = s.act(&s.form(3, "staffel").await, "pruefen").await;
    page.shows("staffel.tex");
}

/// Jonas Berg (3) schuldet zwei Mieten, die vorletzte zum Teil
fn owes(s: &Service) {
    s.db.run(&format!(
        "DELETE FROM rent_check.arrears;
         INSERT INTO rent_check.arrears (contract_id, tenant, amount, since, due_date, termination)
         VALUES (3, 'Jonas Berg', 1500, '{0}', '{0}', 'Der Rückstand reicht für eine fristlose Kündigung: …');
         INSERT INTO rent_check.arrear_months (contract_id, month, open)
         VALUES (3, '{0}', 300), (3, '{1}', 1100)",
        s.db.month(-2).iso(),
        s.db.month(-1).iso()
    ));
}

#[tokio::test]
async fn reminds_of_open_rents() {
    let s = open_with(TestDb::with_sample_data(), latex::real_builder().await).await;
    owes(&s);
    let path = new_letter(3, "mahnung");
    let page = s.browser.get(&path).await.ok();
    page.shows("Der Rückstand reicht für eine fristlose Kündigung")
        .hides("Sollmieten in der Eingangskontrolle");
    let mut form = page.form(&path);
    let months = [s.db.month(-2), s.db.month(-1)];
    assert_eq!(
        values(&form, "staffel_monat"),
        months.map(|month| month.short_month())
    );
    assert_eq!(values(&form, "staffel_betrag"), ["300,00", "1100,00"]);
    // Was vor den kontrollierten Monaten offen war
    assert_eq!(
        (form.get("mahn_weiteres"), form.get("mahn_weiteres_betrag")),
        ("Früherer Rückstand", "100,00")
    );
    assert_eq!(form.get("mahn_stufe"), "erinnerung");
    form.set("mahn_frist", "");
    s.press(&form, "Prüfen").await.shows("Zahlungsfrist fehlt");
    let deadline = s.db.day(14);
    form.set("mahn_frist", &deadline.to_string());
    s.press(&form, "Prüfen")
        .await
        .shows("alles in Ordnung")
        .shows("Zusammen 1.500,00 €");
    let page = s.write(&form).await;
    page.shows(&format!(
        "Betreff Zahlungserinnerung: 1.500,00 € bis {deadline}"
    ))
    .hides("hinterlegen");
    let tex = s.tex(1).await;
    assert!(tex.contains("Früherer Rückstand") && tex.contains("1.500,00"));
    let pdf = s.browser.get("/objekte/schreiben/1/pdf").await;
    assert!(pdf.html().starts_with("%PDF"));
    let row = s.browser.get(START).await.ok().row("Jonas Berg");
    assert!(row[1].starts_with("Zahlungserinnerung Zahlungserinnerung: 1.500,00 €"));

    // Noch nicht verschickt: das nächste ist wieder eine Erinnerung
    let form = s.form(3, "mahnung").await;
    assert_eq!(form.get("mahn_stufe"), "erinnerung");
    let mut sent = page.form("/objekte/schreiben/1/verschickt");
    sent.set("datum", &s.db.day(0).iso());
    s.browser.submit(&sent).await;
    let mut form = s.form(3, "mahnung").await;
    assert_eq!(form.get("mahn_stufe"), "mahnung");
    assert_eq!(form.get("mahn_bezug"), s.db.day(0).to_string());
    // Letzte Mahnung mit Zinsen, auf Englisch
    form.check("mahn_zinsen", "ja")
        .set("mahn_stufe", "letzte")
        .set("sprache", "en");
    s.press(&form, "Prüfen").await.shows("Verzugszinsen");
    s.write(&form).await.shows("Letzte Mahnung: 1.500,00 €");
    let tex = s.tex(2).await;
    assert!(tex.contains("Final demand for payment") && tex.contains("Default interest until"));
}

#[tokio::test]
async fn reminds_without_known_arrears() {
    let s = open(TestDb::with_sample_data()).await;
    s.db.run("DROP TABLE rent_check.arrear_months; DROP TABLE indices.base_rates");
    // Auch nach dem Auszug
    let path = new_letter(4, "mahnung");
    let page = s.browser.get(&path).await.ok();
    page.shows("kein Rückstand bekannt");
    let mut form = page.form(&path);
    form.check("mahn_zinsen", "ja");
    form.fields
        .push(("staffel_monat".into(), s.db.month(-3).short_month()));
    form.fields.push(("staffel_betrag".into(), "250".into()));
    let page = s.press(&form, "Prüfen").await;
    assert!(page.errors().contains("fehlt der Basiszinssatz"));
    let mut form = page.form(&path);
    form.uncheck("mahn_zinsen");
    s.write(&form)
        .await
        .shows("Zahlungserinnerung: 250,00 € bis");
}

/// Sara Winter (4) ist ausgezogen, 1.440 € Kaution und 21,60 € Zinsen sind da
#[tokio::test]
async fn settles_a_deposit() {
    let s = open_with(TestDb::with_sample_data(), latex::real_builder().await).await;
    s.db.run(
        "INSERT INTO rent_check.deposit_entries (contract_id, booked_on, kind, amount, note)
         VALUES (4, current_date - 5, 'deduction', 40, 'Schlüssel'),
                (4, current_date - 5, 'payout', 100, ''), (4, current_date - 4, 'payout', 200, '')",
    );
    let balance = "SELECT trim_scale(sum(CASE WHEN kind IN ('payment', 'interest') THEN amount
                                              ELSE -amount END))::text
                   FROM rent_check.deposit_entries WHERE contract_id = 4";
    let path = new_letter(4, "kaution");
    let page = s.browser.get(&path).await.ok();
    page.hides("Sollmieten in der Eingangskontrolle");
    let mut form = page.form(&path);
    assert_eq!(
        (form.get("kaution_betrag"), form.get("kaution_zinsen")),
        ("1440,00", "21,60")
    );
    let texts = |form: &Form| values(form, "abzug_text");
    assert_eq!(texts(&form), ["Schlüssel", "Bereits ausgezahlt"]);
    assert_eq!(values(&form, "abzug_betrag"), ["40,00", "300,00"]);
    // Neue Zeile ohne JavaScript, dann wieder entfernen
    let page = s.act(&form, "abzug-neu").await;
    assert_eq!(
        texts(&page.form(&path)),
        ["Schlüssel", "Bereits ausgezahlt", ""]
    );
    form.fields.push(("abzug_text".into(), String::new()));
    form.fields.push(("abzug_betrag".into(), "90".into()));
    s.press(&form, "Prüfen")
        .await
        .shows("Bei einem Abzug fehlt, wofür er ist.");
    let page = s.act(&form, "abzug-entfernen-2").await;
    let mut form = page.form(&path);
    assert_eq!(texts(&form).len(), 2);
    form.fields
        .push(("abzug_text".into(), "Loch in der Tür & Zarge".into()));
    form.fields.push(("abzug_betrag".into(), "121,60".into()));
    form.set("kaution_einbehalt", "1500");
    s.press(&form, "Prüfen")
        .await
        .shows("was nach den Abzügen übrig ist: 1.000,00 €");
    form.set("kaution_einbehalt", "150");
    s.press(&form, "Prüfen").await.shows("Auszahlung 850,00 €");
    assert_eq!(s.db.get::<String>(balance), "1121.6");
    let page = s.write(&form).await;
    page.shows("Auszahlung 850,00 €").hides("hinterlegen");
    let tex = s.tex(1).await;
    assert!(tex.contains("Abrechnung Ihrer Kaution") && tex.contains("Tür \\& Zarge"));
    // Nur der neue Abzug kommt dazu, von Hand Eingetragenes zählt nicht doppelt
    assert_eq!(s.db.get::<String>(balance), "1000");
    let row = s.browser.get(START).await.ok().row("Sara Winter");
    assert!(
        row[1].starts_with("Kautionsabrechnung Auszahlung 850,00 €"),
        "{row:?}"
    );

    // Geändert ersetzt es seinen Abzug, gelöscht nimmt es ihn mit
    let edit = "/objekte/schreiben/1/bearbeiten";
    let mut form = s.browser.get(edit).await.ok().form(edit);
    let last = form
        .fields
        .iter_mut()
        .rfind(|(name, _)| name == "abzug_betrag");
    last.unwrap().1 = "200".into();
    form.set("sprache", "en").press("Neu erzeugen");
    s.browser.follow(&s.browser.submit(&form).await).await.ok();
    assert!(s.tex(1).await.contains("Statement of your rental deposit"));
    assert_eq!(s.db.get::<String>(balance), "921.6");
    let page = s.browser.get("/objekte/schreiben/1").await.ok();
    let mut form = page.form("/objekte/schreiben/1/loeschen");
    form.check("bestaetigt", "ja");
    s.browser.submit(&form).await.redirect();
    assert_eq!(s.db.get::<String>(balance), "1121.6");
}

#[tokio::test]
async fn settles_a_deposit_nobody_recorded() {
    let s = open(TestDb::with_sample_data()).await;
    s.db.run("DROP TABLE rent_check.deposits, rent_check.deposit_entries CASCADE");
    let path = new_letter(4, "kaution");
    let mut form = s.browser.get(&path).await.ok().form(&path);
    s.press(&form, "Prüfen").await.shows("Eingezahlte Kaution");
    form.set("kaution_betrag", "300");
    form.fields
        .push(("abzug_text".into(), "Offene Miete".into()));
    form.fields.push(("abzug_betrag".into(), "500".into()));
    s.write(&form).await.shows("Nachzahlung 200,00 €");
}

#[tokio::test]
async fn exports_letters() {
    let s = open(TestDb::with_sample_data()).await;
    s.write(&s.form(3, "staffel").await).await;
    s.free_letter(5).await;
    let today = s.db.day(0);
    let rows = s
        .browser
        .get("/objekte/schreiben/export?format=csv")
        .await
        .csv();
    let head = &rows[0];
    let cell = |row: usize, name: &str| {
        let column = head.iter().position(|cell| cell == name).unwrap();
        rows[row][column].clone()
    };
    assert_eq!(rows.len(), 3);
    assert_eq!(
        (cell(1, "id"), cell(1, "mieter")),
        ("2".into(), "Studio Nord GmbH".into())
    );
    assert_eq!(
        (cell(1, "ab"), cell(1, "kaltmiete_neu")),
        (String::new(), String::new())
    );
    assert_eq!(cell(1, "betreff"), "Wartung der Heizung");
    assert_eq!(cell(2, "art"), "Staffel-Erinnerung");
    assert_eq!(cell(2, "datum"), today.iso());
    assert_eq!(cell(2, "ab"), s.db.month(10).iso());
    assert_eq!(
        (cell(2, "kaltmiete_alt"), cell(2, "hinterlegt")),
        ("960,00".into(), "nein".into())
    );
    let json = s
        .browser
        .get("/objekte/schreiben/export?format=json")
        .await
        .json();
    assert_eq!(json.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn the_overview_offers_what_fits_the_contract() {
    let s = open(TestDb::with_sample_data()).await;
    let page = s.browser.get(START).await.ok();
    assert_eq!(
        page.link("/objekte/schreiben/neu?vertrag=3"),
        new_letter(3, "staffel")
    );
    assert_eq!(
        page.link("/objekte/schreiben/neu?vertrag=2"),
        new_letter(2, "index")
    );
    assert_eq!(
        page.link("/objekte/schreiben/neu?vertrag=1&"),
        new_letter(1, "vergleich")
    );
    page.hides("Sara Winter");
    let page = s
        .browser
        .get("/objekte/schreiben/?objekt=Lindenallee%208")
        .await
        .ok();
    page.shows("Emily Carter").hides("Jonas Berg");
    s.free_letter(4).await;
    let page = s.browser.get("/objekte/schreiben/?vertrag=4").await.ok();
    page.shows("Schreiben an Sara Winter · DG · Musterweg 1");
    let page = s.browser.get("/objekte/schreiben/?vertrag=2").await.ok();
    page.shows("Schreiben an Anna und Paul Beispiel")
        .shows("Noch keine Schreiben.");
    s.browser
        .get("/objekte/schreiben/?vertrag=99")
        .await
        .ok()
        .shows("an Mietverhältnis 99");
}

#[tokio::test]
async fn writes_what_is_due_by_itself_once() {
    let s = open(TestDb::with_sample_data()).await;
    // Seit 14 Monaten unverändert: die Anpassung ist längst möglich, wirksam ab dem übernächsten
    // Monat. Die Stufe in zehn Monaten hat noch Zeit.
    let index = format!(
        "erzeugt: Indexanpassung {} Anna und Paul Beispiel (Nr. 1)",
        s.db.month(2).short_month()
    );
    assert_eq!(s.automatic().await, index);
    assert_eq!(s.automatic().await, "nichts fällig");
    assert!(
        s.future_rents(2).is_empty(),
        "hinterlegt wird nach dem Verschicken von Hand"
    );

    let settings = "/objekte/schreiben/automatik";
    let page = s.browser.get(START).await.ok();
    page.shows("Letzter Lauf")
        .shows("nichts fällig")
        .shows("automatisch");
    let mut form = page.form(settings);
    form.set("staffel_tage", "366");
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows("Vorlauf Staffel-Erinnerung: bitte 0 bis 365 Tage angeben.");
    form.set("staffel_tage", "365").set("index_tage", "viele");
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows("Vorlauf Indexanpassung: bitte 0 bis 365 Tage angeben.");
    form.set("index_tage", "14");
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows(&format!(
        "Einstellungen gespeichert. Lauf: erzeugt: Staffel-Erinnerung {} Jonas Berg (Nr. 2).",
        s.db.month(10).short_month()
    ));

    // Ein gelöschtes Schreiben entsteht neu
    s.browser
        .post("/objekte/schreiben/2/loeschen", &[("bestaetigt", "ja")])
        .await
        .redirect();
    assert!(s.automatic().await.ends_with("Jonas Berg (Nr. 3)"));
    let mut form = s.browser.get(START).await.ok().form(settings);
    form.uncheck("staffel").uncheck("index");
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows("Lauf: ausgeschaltet.")
        .shows("Staffel-Erinnerungen aus · Indexanpassungen aus");
}

#[tokio::test]
async fn does_not_remind_of_a_step_in_the_past() {
    let s = open(TestDb::with_sample_data()).await;
    s.db.run(
        "DELETE FROM rent_check.amounts WHERE contract_id = 3 AND valid_from > current_date;
              UPDATE rent_letters.automation SET indexed = false",
    );
    assert_eq!(s.automatic().await, "nichts fällig");
}

#[tokio::test]
async fn says_why_nothing_was_written() {
    let s = open_with(
        TestDb::with_sample_data(),
        latex::failing_builder("! Undefined control sequence.").await,
    )
    .await;
    let result = s.automatic().await;
    assert!(
        result.starts_with("nicht möglich: Indexanpassung "),
        "{result}"
    );
    assert!(result.contains("Undefined control sequence"), "{result}");
    s.db.run("UPDATE rent_letters.sender SET city = ''");
    assert_eq!(
        s.automatic().await,
        "Absender fehlt, keine Schreiben erzeugt"
    );
    s.db.run("UPDATE rent_letters.sender SET city = 'Musterstadt'");
    s.db.lock("rent_check");
    assert_eq!(s.automatic().await, contract::NO_ACCESS);
    assert_eq!((s.letters(), s.files().len()), (0, 0));
}

#[tokio::test]
async fn lists_what_is_due_for_the_tasks() {
    let s = open(TestDb::with_sample_data()).await;
    due::refresh_logged(&s.state).await;
    let rows: Vec<String> = s.db.list(
        "SELECT ref_id || ' ' || kind || ' ' || occasion || ' ' || due_date || ' ' || title
         FROM rent_letters.due ORDER BY ref_id",
    );
    let month = |offset: i32| s.db.month(offset);
    // Der Laden, die Garage und das beendete Mietverhältnis fehlen
    assert_eq!(
        rows,
        [
            format!(
                "1 comparable {} {} Vergleichsmiete Erika Muster prüfen",
                month(-20).iso_month(),
                month(-8).iso()
            ),
            format!(
                "2 index {} {} Indexanpassung Anna und Paul Beispiel erklären",
                month(-14).iso_month(),
                month(-4).last_of_month().iso()
            ),
            format!(
                "3 graduated {} {} Staffel-Erinnerung an Jonas Berg: Stufe {}",
                month(10).iso_month(),
                month(9).iso(),
                month(10).short_month()
            ),
            format!(
                "7 comparable {} {} Vergleichsmiete Emily Carter prüfen",
                month(-22).iso_month(),
                month(-10).iso()
            ),
            format!(
                "8 comparable {} {} Vergleichsmiete Lena Sommer prüfen",
                month(1).iso_month(),
                month(13).iso()
            ),
        ]
    );
    let repeated: Vec<i32> =
        s.db.list("SELECT ref_id FROM rent_letters.due WHERE repeat_months = 12 ORDER BY 1");
    assert_eq!(repeated, [1, 7, 8]);
    let link: String =
        s.db.get("SELECT links->0->>'href' FROM rent_letters.due WHERE ref_id = 3");
    assert_eq!(link, new_letter(3, "staffel"));
    s.write(&s.form(3, "staffel").await).await;
    let left: Vec<i32> =
        s.db.list("SELECT ref_id FROM rent_letters.due ORDER BY ref_id");
    assert_eq!(left, [1, 2, 7, 8]);
    // Ohne Leserecht bleibt der letzte Stand stehen
    s.db.lock("rent_check");
    due::refresh_logged(&s.state).await;
    assert_eq!(s.db.get::<i64>("SELECT count(*) FROM rent_letters.due"), 4);
}

/// Wohnung mit Garage, Erhöhungen zusammen genau an der Kappungsgrenze: Nach der Sperrfrist ginge
/// das Verlangen schon, mehr Miete ist erst drei Jahre nach der vorletzten Erhöhung möglich.
#[tokio::test]
async fn review_of_the_rent_waits_for_the_cap() {
    let s = open(TestDb::with_sample_data()).await;
    s.db.run(
        "DELETE FROM rent_check.amounts WHERE contract_id = 1;
         UPDATE rent_check.contracts SET start_month = date_trunc('month', current_date)
             - interval '60 months' WHERE id = 1;
         INSERT INTO properties.unit_parts (id, unit_id, kind, name) OVERRIDING SYSTEM VALUE
         SELECT 9001, unit_id, 'garage', 'Garage 2' FROM rent_check.contracts WHERE id = 1;
         INSERT INTO rent_check.amounts (contract_id, valid_from, base_rent, prepayment, reason)
         SELECT 1, date_trunc('month', current_date) + make_interval(months => v.m), v.rent, 150,
                v.reason
         FROM (VALUES (-60, 452.80, 'contract'), (-32, 496.00, 'comparable'),
                      (-17, 543.36, 'comparable')) v (m, rent, reason);
         INSERT INTO rent_check.amount_parts (contract_id, valid_from, part_id, rent)
         SELECT 1, date_trunc('month', current_date) + make_interval(months => v.m), 9001, v.rent
         FROM (VALUES (-60, 40), (-32, 40), (-17, 48)) v (m, rent);",
    );
    due::refresh_logged(&s.state).await;
    let month = |offset: i32| s.db.month(offset);
    let row: String = s.db.get(
        "SELECT occasion || ' ' || due_date FROM rent_letters.due
         WHERE ref_id = 1 AND kind = 'comparable'",
    );
    assert_eq!(
        row,
        format!(
            "{}/kappung-{} {}",
            month(-17).iso_month(),
            month(4).iso_month(),
            month(1).iso()
        )
    );
    // Die Übersicht nennt denselben Termin
    s.browser.get(START).await.ok().shows(&format!(
        "Vergleichsmiete: Verlangen ab {}, wirksam ab {}",
        month(1),
        month(4).short_month()
    ));
}

#[tokio::test]
async fn sends_a_letter_by_mail() {
    let s = open(TestDb::with_sample_data()).await;
    s.db.run(
        "UPDATE mail.status SET configured = false;
         WITH t AS (INSERT INTO lease_contracts.tenants (salutation, first_name, last_name, email)
                    VALUES ('Frau', 'Erika', 'Muster', 'erika@example.org') RETURNING id),
              l AS (INSERT INTO lease_contracts.leases (unit_id, contract_id) VALUES (1, 1)
                    RETURNING id)
         INSERT INTO lease_contracts.lease_tenants (lease_id, tenant_id, position)
         SELECT l.id, t.id, 1 FROM l, t",
    );
    let page = s.free_letter(1).await;
    page.shows(mail::NOT_CONFIGURED);
    s.db.run("UPDATE mail.status SET configured = true");
    let send = "/objekte/schreiben/1/mail";
    let page = s.browser.get("/objekte/schreiben/1").await.ok();
    page.hides(mail::NOT_CONFIGURED);
    page.shows("Mail ansehen und senden …").hides("Entwurf");
    let form = page.form(send);
    // Erst nur ein Entwurf, weiter geht es im Postfach
    let answer = s.browser.submit(&form).await;
    let review = answer.redirect();
    assert!(review.starts_with("/mail/pruefen/"), "{review}");
    let today = s.db.day(0);
    let draft: Vec<String> = s.db.list(
        "SELECT unnest(ARRAY[service || ' ' || reference || ' ' || status, origin, to_address,
                             subject, body, filename])
         FROM mail.messages m JOIN mail.message_attachments a ON a.message_id = m.id
         WHERE service = 'rent_letters'",
    );
    assert_eq!(
        draft[..5],
        [
            "rent_letters letter:1 draft".to_owned(),
            "/objekte/schreiben/1".to_owned(),
            "Erika Muster <erika@example.org>".to_owned(),
            "Wartung der Heizung".to_owned(),
            format!(
                "Sehr geehrte Frau Muster,\n\nanbei erhalten Sie unser Schreiben vom {today} als \
                 PDF.\n\nMit freundlichen Grüßen\nMax Vermieter\nMia Vermieter"
            ),
        ]
    );
    assert!(draft[5].starts_with("0001_"), "{}", draft[5]);
    let page = s.browser.get("/objekte/schreiben/1").await.ok();
    page.shows("ist noch nicht verschickt")
        .hides("Mail ansehen und senden …")
        .hides("per Mail verschickt");
    assert_eq!(page.link("/mail/pruefen/"), review);
    let page = s.browser.get(START).await.ok();
    page.shows("Entwurf, nicht verschickt");
    assert_eq!(page.link("/mail/pruefen/"), review);

    // Neu erzeugt: Der Entwurf mit dem alten PDF entfällt
    let edit = "/objekte/schreiben/1/bearbeiten";
    let mut again = s.browser.get(edit).await.ok().form(edit);
    again.press("Neu erzeugen");
    s.browser.submit(&again).await.redirect();
    let states = "SELECT status FROM mail.messages WHERE service = 'rent_letters'";
    assert_eq!(s.db.list::<String>(states), ["cancelled"]);
    s.browser.submit(&form).await.redirect();
    s.db.run("DELETE FROM mail.messages WHERE status = 'cancelled'");
    s.db.send_mails();
    s.db.run(
        "UPDATE mail.messages SET status = 'queued', sent_at = NULL
         WHERE service = 'rent_letters'",
    );
    let page = s.browser.get("/objekte/schreiben/1").await.ok();
    page.shows("wartet").shows("im Postausgang");
    s.browser.get(START).await.ok().shows("Mail wartet");
    s.db.run("UPDATE mail.messages SET status = 'failed', error = '550 unbekannt', attempts = 5");
    let part = s.browser.part("/objekte/schreiben/1/versand").await.ok();
    part.shows("fehlgeschlagen")
        .shows("wurde nicht verschickt: 550 unbekannt");
    s.browser.get(START).await.ok().shows("Mail fehlgeschlagen");
    s.db.run("UPDATE mail.messages SET status = 'sent', sent_at = now()");
    let part = s.browser.part("/objekte/schreiben/1/versand").await.ok();
    let sent = format!("per Mail verschickt am {today} an erika@example.org");
    part.shows(&sent);
    s.browser
        .get(START)
        .await
        .ok()
        .shows(&format!("per Mail {today}"));

    // Sie kommt zurück: wieder nicht verschickt, bis sie an die richtige Adresse geht
    s.db.run("UPDATE mail.messages SET status = 'failed', error = 'Unzustellbar: 550 weg'");
    let part = s.browser.part("/objekte/schreiben/1/versand").await.ok();
    part.shows("Mail an erika@example.org vom")
        .shows("kam zurück. Unzustellbar: 550 weg")
        .hides(&sent);
    let returned = "SELECT mailed_at IS NULL AND mailed_to = '' AND mail_returned_at IS NOT NULL
                    FROM rent_letters.letters WHERE id = 1";
    assert!(s.db.get::<bool>(returned));
    s.db.run(
        "INSERT INTO mail.messages (service, reference, to_address, subject, body, status, sent_at)
         VALUES ('rent_letters', 'letter:1', 'neu@example.org', 'x', 'x', 'sent', now())",
    );
    let part = s.browser.part("/objekte/schreiben/1/versand").await.ok();
    let sent = format!("per Mail verschickt am {today} an neu@example.org");
    part.shows(&sent).hides("kam zurück");
    assert!(!s.db.get::<bool>(returned));

    // Ohne die Rolle zeigt die Seite den letzten Stand
    s.db.lock("mail");
    let page = s.browser.get("/objekte/schreiben/1").await.ok();
    page.shows(mail::NO_MAIL).shows(&sent);
    let page = s.browser.submit(&form).await.ok();
    assert!(page.errors().contains(mail::NO_MAIL));
    // Löschen geht auch ohne
    let gone = [("bestaetigt", "ja")];
    let path = "/objekte/schreiben/1/loeschen";
    s.browser.post(path, &gone).await.redirect();
}

#[tokio::test]
async fn offers_to_record_the_new_rent_once_the_letter_is_sent() {
    let s = open(TestDb::with_sample_data()).await;
    s.automatic().await;
    let (path, record) = ("/objekte/schreiben/1", "/objekte/schreiben/1/hinterlegen");
    let reminders = || -> Vec<String> {
        s.db.list("SELECT title FROM rent_letters.due WHERE kind = 'record' ORDER BY ref_id")
    };
    let page = s.browser.get(path).await.ok();
    page.hides("Jetzt hinterlegen")
        .shows("In der Eingangskontrolle hinterlegen");
    due::refresh_logged(&s.state).await;
    assert!(reminders().is_empty(), "erst verschicken");

    // Per Mail: Der nachgeladene Stand bietet das Hinterlegen an und nimmt das untere Formular weg
    s.db.run(
        "INSERT INTO mail.messages (service, reference, to_address, subject, body, status, sent_at)
         VALUES ('rent_letters', 'letter:1', 'anna@example.org', 'x', 'x', 'sent', now())",
    );
    let part = s.browser.part("/objekte/schreiben/1/versand").await.ok();
    part.shows("Jetzt hinterlegen");
    assert!(
        part.html()
            .contains(r#"id="hinterlegen" hx-swap-oob="true""#)
    );
    due::refresh_logged(&s.state).await;
    let title = format!(
        "Neue Miete Anna und Paul Beispiel ab {} hinterlegen",
        s.db.month(2).short_month()
    );
    assert_eq!(reminders(), [title]);

    let form = s.browser.get(path).await.ok().form(record);
    s.browser.submit(&form).await.redirect();
    assert_eq!(s.future_rents(2).len(), 1);
    assert!(reminders().is_empty());
    s.browser
        .get(path)
        .await
        .ok()
        .hides("Jetzt hinterlegen")
        .hides("Nicht weiterverfolgen");
}

#[tokio::test]
async fn notes_letters_sent_by_post() {
    let s = open(TestDb::with_sample_data()).await;
    s.automatic().await;
    let posted = "/objekte/schreiben/1/verschickt";
    let mut form = s
        .browser
        .get("/objekte/schreiben/1")
        .await
        .ok()
        .form(posted);
    assert_eq!(form.get("datum"), s.db.day(0).iso());
    form.set("datum", &s.db.day(1).iso());
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows("bitte ein Datum bis heute angeben");
    form.set("datum", &s.db.day(-1).iso());
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows(&format!("Verschickt am {} vermerkt.", s.db.day(-1)))
        .shows("Jetzt hinterlegen");
    s.browser
        .get(START)
        .await
        .ok()
        .shows(&format!("verschickt {}", s.db.day(-1)));
    let undo = page.form(posted);
    let page = s.browser.follow(&s.browser.submit(&undo).await).await.ok();
    page.shows("Das Schreiben gilt nicht mehr als verschickt.")
        .hides("Jetzt hinterlegen");
}

#[tokio::test]
async fn an_abandoned_letter_does_not_block_later_ones() {
    let s = open(TestDb::with_sample_data()).await;
    s.automatic().await;
    let give_up = "/objekte/schreiben/1/aufgeben";
    let due_index = || -> Vec<String> {
        s.db.list(
            "SELECT occasion || ' ' || due_date FROM rent_letters.due
             WHERE ref_id = 2 AND kind = 'index'",
        )
    };
    due::refresh_logged(&s.state).await;
    assert!(due_index().is_empty());

    // Nicht weiterverfolgt: ein Jahr später wieder, bis dahin auch nichts von der Automatik
    let form = s
        .browser
        .get("/objekte/schreiben/1")
        .await
        .ok()
        .form(give_up);
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows("Die nächste Anpassung steht ein Jahr später an.")
        .shows("nicht weiterverfolgt");
    let occasion = |month: Date| format!("{}/{}", s.db.month(-14).iso_month(), month.iso_month());
    assert_eq!(
        due_index(),
        [format!(
            "{} {}",
            occasion(s.db.month(2)),
            s.db.month(12).last_of_month().iso()
        )]
    );
    assert_eq!(s.automatic().await, "nichts fällig");
    s.browser.submit(&page.form(give_up)).await.redirect();
    assert!(due_index().is_empty(), "wieder aufgenommen");

    // Liegen geblieben: Der Monat, ab dem es gelten sollte, ist vorbei
    s.db.run(&format!(
        "UPDATE rent_letters.letters SET effective_month = '{}', send_by = '{}'",
        s.db.month(-1).iso(),
        s.db.month(-3).iso()
    ));
    due::refresh_logged(&s.state).await;
    assert_eq!(
        due_index(),
        [format!(
            "{} {}",
            occasion(s.db.month(-1)),
            s.db.month(0).last_of_month().iso()
        )]
    );
    assert_eq!(
        s.automatic().await,
        format!(
            "erzeugt: Indexanpassung {} Anna und Paul Beispiel (Nr. 2)",
            s.db.month(2).short_month()
        )
    );
    assert_eq!(s.automatic().await, "nichts fällig");
}

#[tokio::test]
async fn suggests_the_last_recipient_and_needs_the_pdf() {
    let s = open(TestDb::with_sample_data()).await;
    s.free_letter(3).await;
    let send = "/objekte/schreiben/1/mail";
    s.browser.post(send, &[]).await.redirect();
    let to = "SELECT to_address FROM mail.messages ORDER BY id DESC LIMIT 1";
    assert_eq!(s.db.get::<String>(to), "");
    // Im Postfach ergänzt und verschickt, eine Mail je Adresse
    s.db.run(
        "UPDATE mail.messages SET to_address = 'jonas@example.org' WHERE status = 'draft';
         INSERT INTO mail.messages (service, reference, to_address, subject, body, batch, status)
         SELECT service, reference, 'berg@example.org', subject, body, batch, status
         FROM mail.messages WHERE status = 'draft'",
    );
    s.db.send_mails();
    s.browser.get(START).await.ok();
    s.free_letter(3).await;
    s.browser
        .post("/objekte/schreiben/2/mail", &[])
        .await
        .redirect();
    let addresses: String = s.db.get(to);
    let mut addresses: Vec<&str> = addresses.split(", ").collect();
    addresses.sort_unstable();
    assert_eq!(addresses, ["berg@example.org", "jonas@example.org"]);
    // Gelöscht samt Entwurf
    s.browser
        .post("/objekte/schreiben/2/loeschen", &[("bestaetigt", "ja")])
        .await
        .redirect();
    let open = "SELECT count(*) FROM mail.messages WHERE status = 'draft'";
    assert_eq!(s.db.get::<i64>(open), 0);

    let file: String =
        s.db.get("SELECT file FROM rent_letters.letters WHERE id = 1");
    std::fs::remove_file(s.dir.path().join(format!("{file}.pdf"))).unwrap();
    let page = s.browser.get("/objekte/schreiben/1").await.ok();
    assert!(page.errors().contains(".pdf fehlt im Datenverzeichnis."));
    page.shows("PDF fehlt");
    let page = s.browser.post(send, &[]).await.ok();
    assert!(page.errors().contains("Ohne das PDF gibt es keine Mail."));
    assert_eq!(s.browser.get("/objekte/schreiben/1/pdf").await.status, 404);
}

#[tokio::test]
async fn letters_can_have_their_own_template() {
    let s = open(TestDb::with_sample_data()).await;
    let list = "/objekte/schreiben/vorlagen";
    let path = "/objekte/schreiben/vorlagen/staffel.tex";
    let page = s.browser.get(list).await.ok();
    assert_eq!(page.rows().len(), TEMPLATES.len() + 1);
    assert_eq!(page.row("staffel.tex")[2], "mitgeliefert");
    let download = s.browser.get(path).await;
    assert_eq!(
        download.header("content-disposition"),
        "attachment; filename=\"staffel.tex\""
    );
    let own = download
        .html()
        .replace("dieses Schreiben dient nur der Erinnerung", "SO IST ES");

    let upload = async |content: &[u8]| s.browser.upload(path, "staffel.tex", content).await;
    let error = async |content: &[u8]| upload(content).await.ok().errors();
    assert_eq!(error(b"").await, "Bitte eine Datei auswählen.");
    let large = vec![b' '; 256 * 1024 + 1];
    assert_eq!(
        error(&large).await,
        "staffel.tex: Die Datei ist größer als 256 KB."
    );
    assert_eq!(
        error(b"\xff").await,
        "staffel.tex: Die Datei ist nicht in UTF-8 gespeichert."
    );
    assert!(error(b"<% if %>").await.starts_with("staffel.tex: "));
    assert_eq!(
        s.browser.get(list).await.ok().row("staffel.tex")[2],
        "mitgeliefert"
    );

    // Windows-Zeilenenden und BOM stören nicht
    let windows = format!("\u{feff}{}", own.replace('\n', "\r\n"));
    let saved = upload(windows.as_bytes()).await;
    let page = s.browser.follow(&saved).await.ok();
    page.shows("staffel.tex gespeichert. Neue Schreiben verwenden die eigene Vorlage.");
    assert_eq!(page.row("staffel.tex")[2], "eigene");
    assert_eq!(s.browser.get(path).await.html(), own);
    s.write(&s.form(3, "staffel").await).await;
    assert!(s.tex(1).await.contains("SO IST ES"));

    let form = page.form(&format!("{path}/zuruecksetzen"));
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows("staffel.tex: wieder die mitgelieferte Vorlage.");
    assert_eq!(page.row("staffel.tex")[2], "mitgeliefert");
    let again = s.browser.post(&format!("{path}/zuruecksetzen"), &[]).await;
    again.redirect();
    // Der Briefbogen gilt für alle Schreiben, auch die englischen haben einen
    for name in ["rahmen.tex", "rahmen.en.tex"] {
        let path = format!("{list}/{name}");
        let source = s.browser.get(&path).await.html();
        s.browser
            .upload(&path, name, source.as_bytes())
            .await
            .redirect();
    }
    // Eine Vorlage aus der Zeit vor dem vereinfachten Verfahren
    let path = format!("{list}/modernisierung.tex");
    let old = s.browser.get(&path).await.html().replace("559c", "559");
    let page = s
        .browser
        .upload(&path, "modernisierung.tex", old.as_bytes())
        .await
        .ok();
    assert!(page.errors().starts_with(
        "Die eigene Vorlage modernisierung.tex nennt das vereinfachte Verfahren (§ 559c BGB) nicht."
    ));
    for path in [
        "/objekte/schreiben/vorlagen/andere.tex",
        "/objekte/schreiben/vorlagen/..%2Fgeheim",
    ] {
        assert_eq!(s.browser.get(path).await.status, 404);
        assert_eq!(s.browser.upload(path, "x", b"x").await.status, 404);
        let reset = s.browser.post(&format!("{path}/zuruecksetzen"), &[]).await;
        assert_eq!(reset.status, 404);
    }
}

#[tokio::test]
async fn a_failed_build_saves_nothing() {
    let log = "! Undefined control sequence.";
    let s = open_with(
        TestDb::with_sample_data(),
        latex::failing_builder(log).await,
    )
    .await;
    let mut form = s.form(2, "index").await;
    form.set("zusatz", "Eigener Absatz");
    let page = s.press(&form, "Schreiben erzeugen").await;
    assert!(page.errors().contains(log));
    assert_eq!(page.form(&form.action).get("zusatz"), "Eigener Absatz");
    assert_eq!((s.letters(), s.files().len()), (0, 0));
    assert!(s.future_rents(2).is_empty());
    let path = "/objekte/schreiben/vorlagen/index.tex";
    let source = s.browser.get(path).await.html();
    let page = s
        .browser
        .upload(path, "index.tex", source.as_bytes())
        .await
        .ok();
    assert!(
        page.errors()
            .starts_with("index.tex ergibt mit Beispieldaten für die Indexmiete kein")
    );
    assert!(page.errors().contains(log));
}

#[tokio::test]
async fn works_before_the_stack_grants_the_roles() {
    let s = open(TestDb::with_sample_data()).await;
    // Sollmieten eintragen: Das Schreiben entsteht erst ohne den Haken
    s.db.run("REVOKE ALL ON ALL TABLES IN SCHEMA rent_check FROM rent_check_amounts_writer");
    let mut form = s.form(2, "index").await;
    let page = s.press(&form, "Schreiben erzeugen").await;
    page.shows("Die Eingangskontrolle nimmt noch keine Sollmieten und Vertragsarten von hier an");
    assert_eq!((s.letters(), s.files().len()), (0, 0));
    form.uncheck("hinterlegen");
    let page = s.write(&form).await;
    let id: i32 = s.db.get("SELECT id FROM rent_letters.letters");
    let form = page.form(&format!("/objekte/schreiben/{id}/hinterlegen"));
    let page = s.browser.follow(&s.browser.submit(&form).await).await.ok();
    page.shows("(Rolle rent_check_amounts_writer)")
        .shows("Eingangskontrolle nicht hinterlegt");

    // Anrede und Adressen kommen sonst aus dem Mietvertrag
    s.db.lock("lease_contracts");
    assert_eq!(
        s.form(1, "frei").await.get("anrede"),
        "Guten Tag Erika Muster,"
    );
    s.db.lock("properties");
    let page = s.browser.get(START).await.ok();
    assert_eq!(page.errors(), contract::NO_ACCESS);
    // Vorhandene Schreiben bleiben lesbar
    page.shows("Indexmiete").shows("Anna und Paul Beispiel");
    s.browser.get(&format!("{START}{id}")).await.ok();
    assert_eq!(s.browser.get(&new_letter(1, "frei")).await.status, 500);
}

#[tokio::test]
async fn unknown_letters_are_not_found() {
    let s = open(TestDb::with_sample_data()).await;
    for path in [
        "9",
        "9/pdf",
        "9/tex",
        "9/bearbeiten",
        "9/versand",
        "neu?vertrag=99",
    ] {
        let page = s.browser.get(&format!("{START}{path}")).await;
        assert_eq!(page.status, 404, "{path}");
    }
    for path in [
        "9/bearbeiten",
        "9/hinterlegen",
        "9/mail",
        "neu",
        "neu?vertrag=1&art=x",
    ] {
        let page = s.browser.post(&format!("{START}{path}"), &[]).await;
        assert_eq!(page.status, 404, "{path}");
    }
    let page = s
        .browser
        .post("/objekte/schreiben/9/loeschen", &[("bestaetigt", "ja")])
        .await;
    assert_eq!(page.status, 404);
    assert_eq!(s.browser.get("/objekte/schreiben").await.redirect(), START);
    assert_eq!(
        s.browser.get("/objekte/schreiben/neu").await.redirect(),
        START
    );
}

#[tokio::test]
async fn every_page_opens() {
    let s = open(TestDb::with_sample_data()).await;
    s.write(&s.form(2, "index").await).await;
    s.write(&s.form(3, "staffel").await).await;
    s.write(&s.form(1, "indexvereinbarung").await).await;
    s.free_letter(4).await;
    s.db.run(
        "UPDATE rent_letters.letters SET dropped_at = now() WHERE id = 3;
         UPDATE rent_letters.letters SET posted_on = current_date WHERE id = 1",
    );
    let seen = s.browser.crawl("/objekte/schreiben", &[START]).await;
    for path in [
        "/objekte/schreiben/absender",
        "/objekte/schreiben/4/bearbeiten",
    ] {
        assert!(
            seen.iter().any(|page| page == path),
            "{path} fehlt in {seen:#?}"
        );
    }
}

/// Alle mitgelieferten Vorlagen mit den Beispieldaten, mit denen auch eigene geprüft werden
#[test]
fn every_template_becomes_a_pdf() {
    let dir = TempDir::new();
    let templates = common::tex::Templates::new(dir.path(), &TEMPLATES);
    let mut letters = Vec::new();
    for kind in form::Kind::ALL {
        for language in ["de", "en"] {
            for (mut input, contract) in form::sample::cases(kind) {
                input.sprache = language.into();
                let sender = form::sample::sender();
                let outcome = form::evaluate(kind, &input, &contract, &sender);
                let draft = outcome.draft.expect("gültige Beispieldaten");
                let name = kind.template_in(language);
                let tex = templates.render(&name, &draft.context, None).unwrap();
                letters.push((name, tex));
            }
        }
    }
    let workers = std::thread::available_parallelism().map_or(1, |count| count.get());
    std::thread::scope(|scope| {
        for part in letters.chunks(letters.len().div_ceil(workers)) {
            scope.spawn(move || {
                for (name, tex) in part {
                    let pdf = latex::compile(tex).unwrap_or_else(|log| panic!("{name}: {log}"));
                    assert!(pdf.starts_with(b"%PDF"), "{name}");
                }
            });
        }
    });
}
