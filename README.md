# rent-letters

Mietanpassungsschreiben und freie Schreiben an Mieter unter `/objekte/schreiben/`. Teil von [immobilien-stack](https://github.com/TimSchirrmacher/immobilien-stack).

Sieben Arten, jede mit eigener LaTeX-Vorlage:

- **Staffelmiete** (§ 557a BGB): Erinnerung an die nächste Staffel. Die Erhöhung gilt schon nach dem Vertrag; „Stufe ab“ ist eine Auswahl aus den künftigen Stufen der Eingangskontrolle und der letzten Erhöhung, vorgeschlagen die nächste; die Kaltmiete kommt aus der Sollmiete der Stufe. Ohne hinterlegte Stufen werden Monat und Kaltmiete von Hand eingetragen.
- **Indexmiete** (§ 557b BGB): Erklärung der Anpassung mit altem und neuem Verbraucherpreisindex, Änderung in Prozent und neuer Miete. Zu zahlen ab dem übernächsten Monat nach Zugang, die Miete muss davor ein Jahr unverändert gewesen sein. Im Formular werden nur die Monate und der Zugang eingetragen: Indexwerte, neue Miete ab und neue Kaltmiete (genau nach dem Index) rechnet es selbst und bei jeder Änderung neu (htmx). Ohne amtliche Werte werden die Indexwerte von Hand eingetragen.
  - Begrenzung nach Mietrecht II (§ 557b Abs. 4 BGB, BT-Drs. 21/6807 und 21/9936): Geht das Schreiben nach dem Datum „Mietrecht II gilt seit“ (unter „Absender“) zu und liegt das Objekt in einem Gebiet mit gesenkter Kappungsgrenze (`properties.reduced_cap`, unter Objekte), zählt eine Änderung des Index von mehr als 3 % im Jahr nur zur Hälfte, soweit sie darüber liegt. Gerechnet wird je Jahr ab dem Monat des bisherigen Indexwerts, im angefangenen Jahr anteilig nach vollen Monaten, steigend wie fallend (`common::legal::limited_index`). Fehlt die Angabe beim Objekt und käme es darauf an, entsteht kein Schreiben, auch kein automatisches, sondern eine Meldung.
- **Vergleichsmiete** (§§ 558 bis 558b BGB): Mieterhöhungsverlangen, eingetragen wird nur die Erhöhung in % (leer = die höchste zulässige: die niedrigere von Vergleichsmiete und Kappungsgrenze; die Kappungsgrenze rechnet von der Miete drei Jahre vor dem Wirksamwerden mit allen Erhöhungen seitdem, Modernisierungen außer Betracht), Begründung durch drei Vergleichswohnungen (Standard; vermietete Wohnungen aus dem eigenen Bestand lassen sich mit Anschrift, Lage, Fläche, Zimmern und Miete je m² übernehmen, eine zu niedrige Miete je m² ergibt einen Hinweis), Mietspiegel, Gutachten oder Mietdatenbank, Kappungsgrenze und Zustimmungserklärung als letzte Seite. Geschuldet ab dem dritten Monat nach Zugang, Zustimmungsfrist bis zum Ende des zweiten.
- **Modernisierung** (§§ 559 bis 559f BGB, Stand 29.07.2026, [src/modernization.rs](src/modernization.rs)): Erhöhung um 8 % der umlagefähigen Kosten im Jahr mit Kappungsgrenze, nur bei einem normalen Mietvertrag. Wählbar sind außerdem:
  - Vereinfachtes Verfahren (§ 559c): höchstens 10.000 € geltend gemachte Kosten je Wohnung, mit „Mietrecht II“ (BT-Drs. 21/6807 und 21/9936) 20.000 €, außer für Maßnahmen, die vor dem Inkrafttreten angekündigt wurden. Seit wann das Gesetz gilt, steht unter „Absender“; leer heißt noch nicht. Kosten früherer Erhöhungen in fünf Jahren mindern die Grenze, für Erhaltung gehen pauschal 30 % ab. Danach sperrt das Formular Erhöhungen nach § 559 und § 559e fünf Jahre lang, mit den gesetzlichen Ausnahmen zur Auswahl.
  - Heizungstausch mit Förderung (§ 559e): 10 % im Jahr, pauschal 15 % für Erhaltung (nicht für Gas- und Ölheizungen), Abzug der Drittmittel, höchstens 0,50 € je m² in sechs Jahren neben der allgemeinen Kappungsgrenze. Auch zusammen mit dem vereinfachten Verfahren (§ 559e Abs. 4).
  - Heizungstausch ohne Förderung (§ 559): 8 %, ebenfalls höchstens 0,50 € je m². Eine Wärmepumpe ohne Nachweis der Jahresarbeitszahl zählt zur Hälfte (§ 559f).
  - Als frühere Erhöhungen zählen gespeicherte Schreiben, die hinterlegt oder per Mail verschickt sind, für die allgemeine Kappungsgrenze die Sollmieten mit dem Anlass Modernisierung.
- **Staffelvereinbarung** (§ 557a BGB): Vorschlag, einen normalen Mietvertrag einvernehmlich in eine Staffelmiete zu überführen. Anschreiben mit den Stufen und der Nachtrag zum Mietvertrag in zwei Ausfertigungen zum Unterschreiben. Jede Stufe muss mindestens ein Jahr gelten; optional mit Ende („Staffel bis“), danach gilt wieder der normale Vertrag.
- **Indexvereinbarung** (§ 557b BGB): ebenso für eine Indexmiete, mit Basisjahr und Ausgangswert des Verbraucherpreisindex. Die erste Anpassung geht frühestens ein Jahr nach der letzten Änderung der Miete.
- **Freies Schreiben**: bei jedem Mietverhältnis, unabhängig von der Vertragsart, z. B. eine Ankündigung von Handwerkern. Absender, Empfänger, Anrede und Mietsache sind wie bei den anderen vorbelegt; eingetragen werden Ort (vorbelegt der Ort des Absenders), Datum, Betreff, Text und Grußformel (vorbelegt „Mit freundlichen Grüßen“, englisch „Yours sincerely“), optional Anlagen. Im Text trennen Leerzeilen Absätze, Zeilen mit „- “ werden zur Aufzählung; alle Sonderzeichen werden für LaTeX maskiert. Keine Fristen, kein Hinterlegen; gespeichert wird der Monat des Schreibens ohne Beträge.
- **Zahlungserinnerung** (`art=mahnung`): bei jedem Mietverhältnis, auch nach dem Auszug, in drei Stufen: Zahlungserinnerung, Mahnung und letzte Mahnung. Vorbelegt sind die offenen Monate und der übrige Rückstand aus rent-check (`rent_check.arrears`, `rent_check.arrear_months`) und eine Zahlungsfrist von zehn Tagen. Ist zu einem dieser Monate schon ein Schreiben verschickt, schlägt das Formular die nächste Stufe mit Bezug darauf vor. Auf Wunsch mit Verzugszinsen: fünf Prozentpunkte über dem Basiszinssatz (§ 288 Abs. 1 BGB, `indices.base_rates` von index-sync), taggenau je Monat ab dem Tag nach der Fälligkeit (§ 286 Abs. 2 Nr. 1 BGB). Reicht der Rückstand für eine fristlose Kündigung, steht das im Formular, nicht im Schreiben. Von selbst entsteht oder verschickt sich keine Mahnung.
- **Kautionsabrechnung** (`art=kaution`, [src/deposit.rs](src/deposit.rs)): nach dem Auszug. Vorbelegt sind Eingänge und Zinsen der Kaution, schon eingetragene Abzüge, Auszahlungen und offene Mieten aus rent-check. Weitere Abzüge kommen in Zeilen dazu, dazu auf Wunsch ein Einbehalt bis zur Betriebskostenabrechnung. Heraus kommt eine Auszahlung oder, wenn die Abzüge höher sind, eine Nachzahlung mit Frist. Bei Bürgschaft und verpfändetem Guthaben gibt das Schreiben die Sicherheit frei. Neue Abzüge trägt es in `rent_check.deposit_entries` ein, neu erzeugt ersetzt es sie, gelöscht nimmt es sie mit.

Vertragsart und Fristen: Je Mietverhältnis steht in rent-check die Vertragsart mit Zeitraum (normal, Staffel- oder Indexmiete). Danach richtet sich, was erlaubt ist: Während einer Staffel gibt es keine Erhöhung nach §§ 558 bis 559b, während einer Indexmiete keine Vergleichsmiete. Fehlt die Angabe, schätzt der Service sie aus den Anlässen der Sollmieten und warnt nur. Übersicht und Formular zeigen die Vertragsart und, wenn keine Änderung vereinbart ist, die nächste rechtliche Möglichkeit, z. B. „Vergleichsmiete: Verlangen ab 01.06.2027, wirksam ab 09/2027“ oder „Indexanpassung: Erklärung ab …“, nach einer Staffel ab ihrem Ende (`src/legal.rs`, Kopie in properties).

Indexwerte: Die amtlichen Monatswerte des Verbraucherpreisindex holt [index-sync](https://github.com/TimSchirrmacher/index-sync) täglich von Destatis, rent-letters liest sie aus `indices.vpi_current`. Worauf die jetzige Kaltmiete beruht, steht als Indexmonat an der Sollmiete in rent-check: bei Vertragsbeginn der Monat aus dem Mietvertrag (einmal von Hand eintragen), danach trägt Hinterlegen den neuen Indexmonat der Anpassung ein, bei einer Indexvereinbarung den Monat des Ausgangswerts. Das Formular schlägt diesen Monat als bisherigen und den zuletzt veröffentlichten als neuen vor, die Werte kommen aus derselben Reihe, auch nach einer Umstellung des Basisjahrs. Ein leeres Wertfeld nimmt den amtlichen Wert, ein abweichend eingetragener ergibt einen Hinweis. Unter den Feldern steht eine Tabelle mit den letzten 13 Monatswerten, dem bisherigen und dem neuen Monat und der Änderung gegenüber dem bisherigen Wert. Ohne index-sync oder Leserolle bleiben die Felder zum Eintragen von Hand.

Komponenten: Hat die Einheit in properties Komponenten wie Stellplatz oder Küche und ist die Kaltmiete in rent-check auf sie aufgeteilt, nennt die Mietsache sie („Wohnung WE 1 mit Stellplatz 3“). Bei der Vergleichsmiete ist ihr Anteil als unveränderter Zuschlag vorbefüllt, beim Index steigen alle Teile mit. Hinterlegen übernimmt die Aufteilung in die neue Sollmiete.

Zusammensetzung der Miete ([src/rent.rs](src/rent.rs)): Bei allen vier Arten zu Staffel- und Indexmiete steht sie im Formular in Zeilen, beliebig viele mit Bezeichnung, Betrag, Einordnung (Nettokaltmiete, Betriebskostenvorauszahlung oder Betriebskostenpauschale) und wahlweise der Komponente der Einheit. Vorbelegt ist sie mit der Sollmiete des Mietverhältnisses. „+ Komponente“ und „Entfernen“ gehen im Browser sofort (`komponenten.js`), ohne JavaScript über den Server; ebenso die Stufen einer Staffelvereinbarung (Monat und Nettokaltmiete).

- Vereinbarungen: Grundmiete und Vorauszahlung sind Eingaben, die Komponenten kommen dazu. Ergibt das eine andere Miete als bisher, trägt Hinterlegen sie zum Beginn der Vereinbarung als Sollmiete ein. Die Stufen gelten für die ganze Nettokaltmiete, die Komponenten bleiben gleich.
- Staffel-Erinnerung und Indexanpassung: Nettokaltmiete und Vorauszahlung stehen fest, die Komponenten teilen sie nur auf, der Rest ist die Grundmiete. Beim Index ändern sich alle Teile im selben Verhältnis.
- `rent_check.amount_parts` kennt nur Komponenten der Einheit. Frei benannte Teile zählen dort zur Wohnung, die Summen stimmen also. Die Angabe steht im Vermerk der Sollmiete („[Zusammensetzung: …]“) und in `rent_letters.compositions`, woher die nächsten Schreiben sie übernehmen, solange der Betrag der Sollmiete derselbe ist.
- Schreiben bis 0.22 laden weiter: Die Stufen aus dem Textfeld werden zu Zeilen, die Zusammensetzung kommt aus der Eingangskontrolle.

Das Formular füllt vor, was die Daten hergeben: Mieter und Anschrift aus Eingangskontrolle und Stammdaten, Wohnfläche, Sollmieten, beim Index Indexmonat und Werte wie oben. „Prüfen“ rechnet die neue Miete aus und prüft Fristen und Grenzen: Zugang und frühester Monat, ein Jahr bzw. 15 Monate unveränderte Miete (Erhöhungen nach Modernisierung zählen nicht), Kappungsgrenze gegen die Miete drei Jahre vor dem Wirksamwerden, ortsübliche Vergleichsmiete und Spanne des Mietspiegels. Was nicht passt, verhindert das Schreiben; was nur auffällt, steht als Hinweis da.

„Erzeugen“ rendert die Vorlage, lässt [latex-builder](https://github.com/TimSchirrmacher/latex-builder) das PDF bauen und legt PDF und LaTeX im Datenverzeichnis ab. Mit „In der Eingangskontrolle hinterlegen“ steht die neue Kaltmiete ab dem Monat als Sollmiete in [rent-check](https://github.com/TimSchirrmacher/rent-check), mit Anlass und Vermerk; eine schon vorhandene Sollmiete im selben Monat bekommt die neue Kaltmiete, ihre Vorauszahlung bleibt. Bei der Vergleichsmiete ist die Miete erst mit der Zustimmung geschuldet, bei den Vereinbarungen erst mit der Unterschrift des Mieters: hinterlegen lässt sie sich auch später auf der Seite des Schreibens. Eine Vereinbarung hinterlegt die Vertragsart (`rent_check.terms`), eine Staffelvereinbarung auch alle Stufen als Sollmieten.

Den Absender (Name, Anschrift, Telefon, E-Mail, IBAN, Unterschrift, „wir“ oder „ich“) pflegt die Seite „Absender“, einmal für alle Schreiben. Fehlt er, verlinkt das Formular dorthin und kommt nach dem Speichern zurück.

Die Übersicht listet alle Schreiben (Export als CSV oder JSON) und die laufenden Mietverhältnisse mit Links für ein neues Schreiben. Je Schreiben: PDF ansehen und herunterladen, LaTeX herunterladen, bearbeiten und neu erzeugen, löschen. Links dorthin gibt es auch bei den Einheiten in [properties](https://github.com/TimSchirrmacher/properties) und beim Mietverhältnis in rent-check.

Automatische Schreiben: Der Service erzeugt die Staffel-Erinnerung selbst, eine einstellbare Zahl von Tagen vor der Stufe (Standard 60), und die Anpassung einer Indexmiete eine einstellbare Zahl von Tagen vor dem letzten Zugangstag für die frühestmögliche Anpassung (Standard 30), mit dem zuletzt veröffentlichten Indexwert und diesem Tag als Zugang. Geprüft wird eine Minute nach dem Start, danach stündlich und nach dem Speichern der Einstellungen in der Übersicht; das Ergebnis des letzten Laufs steht dort. Je Stufe bzw. Anpassung entsteht ein Schreiben nur einmal (ein liegen gebliebenes Indexschreiben hält das nächste nicht auf, siehe unten), es trägt nichts in die Eingangskontrolle ein und ist in der Liste als „automatisch“ markiert. Jedes Schreiben speichert, bis wann es beim Mieter sein soll (`send_by`); nach jeder Änderung an den Schreiben kommt `NOTIFY rent_letters_changed`.

Anstehende Mietanpassungen für die Aufgaben ([tasks](https://github.com/TimSchirrmacher/tasks), [src/due.rs](src/due.rs)): Je Mietverhältnis steht in `rent_letters.due`, was als Nächstes ansteht, mit Termin, Text und Links zum Formular und zum Mietverhältnis. Staffelmiete: die Erinnerung an die nächste Stufe, fällig einen Monat vor der Stufe. Indexmiete: die frühestmögliche Anpassung (ein Jahr nach der letzten Änderung), fällig am letzten Tag für den Zugang. Normaler Vertrag und Staffel nach ihrem Ende, nur bei Wohnungen: die Prüfung einer Erhöhung bis zur Vergleichsmiete, fällig ab dem Tag, an dem das Verlangen zugehen darf (ein Jahr nach der letzten Erhöhung, bei ausgeschöpfter Kappungsgrenze drei Monate vor dem Monat, in dem sie wieder mehr zulässt); abgehakt kommt sie nach einem Jahr wieder (`repeat_months`). Ist eine Änderung schon hinterlegt oder das passende Schreiben erzeugt, fällt die Zeile weg. Neu berechnet beim Start, alle zehn Minuten und nach jeder Änderung an einem Schreiben.

Verschickt, aber nicht hinterlegt ([src/pending.rs](src/pending.rs)): Ist ein Schreiben verschickt (per Mail oder mit „Als verschickt vermerken“ von Hand, etwa nach dem Einwurf), bietet seine Seite bei Index und Modernisierung an, die neue Miete gleich zu hinterlegen. Bis dahin steht in `rent_letters.due` eine Erinnerung (Art `record`, eine Zeile je Schreiben, fällig am Tag vor der neuen Miete, abgehakt kommt sie jeden Monat wieder); bei der Vergleichsmiete ist sie mit der Frist für die Zustimmung fällig, dem Ablauf des zweiten Monats nach dem Zugang. Stimmt der Mieter bis dahin nicht zu, folgt die Art `claim` mit der Klagefrist von drei weiteren Monaten (§ 558b Abs. 2 BGB). Beide Fristen zählen ab dem vermerkten Versand, ohne ihn ab dem geplanten Zugang. Sie beginnt mit dem Versand, ohne vermerkten Versand nach dem Tag, an dem das Schreiben beim Mieter sein sollte. „Nicht weiterverfolgen“ beendet sie, etwa nach einer Ablehnung. Ein nicht hinterlegtes Schreiben hält das nächste nur begrenzt auf, für die Aufgaben und die Automatik gleich:

| Letztes Schreiben | Nächstes |
|---|---|
| Index, nicht verschickt | nach dem Monat, ab dem es gelten sollte |
| Index, verschickt | ein Jahr nach diesem Monat |
| Vergleichsmiete | drei Monate nach diesem Monat (Ende der Klagefrist, § 558b Abs. 2 BGB) |
| nicht weiterverfolgt | ein Jahr nach diesem Monat |

Per Mail senden: „Mail ansehen und senden …“ auf der Seite eines Schreibens legt einen Entwurf mit dem PDF als Anhang im Service [mail](https://github.com/TimSchirrmacher/mail) an (Rolle `mail_client`, Verweis `letter:<id>`) und öffnet ihn dort. Wird das Schreiben neu erzeugt oder gelöscht, entfällt der Entwurf. Vorbelegt sind die E-Mail-Adressen der Mieter aus dem Mietvertrag in lease-contracts (sonst die des letzten Versands an das Mietverhältnis), ein Betreff je Art und ein kurzer Begleittext in der Sprache des Schreibens; alles lässt sich im Postfach ändern, verschickt wird erst mit „Jetzt senden“. Als verschickt gilt ein Schreiben erst, wenn mail die Nachricht verschickt hat: dann steht auf der Seite und in der Liste „per Mail verschickt am TT.MM.JJJJ an …“, und der letzte Versand steht in `rent_letters.letters` (`mailed_at`, `mailed_to`, abgeglichen bei jeder Seite und jede Minute). Damit erledigt [tasks](https://github.com/TimSchirrmacher/tasks) die Aufgabe zum Verschicken. Wartende Mails zeigt die Seite mit Stand und lädt ihn nach, fehlgeschlagene und unzustellbare rot mit der Meldung des Mailservers. Kommt eine Mail als unzustellbar zurück, gilt das Schreiben wieder als nicht verschickt (`mailed_at` leer, `mail_returned_at` gesetzt), bis es noch einmal an diese oder an eine neue Adresse geht. Ohne Rolle `mail_client` steht dort ein Hinweis.

Die Schreiben sind Vorlagen und keine Rechtsberatung; vor dem Versand bitte lesen.

## Dateien

Datenverzeichnis `/data`, im Stack das Verzeichnis `/mnt/portainer/immobilien/schreiben` auf dem Server (`LETTERS_PATH` in immobilien-stack):

```
schreiben/2026/0007_2026-12-16_Indexmiete_Mustermann.pdf
schreiben/2026/0007_2026-12-16_Indexmiete_Mustermann.tex
vorlagen/index.tex          eigene Vorlage, falls hochgeladen
```

Der Service läuft als User 65532 und braucht Schreibrechte; im Stack setzt sie der Init-Container `letters-init`. Für eine Sicherung genügt eine Kopie des Verzeichnisses; die Liste der Schreiben steht in der Datenbank.

## Vorlagen

Mitgeliefert in [vorlagen/](vorlagen): `rahmen.tex` (Briefbogen mit Absender, Anschrift, Betreff, Gruß, Fußzeile mit Bankverbindung) und je Art `staffel.tex`, `index.tex`, `vergleich.tex`, `staffelvereinbarung.tex`, `indexvereinbarung.tex`, `modernisierung.tex`, `frei.tex`, `mahnung.tex`, die den Rahmen erweitern. Jede gibt es auch auf Englisch (`rahmen.en.tex`, `index.en.tex`, …, erweitern `rahmen.en.tex`). Welche Sprache ein Schreiben hat, kommt aus dem Mietverhältnis in [rent-check](https://github.com/TimSchirrmacher/rent-check) (`contracts.language`, `de` oder `en`) und lässt sich im Formular ändern; dazu passen Anrede, Mietsache und die Zeilen der Vergleichswohnungen. Anrede und Mietsache des letzten Schreibens werden nur bei gleicher Sprache übernommen. Unter „Vorlagen“ lassen sie sich herunterladen, ändern und wieder hochladen. Vor dem Speichern wird jedes betroffene Schreiben mit Beispieldaten gebaut; nur wenn das klappt, gilt die eigene Fassung. „Zur mitgelieferten zurück“ löscht sie wieder.

Syntax ([minijinja](https://docs.rs/minijinja) mit eigenen Klammern, damit sie sich nicht mit LaTeX beißen):

| | |
|---|---|
| `<< miete.neu\|euro >>` | Wert einsetzen |
| `<% if klausel %> … <% else %> … <% endif %>`, `<% for x in liste %>` | Anweisungen |
| `<# … #>` | Kommentar |
| `<% extends "rahmen.tex" %>`, `<% block inhalt %>` | Rahmen erweitern, Blöcke `betreff`, `inhalt`, `gruss`, `anlagen`, `nachtrag` |

Jeder Wert aus den Daten wird für LaTeX maskiert (`& % $ # _ { } ~ ^ \ "`), Text in der Vorlage selbst nicht. Anweisungen am besten auf eine eigene Zeile: Steht `<% … %>` am Ende einer Zeile mit Text, entfällt der Zeilenumbruch danach. `<<` und `>>` im LaTeX-Text (Guillemets) gehen nicht, dafür „…“ oder `\flqq`/`\frqq`.

Filter:

| Filter | Beispiel |
|---|---|
| `euro` | Cent → `1.234,56 €` |
| `betrag` | Cent → `1.234,56` |
| `zahl` | Hundertstel → `121,4` |
| `prozent` | Hundertstel Prozent → `5,28 %` |
| `flaeche` | Hundertstel m² → `72,5 m²` |
| `datum`, `datum_lang`, `monat` | `2027-03-01` → `01.03.2027`, `1. März 2027`, `März 2027` |

Ansprache: `an("Ihre", "deine", "eure")` wählt den Text zur Ansprache des Schreibens, hier `<< an("Ihre", "deine", "eure") >> Vorauszahlung`. Eine eigene Vorlage ohne `an(…)` bleibt beim „Sie“, darauf weist das Programm beim Erzeugen eines persönlichen Schreibens hin.

In englischen Schreiben (`sprache` = `en`) schreiben dieselben Filter englisch: `\euro{}1,234.56`, `1,234.56`, `121.4`, `5.28 %`, `72.5 m²`, `1 March 2027` (auch bei `datum`), `March 2027`.
| `zeilen` | Text mit Zeilenumbrüchen → Zeilen mit `\\` |
| `absaetze` | Leerzeilen trennen Absätze |
| `text` | freier Text: Leerzeilen trennen Absätze, Zeilenumbrüche bleiben, Zeilen mit „- “ werden zur Aufzählung (`itemize`) |

Variablen (Beträge in Cent, Daten als `JJJJ-MM-TT`):

| Variable | Inhalt |
|---|---|
| `art` | `staffel`, `index`, `vergleich`, `staffelvereinbarung`, `indexvereinbarung`, `modernisierung`, `frei` oder `mahnung` |
| `datum`, `zugang`, `ab` | Datum des Schreibens, Zugang beim Mieter, erster Tag der neuen Miete |
| `ort` | Ort vor dem Datum: beim freien Schreiben aus dem Formular, sonst der Ort des Absenders |
| `sprache`, `ansprache` | `de` oder `en`; `sie`, `du` oder `ihr` (mehrere Mieter). Vorbelegt aus dem Mietverhältnis in rent-check, im Formular änderbar |
| `empfaenger`, `anrede`, `mietsache` | wie im Formular; `mietsache` steht unter dem Betreff und kann beim freien Schreiben leer sein |
| `betreff`, `freitext`, `gruss` | freies Schreiben: Betreff, Text (mit Filter `text`) und Grußformel. Es gibt dort kein `miete` |
| `mahnung.stufe`, `.titel`, `.bezug`, `.frist` | Zahlungserinnerung: `erinnerung`, `mahnung` oder `letzte`, der Betreff, das Datum des früheren Schreibens (oder leer) und die Zahlungsfrist. Auch hier gibt es kein `miete` |
| `mahnung.monate[]` | je offenem Monat `monat`, `faellig`, `miete`, `offen` und `zinsen` |
| `mahnung.weiteres.text`, `.betrag` | außerdem offener Betrag, sonst leer |
| `mahnung.summe`, `.mit_zinsen`, `.zinsen`, `.gesamt` | offene Beträge zusammen, ob Zinsen verlangt sind, die Zinsen und alles zusammen |
| `vertrag_vom`, `klausel`, `zusatz`, `anlagen` | optional; `anlagen` ist eine Liste. `vertrag_vom` und `klausel` schlägt das Formular aus den Angaben des Mietverhältnisses in rent-check vor |
| `mieter`, `einheit`, `objekt` | aus Eingangskontrolle und Stammdaten |
| `letzte_aenderung` | seit wann die Kaltmiete unverändert ist |
| `absender.name`, `.strasse`, `.plz`, `.ort`, `.telefon`, `.email`, `.iban`, `.bank`, `.unterschrift`, `.mehrere` | Absender, `mehrere` für „wir“ statt „ich“ |
| `miete.alt`, `.neu`, `.erhoehung`, `.vorauszahlung_alt`, `.vorauszahlung`, `.gesamt_alt`, `.gesamt_neu` | Kaltmiete, Vorauszahlung und Summe vorher und nachher |
| `staffel.naechste.ab`, `.kaltmiete` | Staffel: die Stufe danach, falls hinterlegt |
| `miete.teile` (je `name`, `alt`, `neu`) | Zusammensetzung der Kaltmiete: zuerst „Wohnung“, dann jede Komponente; leer ohne Komponenten. Die Prüfung im Formular zeigt dieselbe Aufstellung mit Vorauszahlung und Gesamtmiete |
| `miete.nebenkosten` (je `name`, `alt`, `neu`), `miete.nebenkosten_aufgeteilt` | Vorauszahlung und Pauschalen einzeln, zusammen `miete.vorauszahlung`; `nebenkosten_aufgeteilt`, wenn es Komponenten dieser Art gibt |
| `miete.bisher` | Kaltmiete vor dem Schreiben. Bei einer Indexvereinbarung ist `miete.alt` die vereinbarte Miete zu Beginn, sonst gleich `miete.alt` |
| `staffel.stufen` (je `ab`, `kaltmiete`, `erhoehung`, `teile`, `vorauszahlung`, `gesamt`), `staffel.bis`, `staffel.spalten` | Staffelvereinbarung: Stufen (`teile` in der Reihenfolge von `miete.teile`) und optional letzter Monat; `spalten`, wenn je Komponente eine Spalte auf die Seite passt |
| `index.erste_anpassung` | Indexvereinbarung: frühester Monat der ersten Anpassung (dazu `index.basis`, `.alt`, `.alt_monat`) |
| `index.basis`, `.alt`, `.alt_monat`, `.neu`, `.neu_monat`, `.prozent`, `.berechnet`, `.weniger` | Index: Werte in Hundertsteln, Miete nach Index, `weniger` wenn weniger verlangt wird |
| `index.begrenzt`, `.zaehlt`, `.jahre` (je `von`, `bis`, `monate`, `alt`, `neu`, `gesunken`, `prozent`, `zaehlt`, `begrenzt`) | Begrenzung nach § 557b Abs. 4 BGB (Mietrecht II): ob sie greift, wie viel Prozent insgesamt für die Miete zählen und die Rechnung je Jahr. Eine eigene Vorlage muss sie nennen |
| `vergleich.flaeche`, `.wohnung_alt`, `.wohnung_neu`, `.m2_alt`, `.m2_neu`, `.zuschlag`, `.zuschlag_text` | Vergleichsmiete: Wohnung ohne den unveränderten Teil (z. B. Stellplatz) |
| `vergleich.vergleichsmiete`, `.vergleichsmiete_gesamt`, `.kappung`, `.ausgangsmiete`, `.kappungsgrenze`, `.drei_jahre_vorher`, `.zustimmung_bis` | Grenzen und Frist |
| `vergleich.begruendung` | `mietspiegel`, `wohnungen`, `gutachten` oder `datenbank` |
| `vergleich.mietspiegel.name`, `.qualifiziert`, `.einordnung`, `.von`, `.bis`, `.erlaeuterung` | Mietspiegel, Spanne in Cent je m² |
| `vergleich.wohnungen`, `.gutachter`, `.gutachten_vom`, `.datenbank`, `.auskunft_vom`, `.qualifizierter_mietspiegel` | übrige Begründungen |

## Datenbank

Schema `rent_letters`, siehe [migrations/](migrations): Absender, Einstellungen der Automatik (`automation`), die Liste der Schreiben mit allen Eingaben, die anstehenden Mietanpassungen (`due`, gelesen von tasks über `rent_letters_reader`) und frei benannte Teile hinterlegter Sollmieten (`compositions`). Gelesen werden Mietverhältnisse und Sollmieten über `rent_check_reader`, Einheiten und Anschriften über `properties_reader`. Neue Sollmieten schreibt der Service über die Rolle `rent_check_amounts_writer` (`INSERT` und `UPDATE` auf `rent_check.amounts` und `rent_check.terms`, dazu `DELETE` auf die Aufteilung `rent_check.amount_parts`). Den amtlichen Verbraucherpreisindex liest er über `index_reader` aus dem Schema `indices` von index-sync. Gibt es Vertragsart, Komponenten, Indexmonat oder Indexwerte noch nicht, arbeitet der Service ohne sie. Alle Rollen richtet db-init in immobilien-stack ein.

## Konfiguration

| Variable | Standard | Bedeutung |
|---|---|---|
| `DB_PASSWORD` | – | Passwort des Datenbank-Users `rent_letters` |
| `SESSION_SECRET` | – | Prüft das Sitzungs-Cookie des Service [auth](https://github.com/TimSchirrmacher/auth), derselbe Wert wie dort |
| `LATEX_BUILDER_URL` | `http://latex-builder:8080` | Service, der das PDF baut |
| `DATA_DIR` | `/data` | Datenverzeichnis, im Stack ein Verzeichnis unter `/mnt` |
| `DB_HOST`, `DB_PORT`, `DB_NAME` | `postgres`, `5432`, `immobilien` | Datenbank |
| `PORT` | `8080` | Port im Container |

## Neue Version bauen

Gebaut wird mit dem Skript aus [immobilien-stack](https://github.com/TimSchirrmacher/immobilien-stack#neue-version-eines-service-bauen), das Repo muss daneben liegen. Dort steht auch der gemeinsame Code (`common`).

```sh
../immobilien-stack/build.sh rent-letters "Was sich geändert hat"
```

Danach in Portainer den Stack mit „Re-pull image“ aktualisieren. Für eine ältere Version im Stack `RENT_LETTERS_TAG=0.1.0` setzen.

## Changelog

### 0.32.1 (2027-01-02)

- Zahlungserinnerung: kein „wir“ mehr, wenn nur ein Vermieter schreibt (deutsch und englisch)

### 0.32.0 (2027-01-02)

- Schreiben und Mails mit „Sie“, „du“ oder „ihr“: Vorgabe aus dem Mietverhältnis, im Formular änderbar
- Vorlagen wählen den Text mit an("Ihre", "deine", "eure"); eigene Vorlagen ohne an(…) bleiben beim „Sie“, das Programm weist darauf hin

### 0.31.1 (2027-01-01)

- Die Aufgabe zur Prüfung der Vergleichsmiete und die nächste Möglichkeit in der Übersicht beachten die Kappungsgrenze: Ist sie ausgeschöpft, steht der Termin dort, wo auch die fiktive Erhöhung in der Eingangskontrolle beginnt. War die Aufgabe zum früheren Termin schon abgehakt, entsteht sie neu

### 0.31.0 (2027-01-01)

- Mail mit dem Schreiben vor dem Versand ansehen und ändern, als verschickt gilt es erst nach „Jetzt senden“

### 0.30.2 (2026-12-30)

- Menü, Gestaltung und gemeinsame Skripte lädt der Browser vom Service frame, ein neuer Menüpunkt braucht dieses Image nicht mehr

### 0.30.1 (2026-12-30)

- Menü Objekte mit Grundrisse

### 0.30.0 (2026-12-29)

- Neue Art „Kautionsabrechnung“ nach dem Auszug mit Zinsen, Abzügen und Einbehalt, vorbelegt aus der Eingangskontrolle; Vorlagen kaution.tex und kaution.en.tex

### 0.29.0 (2026-12-29)

- Neue Art „Zahlungserinnerung“ in drei Stufen bis zur letzten Mahnung, vorbelegt mit den offenen Monaten aus der Eingangskontrolle, auf Wunsch mit Verzugszinsen (§ 288 BGB); Vorlagen mahnung.tex und mahnung.en.tex

### 0.28.2 (2026-12-29)

- Für verkaufte Objekte gibt es keine Erinnerungen an Mietanpassungen mehr
- Neuer Menüpunkt „Start“ mit der Startseite

### 0.28.1 (2026-12-29)

- Die Anmeldung verlängert sich bei Nutzung; läuft sie ab, bleiben die Eingaben auf der Seite stehen
- Sichtbare Meldung, wenn sich ein Teil der Seite nicht laden oder speichern lässt

### 0.28.0 (2026-12-29)

- Vergleichsmiete: Zustimmungsfrist und danach die Klagefrist (§ 558b BGB) erscheinen unter Aufgaben und zählen ab dem tatsächlichen Versand

### 0.27.1 (2026-12-29)

- Kommt die Mail mit einem Schreiben als unzustellbar zurück, gilt es wieder als nicht verschickt. Die Seite nennt Adresse und Grund
- Beträge wie „0.125“ oder „1234.567“ gelten nicht mehr als Tausenderpunkt

### 0.27.0 (2026-12-29)

- Indexmiete nach Mietrecht II: In Gebieten mit gesenkter Kappungsgrenze zählt eine Änderung von mehr als 3 % im Jahr nur zur Hälfte, soweit sie darüber liegt; das Schreiben zeigt die Rechnung je Jahr
- Kappungsgrenze der Vergleichsmiete kommt aus der Angabe beim Objekt

### 0.26.0 (2026-12-28)

- Behoben: Ein nicht hinterlegtes Indexschreiben verhinderte alle weiteren, eins zur Vergleichsmiete ebenso die Aufgabe dazu. Jetzt gilt das nur noch, solange aus dem Schreiben etwas werden kann
- Nach dem Versand bietet die Seite an, die neue Miete gleich zu hinterlegen; bis dahin erinnert eine Aufgabe daran
- „Nicht weiterverfolgen“ für abgelehnte oder aufgegebene Schreiben
- Versand mit der Post oder per Einwurf lässt sich mit Datum vermerken

### 0.25.6 (2026-12-23)

- Erhöhung bis zur Vergleichsmiete mit bis zu sechs Nachkommastellen in Prozent

### 0.25.5 (2026-12-23)

- Buch in der Kopfzeile führt zum passenden Abschnitt der Anleitung

### 0.25.4 (2026-12-23)

- Aufgaben: Eine abgehakte Prüfung der Vergleichsmiete kommt nach einem Jahr wieder

### 0.25.3 (2026-12-23)

- Menüpunkt Zwecke

### 0.25.2 (2026-12-23)

- Die Automatik erinnert nicht mehr an eine Staffelstufe, die schon gilt
- Sinkt die Miete, steht vor dem Unterschied nur noch ein Minus

### 0.25.1 (2026-12-22)

- Menüpunkte Kredite, Prognose und Steuer

### 0.25.0 (2026-12-22)

- Modernisierung: vereinfachtes Verfahren (§ 559c BGB) bis 20.000 €, sobald Mietrecht II gilt; das Datum steht unter „Absender“, für vorher angekündigte Maßnahmen bleibt es bei 10.000 €
- Heizungstausch mit Förderung (§ 559e BGB): Das Schreiben nennt das Kündigungsrecht nach § 561 BGB, sobald Mietrecht II gilt

### 0.24.3 (2026-12-22)

- Kästchen stehen wieder neben ihrer Beschriftung, breite Felder wieder in voller Breite

### 0.24.2 (2026-12-22)

- Interner Umbau: gemeinsamer Code (Menü, Seitenrahmen, Anmeldung) kommt aus immobilien-stack

### 0.24.1 (2026-12-22)

- Menüpunkt „Belege“ entfernt (Service receipts entfällt)

### 0.24.0 (2026-12-20)

- Modernisierung: vereinfachtes Verfahren nach § 559c BGB wählbar (bis 10.000 € je Wohnung, pauschal 30 % Erhaltung, Anrechnung früherer Kosten, Sperre für fünf Jahre)
- Modernisierung: Heizungstausch nach § 559e BGB mit Förderung (10 %, pauschal 15 % Erhaltung) und nach § 559 BGB ohne, höchstens 0,50 € je m² in sechs Jahren; Wärmepumpe ohne Nachweis zur Hälfte (§ 559f BGB)

### 0.23.0 (2026-12-20)

- Staffel- und Indexmiete: Zusammensetzung der Miete im Formular in beliebig vielen Zeilen (Bezeichnung, Betrag, Einordnung, Komponente der Einheit), vorbelegt mit der Sollmiete, in Schreiben, Summen und beim Hinterlegen
- Staffelvereinbarung: Stufen als Zeilen mit Monat und Kaltmiete statt Textfeld

### 0.22.0 (2026-12-19)

- Schreiben per Mail senden: PDF als Anhang über mail, Empfänger aus dem Mietvertrag, Betreff und Text änderbar; „per Mail verschickt am … an …“ in Liste und Detail, Fehler sichtbar

### 0.21.0 (2026-12-19)

- Neue Art „Freies Schreiben“ für jedes Mietverhältnis: Ort, Datum, Betreff, Anrede, Text mit Absätzen und Aufzählungen, Grußformel; Vorlagen frei.tex und frei.en.tex, ohne Sollmiete und Fristen

### 0.20.2 (2026-12-19)

- Einstellungen für automatische Schreiben stehen einklappbar am Ende der Übersicht, Schreibenliste und „Neues Schreiben“ oben

### 0.20.1 (2026-12-19)

- Modernisierung bei Staffel- und Indexmiete nicht mehr wählbar (statt ausgegraut bzw. Warnhinweis) und beim Prüfen abgelehnt

### 0.20.0 (2026-12-19)

- Anstehende Mietanpassungen für die Aufgaben (rent_letters.due): nächste Staffel-Erinnerung, Indexanpassung, Prüfung der Vergleichsmiete

### 0.19.0 (2026-12-19)

- Datum und Monat in Eingabefeldern deutsch (TT.MM.JJJJ, MM/JJJJ) mit eigener Kalenderauswahl statt Browser-Datumsfeld

### 0.18.3 (2026-12-18)

- Schreiben: Texte mit schmalem Leerzeichen (z. B. aus Word), geschütztem Leerzeichen, unsichtbaren Zeichen oder Minuszeichen brechen das PDF nicht mehr ab

### 0.18.2 (2026-12-17)

- Menü: Zählerablesung unter Objekte, Belege unter Umsätze

### 0.18.1 (2026-12-17)

- Menü: Rauchmelder unter Objekte, Postfach unter Aufgaben

### 0.18.0 (2026-12-17)

- Schreiben: persönliche Anrede aus dem Mietvertrag oder mit dem Namen

### 0.17.1 (2026-12-17)

- Vergleichsmiete: nur die Felder der gewählten Begründung

### 0.17.0 (2026-12-17)

- Vergleichsmiete: ortsübliche Vergleichsmiete automatisch aus der Begründung

### 0.16.0 (2026-12-17)

- Indexmiete: anderes Basisjahr rechnet die VPI-Reihe automatisch um

### 0.15.1 (2026-12-17)

- Indexmiete: neue Kaltmiete auch bei gesunkenem Index (Senkung)

### 0.15.0 (2026-12-17)

- Neue Art: Mieterhöhung nach Modernisierung (§§ 559 bis 559b BGB)

### 0.14.2 (2026-12-17)

- Indexvereinbarung: Erhöhungen auf die Vergleichsmiete sind ausgeschlossen

### 0.14.1 (2026-12-17)

- Staffel-Erinnerung: kein Hinterlegen in der Eingangskontrolle

### 0.14.0 (2026-12-17)

- Staffel- und Indexvereinbarung: Zusammensetzung der Miete mit Vorauszahlung und Gesamtmiete

### 0.13.5 (2026-12-17)

- Vereinbarungen: Vorteile als persönlicher Text, ohne „Kein Aufwand“

### 0.13.4 (2026-12-17)

- Übersicht: Link „andere“ entfernt, nur passende Schreiben

### 0.13.3 (2026-12-17)

- Neues Schreiben: nach Objekt filterbar

### 0.13.2 (2026-12-17)

- Übersicht: Schreiben zu einem Mietverhältnis nennen Mieter, Einheit und Objekt

### 0.13.1 (2026-12-17)

- Automatische Schreiben: je Art eine Zeile mit Schalter, Beschreibung und Vorlauf, letzter Lauf neben dem Speichern-Knopf

### 0.13.0 (2026-12-17)

- Schreiben: nur zur Vertragsart passende Arten wählbar, Rest ausgegraut

### 0.12.4 (2026-12-17)

- Header: Schriftzug Immobilien entfernt

### 0.12.3 (2026-12-17)

- Menü: Manuelle Buchungen im Dropdown Umsätze

### 0.12.2 (2026-12-17)

- Menü: Zähler unter Objekte

### 0.12.1 (2026-12-17)

- Menü Objekte mit Untermenü Mietverträge

### 0.12.0 (2026-12-17)

- Alle Vorlagen auch auf Englisch; die Sprache kommt aus dem Mietverhältnis und lässt sich im Formular ändern

### 0.11.0 (2026-12-17)

- Vergleichsmiete: Vergleichsmiete der Wohnung, Kappungsgrenze (Miete vor drei Jahren, Modernisierungen außer Betracht) und Höchstbetrag berechnet und angezeigt; eingetragen wird nur die Erhöhung in %, leer = Höchstbetrag

### 0.10.0 (2026-12-17)

- Vergleichsmiete: drei Vergleichswohnungen als Standardbegründung; vermietete Wohnungen aus dem eigenen Bestand (Lage, Fläche, Zimmer, Miete je m² ohne Komponenten) per Knopf übernehmen; Hinweis, wenn eine weniger als die verlangte Vergleichsmiete kostet

### 0.9.0 (2026-12-17)

- Zusammensetzung der Miete (Wohnung, Komponenten, Vorauszahlung, Gesamt) bisher und neu im Prüfergebnis und in den Schreiben zu Index, Staffel und Vergleichsmiete (miete.teile)

### 0.8.0 (2026-12-17)

- Staffel-Erinnerung: „Stufe ab“ als Auswahl der künftigen Stufen und der letzten Erhöhung, Kaltmiete aus der Sollmiete der Stufe (htmx-Neuberechnung)

### 0.7.0 (2026-12-17)

- Formular Indexmiete: Indexwerte aus den Monaten, neue Miete ab dem Zugang und neue Kaltmiete nach dem Index werden berechnet und sind nicht mehr einzutragen; Neuberechnung bei Änderung per htmx

### 0.6.0 (2026-12-17)

- Formular: Mietvertrag vom und Klausel aus den Angaben des Mietverhältnisses in rent-check (gehen dem letzten Schreiben vor)

### 0.5.0 (2026-12-17)

- Formular Indexmiete und Indexvereinbarung: Tabelle der relevanten Indexwerte (letzte 13 Monate, bisheriger und neuer Monat, Änderung zum bisherigen Wert)

### 0.4.3 (2026-12-17)

- Navigation: Auswertung, Regeln und Kategorien als Untermenü unter Umsätze

### 0.4.2 (2026-12-17)

- Navigation: Manuelle Buchungen nicht mehr in der Leiste, sondern auf der Umsätze-Seite verlinkt

### 0.4.1 (2026-12-17)

- Navigation: Link zu den Aufgaben

### 0.4.0 (2026-12-17)

- Staffel-Erinnerungen und Indexanpassungen entstehen automatisch mit einstellbarem Vorlauf (Übersicht, „Automatische Schreiben“); Schreiben speichern, bis wann sie zugestellt sein sollen, und melden Änderungen per NOTIFY rent_letters_changed

### 0.3.3 (2026-12-17)

- Bei laufender Staffelmiete heißt das Schreiben Staffel-Erinnerung, das Formular spricht von der bereits vereinbarten Stufe, der Betreff von einer Erinnerung

### 0.3.2 (2026-12-17)

- Staffel- und Indexvereinbarung nennen im Anschreiben kurz die Vorteile für den Mieter: Planungssicherheit, keine Erhöhung auf die Vergleichsmiete, keine Modernisierungsumlage

### 0.3.1 (2026-12-17)

- Haus-Symbol als Favicon im Browser-Tab

### 0.3.0 (2026-12-17)

- Indexmiete mit amtlichen Werten des Verbraucherpreisindex aus index-sync; bisheriger Indexmonat aus der Sollmiete, Hinterlegen trägt den neuen ein

### 0.2.0 (2026-12-17)

- Staffel- und Indexvereinbarung: Nachtrag zum Mietvertrag in zwei Ausfertigungen, Hinterlegen trägt Vertragsart und Stufen in rent-check ein
- Vertragsart aus rent-check in den Prüfungen; Übersicht und Formular zeigen sie und die nächste rechtliche Möglichkeit einer Erhöhung
- Komponenten der Einheit (Stellplatz, Küche, …) in der Mietsache, Aufteilung der Kaltmiete beim Hinterlegen
- Hinweistexte hinter ?-Symbolen

### 0.1.2 (2026-12-16)

- Navigation verlinkt die Nebenkostenabrechnung

### 0.1.1 (2026-12-16)

- Formular verlinkt den Absender, wenn er fehlt, und kommt nach dem Speichern zurück

### 0.1.0 (2026-12-16)

- Erste Version: Mietanpassungsschreiben für Staffel-, Index- und Vergleichsmiete aus LaTeX-Vorlagen, mit Prüfung der Fristen und Grenzen nach BGB
- PDF und LaTeX im Volume, ansehen, herunterladen, neu erzeugen und löschen über die Oberfläche
- Neue Kaltmiete auf Wunsch als Sollmiete in der Eingangskontrolle
- Eigene Vorlagen hochladen, geprüft mit Beispieldaten; Absender; Export als CSV und JSON
