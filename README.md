# rent-letters

Mietanpassungsschreiben unter `/objekte/schreiben/`. Teil von [immobilien-stack](https://github.com/TimSchirrmacher/immobilien-stack).

Drei Arten, jede mit eigener LaTeX-Vorlage:

- **Staffelmiete** (§ 557a BGB): Erinnerung an die nächste Staffel. Die Erhöhung gilt schon nach dem Vertrag; vorgeschlagen wird die nächste Änderung der Kaltmiete aus der Eingangskontrolle.
- **Indexmiete** (§ 557b BGB): Erklärung der Anpassung mit altem und neuem Verbraucherpreisindex, Änderung in Prozent und neuer Miete. Zu zahlen ab dem übernächsten Monat nach Zugang, die Miete muss davor ein Jahr unverändert gewesen sein.
- **Vergleichsmiete** (§§ 558 bis 558b BGB): Mieterhöhungsverlangen mit Begründung durch Mietspiegel, drei Vergleichswohnungen, Gutachten oder Mietdatenbank, Kappungsgrenze und Zustimmungserklärung als letzte Seite. Geschuldet ab dem dritten Monat nach Zugang, Zustimmungsfrist bis zum Ende des zweiten.

Das Formular füllt vor, was die Daten hergeben: Mieter und Anschrift aus Eingangskontrolle und Stammdaten, Wohnfläche, Sollmieten, beim Index den letzten Indexwert aus dem vorigen Schreiben. „Prüfen“ rechnet die neue Miete aus und prüft Fristen und Grenzen: Zugang und frühester Monat, ein Jahr bzw. 15 Monate unveränderte Miete (Erhöhungen nach Modernisierung zählen nicht), Kappungsgrenze gegen die Miete drei Jahre vor dem Wirksamwerden, ortsübliche Vergleichsmiete und Spanne des Mietspiegels. Was nicht passt, verhindert das Schreiben; was nur auffällt, steht als Hinweis da.

„Erzeugen“ rendert die Vorlage, lässt [latex-builder](https://github.com/TimSchirrmacher/latex-builder) das PDF bauen und legt PDF und LaTeX im Datenverzeichnis ab. Mit „In der Eingangskontrolle hinterlegen“ steht die neue Kaltmiete ab dem Monat als Sollmiete in [rent-check](https://github.com/TimSchirrmacher/rent-check), mit Anlass und Vermerk; eine schon vorhandene Sollmiete im selben Monat bekommt die neue Kaltmiete, ihre Vorauszahlung bleibt. Bei der Vergleichsmiete ist die Miete erst mit der Zustimmung geschuldet: hinterlegen lässt sie sich auch später auf der Seite des Schreibens.

Den Absender (Name, Anschrift, Telefon, E-Mail, IBAN, Unterschrift, „wir“ oder „ich“) pflegt die Seite „Absender“, einmal für alle Schreiben. Fehlt er, verlinkt das Formular dorthin und kommt nach dem Speichern zurück.

Die Übersicht listet alle Schreiben (Export als CSV oder JSON) und die laufenden Mietverhältnisse mit Links für ein neues Schreiben. Je Schreiben: PDF ansehen und herunterladen, LaTeX herunterladen, bearbeiten und neu erzeugen, löschen. Links dorthin gibt es auch bei den Einheiten in [properties](https://github.com/TimSchirrmacher/properties) und beim Mietverhältnis in rent-check.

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

Mitgeliefert in [vorlagen/](vorlagen): `rahmen.tex` (Briefbogen mit Absender, Anschrift, Betreff, Gruß, Fußzeile mit Bankverbindung) und je Art `staffel.tex`, `index.tex`, `vergleich.tex`, die den Rahmen erweitern. Unter „Vorlagen“ lassen sie sich herunterladen, ändern und wieder hochladen. Vor dem Speichern wird jedes betroffene Schreiben mit Beispieldaten gebaut; nur wenn das klappt, gilt die eigene Fassung. „Zur mitgelieferten zurück“ löscht sie wieder.

Syntax ([minijinja](https://docs.rs/minijinja) mit eigenen Klammern, damit sie sich nicht mit LaTeX beißen):

| | |
|---|---|
| `<< miete.neu\|euro >>` | Wert einsetzen |
| `<% if klausel %> … <% else %> … <% endif %>`, `<% for x in liste %>` | Anweisungen |
| `<# … #>` | Kommentar |
| `<% extends "rahmen.tex" %>`, `<% block inhalt %>` | Rahmen erweitern, Blöcke `betreff`, `inhalt`, `anlagen`, `nachtrag` |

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
| `zeilen` | Text mit Zeilenumbrüchen → Zeilen mit `\\` |
| `absaetze` | Leerzeilen trennen Absätze |

Variablen (Beträge in Cent, Daten als `JJJJ-MM-TT`):

| Variable | Inhalt |
|---|---|
| `art` | `staffel`, `index` oder `vergleich` |
| `datum`, `zugang`, `ab` | Datum des Schreibens, Zugang beim Mieter, erster Tag der neuen Miete |
| `empfaenger`, `anrede`, `mietsache` | wie im Formular |
| `vertrag_vom`, `klausel`, `zusatz`, `anlagen` | optional; `anlagen` ist eine Liste |
| `mieter`, `einheit`, `objekt` | aus Eingangskontrolle und Stammdaten |
| `letzte_aenderung` | seit wann die Kaltmiete unverändert ist |
| `absender.name`, `.strasse`, `.plz`, `.ort`, `.telefon`, `.email`, `.iban`, `.bank`, `.unterschrift`, `.mehrere` | Absender, `mehrere` für „wir“ statt „ich“ |
| `miete.alt`, `.neu`, `.erhoehung`, `.vorauszahlung_alt`, `.vorauszahlung`, `.gesamt_alt`, `.gesamt_neu` | Kaltmiete, Vorauszahlung und Summe vorher und nachher |
| `staffel.naechste.ab`, `.kaltmiete` | Staffel: die Stufe danach, falls hinterlegt |
| `index.basis`, `.alt`, `.alt_monat`, `.neu`, `.neu_monat`, `.prozent`, `.berechnet`, `.weniger` | Index: Werte in Hundertsteln, Miete nach Index, `weniger` wenn weniger verlangt wird |
| `vergleich.flaeche`, `.wohnung_alt`, `.wohnung_neu`, `.m2_alt`, `.m2_neu`, `.zuschlag`, `.zuschlag_text` | Vergleichsmiete: Wohnung ohne den unveränderten Teil (z. B. Stellplatz) |
| `vergleich.vergleichsmiete`, `.vergleichsmiete_gesamt`, `.kappung`, `.ausgangsmiete`, `.kappungsgrenze`, `.drei_jahre_vorher`, `.zustimmung_bis` | Grenzen und Frist |
| `vergleich.begruendung` | `mietspiegel`, `wohnungen`, `gutachten` oder `datenbank` |
| `vergleich.mietspiegel.name`, `.qualifiziert`, `.einordnung`, `.von`, `.bis`, `.erlaeuterung` | Mietspiegel, Spanne in Cent je m² |
| `vergleich.wohnungen`, `.gutachter`, `.gutachten_vom`, `.datenbank`, `.auskunft_vom`, `.qualifizierter_mietspiegel` | übrige Begründungen |

## Datenbank

Schema `rent_letters`, siehe [migrations/](migrations): Absender und die Liste der Schreiben mit allen Eingaben. Gelesen werden Mietverhältnisse und Sollmieten über `rent_check_reader`, Einheiten und Anschriften über `properties_reader`. Neue Sollmieten schreibt der Service über die Rolle `rent_check_amounts_writer` (nur `INSERT` und `UPDATE` auf `rent_check.amounts`). Alle drei Rollen richtet db-init in immobilien-stack ein.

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

```sh
./build.sh "Was sich geändert hat"         # 0.1.0 -> 0.1.1
./build.sh minor "Neue Funktion"           # 0.1.1 -> 0.2.0
./build.sh major "Inkompatible Änderung"   # 0.2.0 -> 1.0.0
```

Das Skript prüft Format, Lints, Tests und bekannte Sicherheitslücken der Abhängigkeiten (`cargo audit`), baut und pusht nach `registry.vmtim.uk/rent-letters`, signiert das Image mit cosign ([Schlüssel einrichten](https://github.com/TimSchirrmacher/immobilien-stack#images-signieren)) und trägt die Version unten im Changelog ein.

Danach in Portainer den Stack mit „Re-pull image“ aktualisieren. Für eine ältere Version im Stack `RENT_LETTERS_TAG=0.1.0` setzen.

## Changelog

### 0.1.2 (2026-12-16)

- Navigation verlinkt die Nebenkostenabrechnung

### 0.1.1 (2026-12-16)

- Formular verlinkt den Absender, wenn er fehlt, und kommt nach dem Speichern zurück

### 0.1.0 (2026-12-16)

- Erste Version: Mietanpassungsschreiben für Staffel-, Index- und Vergleichsmiete aus LaTeX-Vorlagen, mit Prüfung der Fristen und Grenzen nach BGB
- PDF und LaTeX im Volume, ansehen, herunterladen, neu erzeugen und löschen über die Oberfläche
- Neue Kaltmiete auf Wunsch als Sollmiete in der Eingangskontrolle
- Eigene Vorlagen hochladen, geprüft mit Beispieldaten; Absender; Export als CSV und JSON
