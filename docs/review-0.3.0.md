# Shredr 0.3.0 | Note pentru review

Modificările sunt în workspace, inclusiv fișiere încă neurmărite de Git. Folosește sursele curente. Păstrează fișierele locale. Pentru operații de reciclare folosește exclusiv proiecte temporare.

## Ce merită verificat

- În `crates/shredr-core/src/lib.rs`, proiectele sunt emise după agregarea membrilor Cargo. Raportul final se sortează separat. `revision` reflectă metadatele fișierelor și amprentele artefactelor. Editările care păstrează metadatele pot trece neobservate.
- În `crates/shredr-core/src/rescan.rs`, notificările recursive Windows invalidează măsurătoarea întregului artefact la semnal sau eroare. Fără monitorizare se reface măsurătoarea. Se păstrează cel mult 128 de intrări și se refuză reutilizarea după 120 de secunde. Un eveniment întârziat poate lăsa temporar informații vechi. Verifică în special redenumirile, fișierele deschise și modificările prin hard linkuri. CLI, Full scan și validarea pentru curățare citesc din nou arborele.
- În `src-tauri/src/main.rs`, canalul transmite identificatorul cererii, progresul și loturi de cel mult 128 de proiecte la circa 80 ms. Primul proiect se trimite imediat. Rezultatele intermediare pot reprezenta doar o parte din proiecte. Raportul final este complet în limita avertismentelor sale.
- În `src-tauri/src/preview.rs`, previzualizarea datată se scrie printr-un fișier temporar. Se verifică integritatea, versiunea, regulile, rădăcina, pragul de inactivitate și manifestele recunoscute ale proiectelor cunoscute. Fișierul local este limitat la 16 MiB. Apariția unui proiect nou sau modificările surselor pot fi vizibile abia după scanare. Verifică anularea în timpul salvării și manifestele inaccesibile.
- În `src/scan.ts` și `src/main.tsx`, verifică separarea dintre raportul final, previzualizarea salvată și loturile primite. Selecția trebuie să fie indisponibilă în ambele previzualizări. Verifică schimbarea rădăcinii, pierderea evenimentelor și selecțiile ascunse de filtre.

## Rezultate locale

Testele Rust au trecut inclusiv cele două teste explicite cu Windows Shell. Au trecut cele opt teste frontend, Clippy, build-ul desktop și testul WebView2 cu restaurare din Coș. În ultima rulare pe două proiecte temporare au trecut 210 ms până la primul rând vizibil și 213 ms până la raportul stabil, incluzând automatizarea clickului.

Comanda `cargo run --release --locked -p shredr-core --example rescan -- <director-stabil>` alternează 30 de scanări complete cu 30 de rescanări după încălzire. Compară fiecare raport cu referința, exceptând identificatorul, timpii și contorul reutilizărilor. Pe setul fix din [0.2.0](scan-0.2.0.md) cu 9.263 de fișiere, mediana a scăzut de la 13,369 la 2,252 ms, iar p95 de la 16,244 la 4,375 ms. Cele două artefacte au fost reutilizate în fiecare rescanare. Aceste măsurători privesc motorul și nu includ persistența, IPC sau randarea.

O primă comparație pe workspace imediat după build a fost respinsă deoarece raportul s-a schimbat. La repetare pe arborele stabil, scriptul compare-scan.ps1 a confirmat rapoarte identice pentru 23.205 fișiere și 4.204 directoare la 4, 8, 12 fire și auto. Nu s-au testat alte volume sau seturi de un milion de fișiere.
