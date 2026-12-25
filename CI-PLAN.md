# CI i lokalne wydania teams-mcp

Specyfikacja i plan wdrożenia [#23](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/23)
po uzgodnieniach z 24 grudnia 2026 r. Procedury operacyjne opisują
[instrukcja testów na Ubuntu](CONTRIBUTING.md#portable-checks) i
[instrukcja wydawania](RELEASE-PLAN.md).

[Plan dla #27](PR-PLAN.md) opisuje kolejne zmiany w kontrolach PR
i ochronie `main`. Procedura wydawania pozostaje bez zmian.

[Kryteria odbioru](#kryteria-odbioru) · [Specyfikacja](#specyfikacja) · [Plan implementacji](#plan-implementacji)

**Cel.** Recenzent dostaje wyniki dla każdej zmiany, nawet gdy GitHub nie
ma wolnego Maca. Wydawca może na swoim Macu sprawdzić wybrany commit
i opublikować dokładnie ten plik, który przeszedł weryfikację.

## Kryteria odbioru

Pierwsze cztery wiersze odpowiadają kolejno warunkom z #23. Kolejne
obejmują uzgodnione rozszerzenia procesu wydawania.

| ID | Próba | Oczekiwany wynik |
|---|---|---|
| CI1 | Otwórz lub zaktualizuj PR, następnie sprawdź push do `main`. | Dla każdej rewizji rusza dziewięć niezależnych zestawów na Ubuntu. Żaden nie czeka na Maca. |
| CI2 | W testowej kopii dopuść odczyt spoza zakresu, a w osobnej próbie wysłanie bez wymaganej zgody. | Każda regresja osobno powoduje błąd `Security & permissions` i blokuje `Required CI`. Pozostałe zestawy kończą pracę. |
| CI3 | Pozostaw jeden zestaw w kolejce. Sprawdź też błąd, pominięcie i anulowanie. | Widać stan każdego zestawu. Tylko dziewięć sukcesów dla tej samej rewizji daje zielone `Required CI`. |
| CI4 | Przy niedostępnym CI uruchom lokalnie budowanie, następnie sprawdź publikację z symulowanym GitHubem. | Wynik podaje pełny SHA, wynik testów na Apple Silicon, ścieżkę i SHA-256 sprawdzonego DMG. Błąd testów lub kontroli paczki zatrzymuje publikację. |
| W1 | Wybierz commit spoza `main`, przesuń gałąź w trakcie budowania. Powtórz przy czerwonym CI. | W obu próbach każda operacja dotyczy SHA wybranego na początku danej próby. Brak zapytań o wyniki Actions. |
| W2 | Wydaj wersję 0.x, RC, zwykłą wersję od 1.0.0 i nightly. Sprawdź też niezgodny numer. | Tylko zwykła wersja od 1.0.0 jest stabilna. Niezgodność z Cargo zatrzymuje wydanie numerowane przed zmianami na GitHubie. |
| W3 | Zbuduj historię z opublikowanym `v0.11.0`, późniejszym RC, nightly, szkicem i wydaniem z innej gałęzi. | Opis zawiera PR-y i bezpośrednie commity od `v0.11.0` do wybranego SHA, bez powtórzeń i zmian z obcej gałęzi. |
| W4 | Prześlij uszkodzony lub niepełny DMG. Przerwij także próbę tuż po utworzeniu szkicu. | Brak nowej publicznej wersji. Ponowienie zastępuje niekompletne wydanie zgodnie z [regułami tagów](docs/decisions/0068-local-release.md#retrying-a-publication). Po sukcesie jest jeden DMG i zgodna suma w opisie. |
| W5 | Uruchom oba warianty obok siebie. Wygeneruj nowy token, zatrzymaj serwer i wyloguj się w jednym z nich. | Druga instalacja zachowuje sesję, uprawnienia, dziennik, działające połączenie i własne ustawienia. Kolejne nightly korzysta z profilu nightly. |

## Specyfikacja

### Co potwierdza Required CI

[Workflow testów](.github/workflows/test.yml) uruchamia poniższe zadania
na Ubuntu, z dostępem tylko do odczytu.
[ADR 0071](docs/decisions/0071-pr-checks.md) rozszerza zakres kontroli z #23.

| Wynik w GitHub Actions | Co musi się wykonać |
|---|---|
| Rust tests | Przenośne testy całego workspace, łącznie z testami spoza bibliotek w pozostałych pakietach. |
| Security & permissions | Rzeczywiste ścieżki odczytu i wysyłania w serwerze z symulowanymi odpowiedziami Teams. Inicjalizacja MCP, lista narzędzi, równoległe sesje HTTP i rozłączenie klienta. |
| Integration tests | Osobny proces pomocniczy menu w testach `http`, `permissions` i `browser_session`. |
| Formatting & dependencies | `cargo fmt -p <pakiet> --check` dla całego workspace i kontrola zależności przez `cargo tree`. |
| Clippy | `cargo clippy --locked --offline --workspace --all-targets --all-features`. Ostrzeżenia nie blokują scalenia. |
| actionlint | Sprawdzenie workflow w `.github/workflows/`. |
| Release automation tests | `python3 -B -m unittest discover -s scripts` z lokalną historią Git, Task 3.48+ i symulacją GitHub CLI. |
| JavaScript tests | `node --test crates/chatsvc/tests/trouter_observer.mjs crates/session/tests/file_transfer.mjs`. |
| PR gate tests | `python3 -B -m unittest discover -s .github/scripts`. Obejmuje testy walidatora, agregatora i raportu audytu. |

`Required CI` zbiera te wyniki. Osobny [PR validation](.github/workflows/pr-gate.yml)
sprawdza opis. Oba wyniki wchodzą do [reguł scalania](PR-PLAN.md#ochrona-gałęzi).
`Dependency audit` dostarcza informacji o zależnościach i pozostaje poza agregatorem.
Recenzent widzi przy nim informację, że Swift, natywne zachowanie macOS
i gotowy DMG sprawdza się lokalnie. Wynik lokalny należy powiązać z SHA.
Gdy nikt nie sprawdził danej rewizji na Macu, pozostaje ona niezweryfikowana
na tej platformie. Znane błędy z Maca należy rozpatrzyć przed scaleniem.

Linux służy wyłącznie do testów. Zwykła kompilacja serwera na Linuksie
pozostaje zablokowana. Wersja testowa nie trafia do dystrybucji.
Jedyną obsługiwaną platformą pozostaje macOS na Apple Silicon.

### Co potwierdza publikacja

[Polecenia wydawcy](RELEASE-PLAN.md#polecenia-wydawcy)
realizują [ADR 0068](docs/decisions/0068-local-release.md) i
[ADR 0069](docs/decisions/0069-release-dmg.md). Weryfikacja z
[ADR 0057](docs/decisions/0057-release-draft-verification.md) obejmuje
nadal konkretny commit, działanie gotowej paczki i zgodność przesłanych danych.

1. **Wybór źródła.** `task build` przyjmuje dowolną lokalnie dostępną gałąź, tag
   lub commit. Domyślnie wybiera `HEAD`. `task publish` wymaga również dostępności
   commita w docelowym repozytorium GitHub. Nie wypycha gałęzi, nie sprawdza
   statusu zadania ani wyniku CI. Każda nowa próba ustala pełny SHA raz.
2. **Weryfikacja lokalna.** W czystej kopii tej rewizji Task uruchamia
   [pełny zestaw natywny](Taskfile.yml), buduje serwer
   `aarch64-apple-darwin` i menu dla macOS 14+, tworzy DMG, montuje go
   i sprawdza skopiowaną aplikację. Tu kończy się `task build`. Nie wymaga
   dostępu do API GitHuba. Każda nowa publikacja wykonuje te same kroki.
3. **Wersja i opis.** Tag `vX.Y.Z` lub `vX.Y.Z-rc.N` musi odpowiadać
   wersji w wybranym commicie. Skrypt nie zmienia manifestu. Nightly
   powstaje na żądanie z datą commita i skrótem SHA w tagu, np.
   `nightly-20261223-3c5b29b`. [Początek zakresu zmian](GLOSSARY.md#release-verification)
   wyznacza ostatnie opublikowane i osiągalne wydanie serwera `vX.Y.Z`,
   także oznaczone jako pre-release. Pomijamy bieżący tag, wersje
   desktopowe, RC, nightly i szkice. Bez pasującego wydania zakres liczymy
   od punktu rozgałęzienia forka.
4. **Publikacja.** Jedno wywołanie `task publish TAG=…` przygotowuje tymczasowy szkic,
   wysyła jeden DMG, weryfikuje zdalny plik i publikuje wydanie pod tagiem
   wskazującym wybrany SHA. Zwraca URL. Opis zawiera changelog, SHA commita,
   wynik weryfikacji na Macu, SHA-256 pliku i instrukcję instalacji.
   Sam push tagu niczego nie publikuje. Nie ma podglądu, trybu `dry_run`,
   dodatkowego ręcznego kroku ani publikacji z Actions.
5. **Powtórzenie.** Szkic bez tagu można zastąpić wydaniem z nowej rewizji.
   Przy istniejącym tagu wolno zastąpić niekompletne wydanie wyłącznie
   dla tego samego commita. Przy innym SHA zachowujemy tag i wydanie.
   Dla zweryfikowanego nightly z tym samym pełnym SHA zwracamy istniejący
   link, również następnego dnia. Nie ma lokalnego stanu do wznawiania.

### Dwie niezależne instalacje

[ADR 0070](docs/decisions/0070-nightly-installation.md) określa nazwy,
katalogi i porty. `Teams MCP.app` zachowuje `RustyTeamsMcp` i port `40615`.
`Teams MCP Nightly.app` ma własny identyfikator aplikacji, katalog
`RustyTeamsMcpNightly` i port `40616`. Pierwszy start nightly wymaga
osobnego logowania i nadania uprawnień. Menu oraz CLI wewnątrz tej samej
aplikacji korzystają z jednego profilu. Żaden wariant nie przejmuje sesji,
zgód ani kontroli nad procesem drugiego.

## Plan implementacji

Zgodnie z [zasadami projektu](docs/agents/issue-tracker.md#before-starting)
implementację funkcji rozpoczynamy po nadaniu #23 etykiety `status: accepted`
przez opiekuna repozytorium. Testy używają syntetycznych danych,
tymczasowych profili i symulacji usług. Nie wymagają konta Teams.

Etapy 1–2 dają recenzentom niezależne wyniki. Etapy 3–5 przygotowują
lokalny proces wydawania. Etap 6 przełącza oba procesy jednocześnie.

### 1. Uruchomić testy serwera na Ubuntu

- W [build.rs](crates/teams-mcp/build.rs) dopuścić jawny tryb testowy
  wyłącznie dla Linuksa. Samo `cfg(test)` nie obejmie programu uruchamianego
  przez [testy integracyjne](crates/teams-mcp/tests/common/mod.rs).
  Jeśli tryb włącza zmienna środowiskowa, uwzględnić jej zmianę w Cargo
  przez `cargo:rerun-if-env-changed`.
- Sprawdzić blokady w [profile.rs](crates/teams-mcp/src/profile.rs),
  gniazdo właściciela w [control.rs](crates/teams-mcp/src/control.rs)
  i [izolację przeglądarki](crates/browser/src/isolated.rs). Wydzielać
  wyłącznie konkretne przypadki zależne od macOS. Zachować kontrolę
  użytkownika gniazda, uprawnień i izolacji profilu.
- Wykorzystać istniejące testy [zakresu](crates/teams-mcp/src/browser_session.rs),
  [historii](crates/teams-mcp/src/browser_session/history.rs) i
  [zatwierdzania](crates/teams-mcp/src/browser_session/changes.rs).
  Sprawdzić odebranie dostępu w trakcie odczytu, wyniki z pamięci podręcznej,
  zmianę adresata, próbę ponownego użycia zgody i wysłanie bez zgody.
  Potwierdzić brak wywołania wysyłki w symulatorze. Testy zapisów uruchamiać
  przez `cargo test --locked -p teams-mcp --lib browser_session::changes::`.

**Odbiór CI1 i CI2.** Porównać listy testów na obu systemach, uzasadnić
każdy przypadek pozostawiony na Macu. Punktem odniesienia są 33 testy
procesowe w wersji 0.11.0. Pusty wybór krytycznych testów ma kończyć się
błędem. Po udanym teście na Ubuntu zwykłe `cargo build --locked -p teams-mcp`
bez trybu testowego ma nadal zawieść w tym samym katalogu kompilacji.

### 2. Rozdzielić wyniki w Actions

- W [test.yml](.github/workflows/test.yml) zdefiniować dziewięć zadań bez
  wzajemnych zależności. Zachować przygotowanie samodzielnego workspace
  przez `--stage standalone`, pobieranie z `Cargo.lock` dla właściwej platformy
  i późniejsze testy offline. Oddzielić pamięć podręczną według platformy.
- Agregator ma w `needs` wszystkie dziewięć zadań. Uruchamia się także po
  błędzie poprzedników i wymaga `success` od każdego. Pokazuje wyniki
  i zakres pozostawiony do weryfikacji na Macu. Zachować osobny wynik `PR validation`.
- Dotychczasowy workflow wywoływał `test.yml` przed pakowaniem.
  Przenieść pełne testy natywne do lokalnej publikacji w tej samej zmianie.

**Odbiór CI1–CI3.** Sprawdzić działanie na PR i po scaleniu. Porównać
wyniki przy błędzie jednej grupy i przy dziewięciu sukcesach. Dopiero gdy
GitHub rozpozna `Required CI` i `PR validation`, postępować zgodnie z
[planem wdrożenia](PR-PLAN.md#plan-wdrożenia).

### 3. Rozdzielić instalacje numerowaną i nightly

- Przekazać wariant kompilacji do serwera, menu i pakowania. Ujednolicić
  ścieżki profilu, [port HTTP](crates/teams-mcp/src/http/settings.rs),
  [pomoc CLI](crates/teams-mcp/src/main.rs) i [konfigurację klienta](macos/ClientSetup.swift).
  Zachować jawne ustawienia portu
  i możliwość wskazania tymczasowego `TEAMS_MCP_HOME` w testach.
- Dodać próby z dwoma procesami oraz testy w [MenuTests.swift](macos/Tests/MenuTests.swift).
  Sprawdzić, do którego programu, portu i gniazda prowadzą działania z menu.

**Odbiór W5.** Wykonać próby w obie strony. Sprawdzić pierwszy start,
aktualizację nightly oraz brak możliwości użycia tokenu, zatwierdzenia lub
blokady z drugiej instalacji.

### 4. Zbudować i sprawdzić lokalny DMG

- W [Taskfile.yml](Taskfile.yml) dodać `task build`. Rozwiązać `REF` do pełnego
  SHA, przygotować czystą kopię i osobny `CARGO_TARGET_DIR`. Odczytać
  [wersję i datę](scripts/release_build.py) z wybranego commita. Uruchomić
  zadania `test` i `package` bez tokenów wydawcy. Wywołać Git, Cargo, Swift
  i narzędzia macOS bezpośrednio z Taskfile.
- Rozszerzyć [pakowanie](scripts/package-teams-mcp.py) i
  [kontrole plików](scripts/release_checks.py) o DMG. Umieścić instrukcję
  i licencję w zasobach aplikacji przed podpisaniem ad hoc. Do obrazu dodać
  skrót do Applications. Sprawdzić program pomocniczy w `Contents/MacOS/teams-mcp`.
- Z gotowego obrazu skopiować aplikację do pustego katalogu. Sprawdzić
  podpis, architekturę arm64 i biblioteki obu programów, zgodność wbudowanego
  serwera z kompilacją, wersję, odczyt stanu bez zakładania sesji,
  odmowę uruchomienia HTTP i odczytu tokenu przed weryfikacją oraz
  zamknięcie procesu pomocniczego. Zwolnić obraz także po błędzie.

**Odbiór CI4 i W1.** Uruchomić `task test` oraz sprawdzić
oba warianty DMG na Apple Silicon. Potwierdzić izolację instalacji i brak
zmian w prywatnym profilu. Wykrycie uszkodzonej aplikacji ma przerwać wydanie.
Podpis Developer ID i notaryzacja pozostają poza zakresem.

### 5. Zautomatyzować publikację i powtórzenie po awarii

- Podłączyć `task publish TAG=…` do tej samej lokalnej weryfikacji.
  Umieścić operacje zapisu przez `gh api` w [Taskfile.yml](Taskfile.yml).
  [Odczytać zdalny tag](scripts/release_api.py) jako pełny SHA commita,
  również dla tagu z adnotacją. [Powtórzyć kontrolę](scripts/prepare_release.py)
  przed zmianą szkicu i przed publikacją. Nigdy nie przesuwać ani nie usuwać tagu.
- Przed zwróceniem linku do istniejącego nightly sprawdzić, czy jest
  publiczne, tag wskazuje ten sam commit, a pojedynczy DMG ma sumę
  zgodną z opisem. Sam skrót SHA w nazwie tagu nie wystarcza.
- W [release_notes.py](scripts/release_notes.py) usunąć założenia o
  wydaniach stabilnych i PR-ach wyłącznie do `main`. Dla zakresu
  `baza..SHA` grupować PR-y według [etykiet](.github/release.yml), dodać
  bezpośrednie commity i zaktualizować [szablon](.github/release-notes.md).
  Przy nightly z commita będącego bazą opisać brak zmian od tej wersji.
- Po udanych testach i przygotowaniu opisu zastąpić niekompletny szkic
  i jego pliki. Przed upublicznieniem porównać nazwę, stan `uploaded`,
  rozmiar i SHA-256 jedynego załącznika z wynikiem lokalnym. Gdy API nie
  zwraca sumy, pobrać plik i policzyć ją lokalnie. Brak zgodności kończy próbę.
  Nie dołączać ZIP, TAR ani pliku z sumą. Automatyczne archiwa kodu
  źródłowego GitHuba nie wchodzą do liczby przesłanych załączników.

**Odbiór CI4 i W1–W4.** W testach offline zasymulować także zmianę gałęzi
między próbami, zajęcie tagu w trakcie budowania, brak zdalnego commita,
utratę odpowiedzi po publikacji nightly i kolizję skróconych SHA.
Sprawdzić, że przy konflikcie tagu nie ma zapisów i że ponowienie po
awarii działa w pustym katalogu. Kompletne wydanie numerowane zachowuje
dotychczasową ochronę przed nadpisaniem.

### 6. Przełączyć proces wydawania

- Po potwierdzeniu etapów 1–5 usunąć `build.yml`, zbędne wywołanie
  `workflow_call` i pozostałe zadania macOS. Razem z nimi usunąć kod
  podglądu, przekazywania archiwów między zadaniami i wznawiania szkicu.
  Zachować pełny lokalny zestaw natywny.
- Zaktualizować [instrukcję wydawania](RELEASE-PLAN.md), [instalację](README.md),
  [przewodnik serwera](crates/teams-mcp/README.md), [mapę projektu](ROADMAP.md),
  [zasady współpracy](CONTRIBUTING.md) i [instrukcje agentów](AGENTS.md).
  Opisać wymagane narzędzia i dostęp do GitHuba, sprawdzenie sumy z opisu,
  aktualizację aplikacji oraz zmianę ścieżki CLI u użytkowników archiwów.

**Odbiór całości.** Zachować wyniki dziewięciu grup i agregatora dla PR i
`main`, wynik pełnych testów na Macu z SHA i sumą DMG oraz wyniki prób
awarii z symulatorem GitHuba. Sprawdzić, że żaden workflow nie wymaga
Maca ani nie publikuje wydania. Przy pierwszym rzeczywistym wydaniu
porównać tag, opis i sumę pobranego DMG z lokalnym wynikiem, a następnie
uruchomić aplikację z tej kopii.
