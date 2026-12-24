# Kontrole przed scaleniem do main

Specyfikacja i plan wdrożenia [#27](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/27)
po uzgodnieniach z 24 grudnia 2026 r. Punktem odniesienia jest
[`31ddb974`](https://github.com/kijewskimateusz/rusty-teams-mcp/commit/31ddb9747b7961464eab27a136f9137bb823b9b5).
Workflow i instrukcje są częścią tej zmiany. Ochrona gałęzi wymaga
osobnego włączenia po scaleniu i potwierdzeniu wyników w Actions.

[Kryteria odbioru](#kryteria-odbioru) · [Specyfikacja](#specyfikacja) ·
[Plan wdrożenia](#plan-wdrożenia)

**Cel.** Autor widzi w PR, co blokuje scalenie, jak to poprawić i które
zgłoszenia powinny się zamknąć. Po poprawieniu opisu od razu dostaje
nową ocenę bez czekania na kolejny przebieg testów kodu.

W [#25](https://github.com/kijewskimateusz/rusty-teams-mcp/pull/25) testy
skryptu sprawdzającego opis przeszły, choć [sam workflow nie wystartował](https://github.com/kijewskimateusz/rusty-teams-mcp/actions/runs/51550792662).
Zapis `Refs: #12` pozostawił ukończone zgłoszenie otwarte. Dla porównania
[#26](https://github.com/kijewskimateusz/rusty-teams-mcp/pull/26)
zamknął #23 przez `Closes #23`.

Uzgodnienia zawężają pierwotne kryteria #27. [ADR 0071](docs/decisions/0071-pr-checks.md)
określa wymagane wyniki i ochronę gałęzi. Autor i recenzenci sprawdzają
tytuł, [akceptację funkcji i powiązania](docs/decisions/0073-local-issue-guidance.md).
Audyt zależności na tym etapie ma charakter informacyjny.

## Kryteria odbioru

| ID | Próba | Oczekiwany wynik |
|---|---|---|
| PR1 | Otwórz draft z samymi podpowiedziami szablonu. Powtórz dla właściciela, współpracownika, autora z forka i bota. | Po dopuszczeniu uruchomienia przez GitHub każdy widzi tę samą listę braków. Draft zachowuje swój stan. |
| PR2 | Wpisz jedną recenzję z kilkoma uwagami, potem dodaj drugą recenzję. | Pierwsza wersja nie wystarcza. Po uzupełnieniu drugiej pozycji znika błąd sekcji `Review`. |
| PR3 | Zmień wyłącznie opis, a następnie tytuł PR. Popraw opis dwukrotnie w krótkim odstępie. | Obowiązuje wynik dla ostatniego opisu. Tytuł nie wpływa na ocenę. Identyfikatory przebiegów testów kodu i audytu pozostają te same. |
| PR4 | Zmień `macos/Panel.swift`. Sprawdź brak obrazu, samą nazwę pliku, obraz z danymi demo oraz zaznaczoną opcję bez uzasadnienia i z nim. Powtórz zmianę wyłącznie w `macos/Tests/`. | Dla kodu aplikacji przechodzi obraz w `Screenshot` lub zaznaczona opcja z uzasadnieniem. Same testy nie wymagają tej sekcji. |
| PR5 | Dodaj plik do zakazanego katalogu. Osobno zmień `vendor/` bez wyjaśnienia. | Każdy przypadek daje wskazówkę, co poprawić. Awaria odczytu listy plików daje błąd techniczny. |
| PR6 | Przygotuj PR kończący jedno zadanie, realizujący część drugiego i przywołujący trzecie. Sprawdź też PR bez zgłoszenia. | Recenzent rozpoznaje intencję w `Summary`. Po scaleniu do `main` zamyka się tylko ukończone zadanie. Brak odwołania nie powoduje błędu CI. |
| PR7 | Zasymuluj kolejkę, błąd, anulowanie, pominięcie i brak wyniku obowiązkowego zadania. Podmień jedno zadanie na inne przy tej samej liczbie sukcesów. | Tylko sukces wszystkich wymaganych zadań dla tej samej rewizji daje zielone `Required CI`. Pozostałe zestawy mogą dokończyć pracę. |
| PR8 | W testowej kopii wprowadź osobno błąd formatowania, błąd Clippy, ostrzeżenie Clippy i błąd w dodatkowym workflow wykrywany przez actionlint. | Błędy blokują scalenie. Samo ostrzeżenie pozostaje widoczne i nie blokuje. |
| PR9 | Zasymuluj czysty audyt, znane podatności oraz niedostępną bazę. | Trzy rozróżnialne komunikaty. Żaden wynik audytu nie zmienia `Required CI`. |
| PR10 | Sprawdź brak startu workflow i błąd walidacji. Popraw PR, który jest już gotowy do recenzji. | Brak wymaganego wyniku zatrzymuje zwykłe scalenie. Automatyzacja nie komentuje, nie zmienia etykiet ani stanu PR, nie ponawia zadań i nie zamyka PR po czasie. |
| PR11 | Dwa PR-y przechodzą na tej samej wersji `main`. Scal pierwszy. | Drugi wymaga aktualizacji i ponownych kontroli. Samo poprawienie opisu nie przywraca możliwości scalenia. |
| PR12 | Sprawdź reguły gałęzi dla autora i administratora. | Zmiana trafia do `main` przez PR. Zwykłe scalenie wymaga obu wyników i aktualnej gałęzi. Administrator może jawnie ominąć kontrole tylko przez PR. Ochrona przed usunięciem i force pushem pozostaje niezależna. |

## Specyfikacja

### Co widzi autor

| Wynik w GitHub Checks | Kiedy się zmienia | Wpływ na scalenie |
|---|---|---|
| `Required CI` | Nowa rewizja kodu, w tym aktualizacja gałęzi po zmianie `main` | Wymagany |
| `PR validation` | Otwarcie, ponowne otwarcie, aktualizacja kodu, edycja PR i zgłoszenie do recenzji | Wymagany |
| `Dependency audit` | Razem z kontrolami kodu | Informacyjny |

[Workflow testów](.github/workflows/test.yml) reaguje na
[`pull_request`](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#pull_request)
typu `opened`, `reopened` i `synchronize`, na push do `main` oraz na
uruchomienie ręczne. Osobny [workflow walidacji opisu](.github/workflows/pr-gate.yml)
obsługuje te same trzy typy `pull_request` oraz `edited` i `ready_for_review`.
Edycja tytułu może więc wywołać ponowne sprawdzenie opisu. Walidator
pomija tytuł i komunikaty commitów. Zmiana etykiety zgłoszenia nie wymaga
odświeżenia.

Wyniki i wskazówki trafiają do Checks i podsumowań Actions. Gdy brakuje
wyniku, sprawdź kolejno konflikt z gałęzią docelową, zgodę na uruchomienie
dla forka i historię danego workflow w Actions. GitHub zgłasza
[`startup_failure` dla całego przebiegu](https://docs.github.com/en/pull-requests/reference/status-checks).
Jeśli żadne zadanie nie ruszyło, widok PR może pokazywać tylko oczekiwanie
na wynik. Sam ten stan nie wskazuje przyczyny. Instrukcja diagnostyczna
powinna być dostępna z szablonu PR także przy awarii Actions.

### Opis PR

Walidator zbiera wszystkie braki w jednym przebiegu. Pomija komentarze
HTML, puste wiersze i przykłady w blokach kodu udające nagłówki.
Poniższy przykład ilustruje format na syntetycznych danych.

```markdown
## Summary

Show the number of pending approvals in the menu bar.
Closes #123

## AI model

None

## Tests

- Passed permission tests with synthetic data.
- Native verification on Apple Silicon was not run.

## Review

- Standards review by reviewer A — no findings.
- Behavior review by reviewer B — one finding.
  - Fixed the count after the last approval.

## Screenshot

![Menu with two pending approvals](demo-menu.png)
```

- `Summary`, `AI model`, `Tests` i `Review` muszą zawierać treść.
  `None` oznacza pracę bez AI. Bez zgłoszenia autor opisuje problem
  w podsumowaniu. Nie ma osobnej sekcji `Problem`, progu 80 znaków
  ani obowiązkowej sekcji `Issues`.
- `Review` zawiera co najmniej dwie odrębne pozycje. Uwagi i sposób
  ich rozpatrzenia zapisujemy pod właściwą recenzją. CI sprawdza
  strukturę. Po `git fetch origin` dwaj niezależni recenzenci sprawdzają
  ten sam zestaw zmian pokazany przez `git diff origin/main...HEAD`.
- `Tests` opisuje wykonane i pominięte próby. Wynik natywny podajemy
  z wersją, systemem i SHA. Można jawnie podać brak testu na Macu.
  CI nie wymaga konkretnej formuły ani informacji o kompilacji na Windows.
- Dla produkcyjnych plików `macos/*.swift` wymagamy w `Screenshot`
  osadzonego obrazu lub wpisu `- [x] No visible change` z uzasadnieniem.
  Walidator sprawdza zapis obrazu bez pobierania pliku. Recenzent
  sprawdza zawartość zrzutu, użycie danych syntetycznych i widoczne
  zmiany wynikające z edycji innych plików.
- Zachowujemy zakaz `openspec/`, `.specify/` i `.kiro/` w głównym katalogu
  oraz wymóg wyjaśnienia zmian w `vendor/` w podsumowaniu.

### Co sprawdzają autor i recenzenci

Przed pracą nad nową funkcją agent sprawdza, czy opiekun nadał zgłoszeniu
`status: accepted`. Autorzy stosują Conventional Commits z opcjonalnym
zakresem dla tytułów PR i commitów. Obowiązują [zasady recenzji](docs/agents/issue-tracker.md#review)
i ograniczenie liczby otwartych PR-ów. Walidator nie ocenia tych deklaracji
ani niezależności recenzentów.

| Intencja w `Summary` | Przykład | Oczekiwany skutek scalenia do `main` |
|---|---|---|
| Ukończenie zadania | `Closes #123` | GitHub zamyka zgłoszenie. |
| Część zadania | `Part of #124` | Zgłoszenie pozostaje otwarte. |
| Kontekst | `Refs #125` | Stan zgłoszenia pozostaje bez zmian. |

Przed scaleniem porównaj zakres pracy z treścią zgłoszenia i panelem
Development. Sprawdź też komunikaty commitów oraz ostateczny komunikat
scalenia. [GitHub może zamknąć zgłoszenie przez słowo kluczowe w commicie](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/linking-a-pull-request-to-an-issue)
albo ręczne powiązanie. Dla pracy częściowej wystarczy zwykła wzmianka.
Po scaleniu sprawdź rzeczywisty stan zgłoszeń. CI nie pobiera ich etykiet,
nie porównuje list i nie zmienia stanu zgłoszeń.

### Wyniki kodu i audytu

Zachowujemy [siedem zestawów z #23](CI-PLAN.md#co-potwierdza-required-ci).
Po rozszerzeniu mamy dziewięć zadań obowiązkowych, w tym dwa nowe
(`Clippy` i `actionlint`), oraz osobny audyt. Dzięki temu awaria
formatowania nie ukryje wyniku Clippy. Zadanie `PR gate tests` sprawdza
kod walidatora na przykładach. Ocenę konkretnego PR pokazuje `PR validation`.

| Zadanie | Zakres |
|---|---|
| `Formatting & dependencies` | `cargo fmt -p <pakiet> --check` dla wszystkich pakietów zwróconych przez `cargo metadata --no-deps` oraz [kontrola drzewa zależności](scripts/check-dependencies.py). |
| `Clippy` | W przygotowanym workspace uruchomić `cargo clippy --locked --offline --workspace --all-targets --all-features` w linuksowym trybie testowym. Pozostawić domyślną wagę ostrzeżeń. |
| `actionlint` | Sprawdzić pliki w `.github/workflows/` z głównego katalogu repozytorium. Katalog `standalone/` nie zawiera workflow. |
| `Dependency audit` | Sprawdzić [Cargo.lock](Cargo.lock) przez `cargo audit --no-yanked` z aktualną bazą RustSec, bez sprawdzania wycofań z rejestru. Pokazać liczbę wyników, kompletność skanu i polecenie odtworzenia. Szczegóły zgłaszać prywatnie według [SECURITY.md](SECURITY.md). |

[Agregator](.github/scripts/required_ci.py) porównuje identyfikatory
wymaganych zadań z wynikami `needs`. Sama liczba sukcesów nie wystarcza.
Uruchamia się także po awarii poprzedników i wymaga `success` od każdego.
Nie włącza audytu ani walidacji opisu do `needs`. W podsumowaniu wymienia
wyniki oraz zakres pozostawiony do sprawdzenia na Macu.

### Ochrona gałęzi

Zachować [blokadę usunięcia i wymuszonego nadpisania `main`](https://github.com/kijewskimateusz/rusty-teams-mcp/rules/29689973)
bez wyjątków. W drugim zestawie reguł dla `refs/heads/main` wymagać
PR oraz wyników `Required CI` i `PR validation` ze źródła GitHub Actions.
Liczbę zatwierdzeń wymaganych przez GitHub ustawić na zero.
Włączyć [tryb Strict](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets#require-status-checks-to-pass-before-merging).
Po zmianie `main` autor wykonuje rebase i ponownie sprawdza nową rewizję.
Administrator ma możliwość awaryjnego obejścia kontroli wyłącznie przy
scalaniu PR. Ocena, czy sytuacja jest awaryjna, należy do administratora.

[Konfiguracja drugiego zestawu](.github/rulesets/main-pr.json) jest gotowa
do [importu w ustawieniach repozytorium](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/managing-rulesets-for-a-repository#importing-a-ruleset).
Sam plik nie zmienia ustawień. Po spełnieniu warunków z kroku 5 wybierz
**Settings → Rules → Rulesets → New ruleset → Import a ruleset**.
Przed zapisaniem sprawdź, czy wyjątek dotyczy tylko administratora
repozytorium (rola 5) i tylko PR, a źródłem obu wyników jest
[GitHub Actions](https://api.github.com/apps/github-actions) (aplikacja 15368).
Zweryfikuj oba zestawy reguł na `main`.

## Plan wdrożenia

1. **Przygotować kod w osobnym PR.** Sprawdzić formatowanie wszystkich
   pakietów i naprawić błędy Clippy przed włączeniem blokad. W punkcie
   odniesienia wymagają uwagi [eksporty w chatsvc](crates/chatsvc/src/personal/mod.rs)
   i [test dziennika operacji](crates/teams-mcp/src/browser_session/changes/journal.rs).
   Zachować współbieżność testu i potwierdzić ją przez
   `cargo test --locked -p teams-mcp --lib browser_session::changes::`.
2. **Zmienić walidator i szablon razem** (PR1–PR6, PR10). W
   [testach](.github/scripts/test_pr_gate.py) użyć syntetycznych PR-ów.
   W [skrypcie](.github/scripts/pr_gate.py) zachować lokalny
   `--dry-run` z tym samym wynikiem co w Actions. Czytać bieżący opis
   i pełną, stronicowaną listę plików. Przy zmianie nazwy uwzględnić obie
   ścieżki. Zgłosić niepełne dane, w tym przekroczenie [limitu API](https://docs.github.com/en/rest/pulls/pulls#list-pull-requests-files).
   Zaktualizować [szablon](.github/pull_request_template.md),
   [AGENTS.md](AGENTS.md), [CONTRIBUTING.md](CONTRIBUTING.md) i
   [instrukcje dotyczące zgłoszeń](docs/agents/issue-tracker.md).
3. **Przełączyć automatyzację** (PR1–PR5, PR10). Zastąpić
   `pull_request_target` w [pr-gate.yml](.github/workflows/pr-gate.yml).
   Ograniczyć uprawnienia do odczytu kodu i PR-ów. Traktować treść PR
   jako dane. Anulować starszą walidację po kolejnej edycji tego samego
   PR, bez przerywania testów kodu. Wyłączyć zapisy, wyjątki od walidacji,
   reakcje na etykiety i automatyczne ponowienia. Usunąć `stale-prs.yml`.
   Zmiany workflow i skryptów ocenić w obu niezależnych recenzjach.
4. **Rozszerzyć CI na Ubuntu** (PR7–PR9). Dodać Clippy do
   [przygotowania środowiska](.github/actions/portable-rust/action.yml),
   rozszerzyć [skrypt testów](scripts/test-portable.sh) i zadania
   w [test.yml](.github/workflows/test.yml). Uaktualnić
   [test agregatora](.github/scripts/test_required_ci.py) i listę kontroli
   w dokumentacji. Sprawdzić skrypty przez
   `python3 -B -m unittest discover -s .github/scripts` i workflow przez
   `actionlint`. Zachować blokadę zwykłej kompilacji serwera na Linuksie.
5. **Włączyć ochronę po sprawdzeniu obu wyników** (PR3, PR6, PR10–PR12).
   Potwierdzić na PR, że oba wymagane wyniki pojawiły się i przeszły
   [w ostatnich siedmiu dniach](https://docs.github.com/en/pull-requests/how-tos/merge-and-close-pull-requests/troubleshooting-required-status-checks).
   Sprawdzić automatyczne zamykanie zgłoszeń w ustawieniach repozytorium.
   Po scaleniu workflow włączyć drugi zestaw reguł. Próby awarii,
   awaryjnego obejścia i zamykania zgłoszeń wykonywać na syntetycznych
   przykładach w kopii testowej. Zapisać SHA oraz odnośniki do przebiegów.

**Poza #27.** Aktualizacje zależności i włączenie blokowania przez audyt
trafią do osobnego zgłoszenia. [Lokalne wydania](RELEASE-PLAN.md) nadal
wymagają weryfikacji na Apple Silicon i działają niezależnie od Actions.
