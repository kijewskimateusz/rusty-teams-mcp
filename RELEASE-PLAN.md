# Wydawanie Teams MCP z Maca

W katalogu repozytorium uruchom `task --list`, aby zobaczyć polecenia
z [Taskfile.yml](Taskfile.yml). **`task publish` publikuje wydanie**
po pomyślnych testach i weryfikacji przesłanego pliku. Sam push tagu
nie uruchamia publikacji. Do lokalnej weryfikacji commita służy `task build`.

## Wymagania

- Mac z Apple Silicon, macOS 14 lub nowszy, Xcode Command Line Tools,
  Git, Python 3.11.4+, Node.js 22 i natywny Rust z rustfmt.
  `rustc -vV` powinno pokazać `host: aarch64-apple-darwin`.
- [Task](https://taskfile.dev/docs/installation) w wersji 3.48 lub nowszej.
  Do publikacji potrzebny jest również [GitHub CLI](https://cli.github.com/manual/gh_api)
  z obsługą `gh api --paginate --slurp`. Na Macu z Homebrew zainstalujesz oba
  narzędzia przez `brew install go-task gh`. Sprawdź `task --version` i `gh --version`.
- Lokalna kopia źródeł z historią forka. Sprawdź docelowe repozytorium przez
  `git remote get-url origin`. Obsługiwane są adresy SSH i HTTPS na github.com.
  Pobierz potrzebne gałęzie przez `git fetch origin`.
- Do publikacji zaloguj się przez `gh auth login --hostname github.com`
  lub ustaw `GH_TOKEN` albo `GITHUB_TOKEN`. Konto musi móc odczytywać PR-y
  i zapisywać tagi oraz wydania. Przy różnicach w plikach workflow GitHub
  może wymagać dodatkowego [uprawnienia do modyfikowania workflow](https://docs.github.com/en/rest/releases/releases#create-a-release).
  `task build` działa bez logowania do GitHuba.

Wybieraj zaufane rewizje. Kompilacja i testy uruchamiają kod z wybranego
commita z uprawnieniami Twojego użytkownika. Próby wykorzystują dane
syntetyczne i nie wymagają logowania do Teams.

## Polecenia wydawcy

| Cel | Polecenie |
|---|---|
| Sprawdzić bieżący commit i zbudować DMG | `task build` |
| Sprawdzić nightly z gałęzi | `task build TAG=nightly REF=feature/new-menu` |
| Wydać wersję z bieżącego commita | `task publish TAG=v0.12.0` |
| Wydać kandydata z innej gałęzi | `task publish TAG=v0.12.0-rc.1 REF=origin/release/0.12` |
| Opublikować nightly | `task publish TAG=nightly REF=feature/new-menu` |

`REF` przyjmuje gałąź, tag lub SHA znany lokalnemu Gitowi. Domyślne
`HEAD` oznacza bieżący commit. Task wypisuje pełny SHA, przygotowuje
czystą kopię i osobny katalog kompilacji. Zmiany w katalogu roboczym
i przesunięcie gałęzi po rozpoczęciu próby nie zmieniają źródeł paczki.
Gotowy obraz znajdziesz w `dist/<SHA>/`.

Możesz budować lokalny commit. Do publikacji musi on być dostępny również
w repozytorium `origin` na GitHubie. Task nie wypycha gałęzi. Wynik
[Required CI](CI-PLAN.md#co-potwierdza-required-ci) dotyczy scalania do
`main`. Publikacja nie pyta o status CI.

Aby sprawdzić zmiany przed commitem, uruchom `task test` z zależnościami
w pamięci podręcznej Cargo. `task package` buduje aplikację i weryfikuje
DMG w `dist/`. Oba zadania przyjmują `TAG=nightly`. Żadne z nich niczego
nie publikuje. Każda nowa publikacja buduje paczkę z wybranego commita.

### Wersje i instalacje

- Numer w tagu `vX.Y.Z` lub `vX.Y.Z-rc.N` musi odpowiadać
  `workspace.package.version` w [Cargo.toml](Cargo.toml) wybranej rewizji.
  Zmianę wersji i [Cargo.lock](Cargo.lock) uwzględnij wcześniej w commicie.
  Wersje 0.x i wszystkie RC są oznaczane jako pre-release.
- Nightly to wydanie wstępne na żądanie. Tag zawiera datę commita i skrót
  SHA, np. `nightly-20261223-3c5b29b`. Wersja w Cargo pozostaje bez zmian.
  Wybierz kod obsługujący wariant `nightly`.
- [Obie instalacje](docs/decisions/0070-nightly-installation.md) mogą działać
  równocześnie. `Teams MCP.app` używa domyślnie portu `40615`, a
  `Teams MCP Nightly.app` portu `40616`. Zaloguj się i nadaj uprawnienia
  osobno. Kolejne nightly aktualizuje tylko instalację nightly.

## Jak sprawdzić wynik

1. [Taskfile](Taskfile.yml) pobiera zależności z blokady Cargo i uruchamia
   `test` oraz `package` na Apple Silicon. Te zadania pracują offline bez
   zmiennych `GH_TOKEN` i `GITHUB_TOKEN`. Błąd zatrzymuje proces.
2. Cargo i `swiftc` budują serwer i menu. Po dodaniu licencji i instrukcji
   `codesign` podpisuje aplikację ad hoc, a `hdiutil` tworzy DMG.
   Obraz zawiera też skrót do Applications. [Weryfikacja](scripts/package-teams-mcp.py)
   montuje obraz tylko do odczytu, sprawdza podpis i kopiuje aplikację.
   Obejmuje architekturę arm64, biblioteki, podpis, wersję i profil
   danej instalacji. Weryfikuje odczyt stanu, odmowę startu HTTP i odczytu
   tokenu przed weryfikacją konta oraz zamknięcie procesu pomocniczego.
   Testy Rust osobno sprawdzają `initialize` i `tools/list` przez HTTP.
   Task wypisuje ścieżkę i SHA-256 obrazu.
3. `task publish` tworzy [opis zmian](scripts/release_notes.py) od ostatniego
   opublikowanego `vX.Y.Z` serwera w historii wybranego commita, w tym 0.x.
   Pomija bieżący tag, szkice, RC i nightly. Bez takiego wydania zaczyna
   od rozgałęzienia forka. Grupuje PR-y według [etykiet](.github/release.yml)
   i dodaje bezpośrednie commity.
4. Polecenia `gh api` w zadaniach `github` i `upload` tworzą tymczasowy
   szkic i przesyłają jeden DMG. [Kontrola załącznika](scripts/prepare_release.py)
   porównuje nazwę, stan, rozmiar i SHA-256 pliku.
   Gdy GitHub nie podaje sumy, pobiera załącznik i oblicza ją lokalnie.
   Po weryfikacji Task tworzy brakujący tag dla wybranego SHA, publikuje wydanie
   i zwraca URL. Suma jest w opisie. GitHub osobno pokazuje archiwa źródeł.

## Po błędzie

Powtórz `task publish` z tym samym `TAG`. Każde nowe budowanie rozpoczyna się od testów.
Aby zachować rewizję po zmianie gałęzi, użyj `REF=<pełny SHA>`
z poprzedniej próby. Nie musisz zachowywać poprzedniego pliku.

| Stan na GitHubie | Wynik kolejnej próby |
|---|---|
| Szkic bez tagu w Git | Nowa próba może wskazać inny commit. Zastąpi szkic wraz z ręcznymi zmianami i plikami. |
| Tag wskazuje ten sam commit, wydania brakuje lub próba była niekompletna | Task zachowa tag, przygotuje świeży DMG i opis, ponownie sprawdzi przesłany plik i opublikuje wydanie. |
| Tag wskazuje inny commit | Task zatrzyma się bez przesuwania tagu. Wybierz pierwotny SHA albo nową wersję zgodną z Cargo. |
| Zweryfikowane nightly z tego commita jest już publiczne | Task zwróci istniejący URL bez ponownego budowania. |
| Kompletne wydanie numerowane jest już publiczne | Task zakończy pracę bez nadpisywania wersji. |

Przy błędzie dostępu sprawdź `gh auth status`, uprawnienia konta, repozytorium
`origin` i dostępność commita. Przy konflikcie z innym wydaniem sprawdź
[zasady ponawiania](docs/decisions/0068-local-release.md#retrying-a-publication).
Polecenie `python3 -B -m unittest discover -s scripts` uruchamia Task
w tymczasowych repozytoriach z symulacją kompilacji i GitHub CLI.
Te testy nie wymagają konta ani połączenia z GitHubem.

## Aktualizacja i powrót do poprzedniej wersji

Wykonaj polecenie sprawdzające SHA-256 z opisu wydania w katalogu pobranego
pliku. Po wyniku `OK` zamknij klientów MCP i aplikację danego wariantu.
Otwórz DMG i przeciągnij aplikację do Applications.
Jeżeli klient uruchamiał serwer poleceniem, wyłącz ten wpis
i ustaw [URL i nagłówek autoryzacji](README.md#streamable-http).
Przy przejściu z poprzedniej wersji HTTP zachowaj adres i token.
Po weryfikacji sprawdź **Permissions → Review exceptions** przed ponownym
podłączeniem klientów. Włączony wcześniej globalny wyjątek zaznacza
18 dotychczasowych grup. Integracje używające `sending_policy` lub
`skip_review` muszą przejść na [`write_policies`](crates/teams-mcp/README.md#can-i-send-a-message).
Jeśli serwer jest zatrzymany,
wybierz **Start Server**. Zachowaj istniejące połączenie z Teams.

**Powrót do starszej wersji nie jest obsługiwany.** Przy zapisie ustawień
HTTP aplikacja dodaje do `p-work.http.json` pole `start_on_launch`.
Starsza wersja odrzuca ten plik nawet po **Stop Server**, gdy pole ma
wartość `false`. Nie może wtedy uruchomić HTTP ani odczytać tokenu.

Jeśli po przywróceniu starszej aplikacji wystąpi ten problem, zamknij ją
i ponownie zainstaluj wersję obsługującą ten format w tym samym wariancie
(wydanie numerowane lub Nightly). Zachowaj profil i ustawienia HTTP.
Po weryfikacji uruchom serwer, jeśli jest zatrzymany. Reset ustawień
zmieniłby token.

Przed nieodwracalną migracją opisz sposób wykonania kopii profilu.
Wadliwą wersję oznacz ostrzeżeniem i wydaj poprawkę z nowym numerem.
