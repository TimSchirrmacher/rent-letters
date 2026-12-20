// Weitere Komponenten der Miete: Zeilen im Browser hinzufügen und entfernen, ohne den Umweg
// über den Server. Ohne JavaScript erledigen das die Knöpfe mit aktion=komponente-neu und
// aktion=komponente-entfernen-<n> beim Speichern (src/components.rs).
//
// Erwartet je Liste ein Element mit data-komponenten, darin tbody[data-komponenten-zeilen],
// template[data-komponente-vorlage] mit einer leeren Zeile, den Knopf [data-komponente-neu] und
// je Zeile tr[data-komponente] mit dem Knopf [data-komponente-entfernen]. Die Tabelle
// [data-komponenten-tabelle] ist ohne Zeilen ausgeblendet. Nach jeder Änderung geht ein
// input-Ereignis an das Formular, damit abhängige Rechnungen (kaution.js) nachziehen.
(function () {
    "use strict";

    function setup(list) {
        var rows = list.querySelector("[data-komponenten-zeilen]");
        var blank = list.querySelector("template[data-komponente-vorlage]");
        var add = list.querySelector("[data-komponente-neu]");
        var table = list.querySelector("[data-komponenten-tabelle]");
        if (!rows || !blank || !add) {
            return;
        }

        function changed() {
            if (table) {
                table.hidden = rows.querySelector("tr[data-komponente]") === null;
            }
            list.dispatchEvent(new Event("input", { bubbles: true }));
        }

        add.addEventListener("click", function (event) {
            event.preventDefault();
            rows.appendChild(blank.content.cloneNode(true));
            changed();
            var row = rows.lastElementChild;
            var first = row && row.querySelector("input:not([type=hidden])");
            if (first) {
                first.focus();
            }
        });

        rows.addEventListener("click", function (event) {
            var button = event.target.closest("[data-komponente-entfernen]");
            if (!button) {
                return;
            }
            event.preventDefault();
            var row = button.closest("tr[data-komponente]");
            if (row) {
                row.remove();
            }
            changed();
            add.focus();
        });
    }

    function init() {
        document.querySelectorAll("[data-komponenten]").forEach(setup);
    }

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", init);
    } else {
        init();
    }
})();
