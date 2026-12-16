# Wydawanie teams-mcp przez GitHub Releases

**Propozycja z 16 grudnia 2026 r.** Właściciel wybiera moment przygotowania wersji, przegląda w szkicu automatycznie wygenerowany opis, archiwum i sumę kontrolną, a następnie publikuje wydanie. Pomiędzy wydaniami można scalić dowolną liczbę PR-ów. Ten dokument opisuje plan. Dotychczasowe wyzwalacze GitHub Actions pozostają aktywne.

`teams-mcp` to lokalny program uruchamiany przez klienta MCP przez stdio. Każde wydanie zawiera jedno archiwum dla [macOS na Apple Silicon](docs/decisions/0056-apple-silicon-only.md) i plik z jego sumą SHA-256. Użytkownik sam decyduje, kiedy zaktualizować swój program. Nie wymaga hostingu, stale działającej usługi ani logowania do Teams w CI.

| Twoja decyzja | Co ma zrobić GitHub |
|---|---|
| Scalasz PR | Uruchomić testy i zostawić numer wersji bez zmian |
| Uruchamiasz `Prepare release` | Zbudować i sprawdzić paczkę, wygenerować opis wydania i dołączyć oba pliki do szkicu |
| Wybierasz `Publish release` | Udostępnić sprawdzoną paczkę i sumę kontrolną z zaakceptowanym opisem |

## Co działa dzisiaj

| Zdarzenie | Skutek w obecnej konfiguracji |
|---|---|
| PR lub push do `main`, w tym merge | [Testy serwera](.github/workflows/test.yml) bez publikacji |
| Ręczne uruchomienie [Package teams-mcp](.github/workflows/build.yml) | Testy i pakowanie bez publikacji. Archiwum i plik sumy można pobrać z Actions |
| Push tagu pasującego do `v*` | Po testach i budowaniu automatyczna publikacja GitHub Release z wygenerowanym opisem, archiwum i sumą SHA-256 |

**Do czasu zmiany workflow push tagu `v*` oznacza zgodę na publikację.** Obecna konfiguracja nie porównuje tagu z wersją programu. [Skrypt pakowania](scripts/package-teams-mcp.py) bierze numer z [Cargo.toml](Cargo.toml), obecnie `0.9.0`. Sprawdza też tożsamość rozpakowanego programu przez MCP. Zadanie publikujące weryfikuje sumę SHA-256 archiwum dla `aarch64-apple-darwin`.

## Jak będzie wyglądało wydanie

1. **Zbierz zmiany.** Po kilku PR-ach wybierz numer wydania. Gdy numer się zmienia, przygotuj jeden PR z `workspace.package.version` i odpowiadającym mu [Cargo.lock](Cargo.lock). Zwykłe PR-y nie zmieniają wersji. Na pierwsze wydanie można zachować `0.9.0`, jeśli tag jest wolny. To numer odziedziczony z projektu bazowego.
2. **Przygotuj szkic.** W Actions wybierz proponowany workflow `Prepare release`, gałąź `main`, wpisz numer wersji i uruchom go przez [Run workflow](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow). Formularz wymaga potwierdzenia numeru. Opcja próbna `dry_run` przygotowuje paczkę i podgląd opisu bez zapisu tagu ani szkicu.
3. **Sprawdź wynik.** Podsumowanie uruchomienia ma zawierać link do szkicu, pełny SHA, zakres zmian, status testów oraz nazwy, rozmiary i sumy obu załączników. Otwórz szkic, uzupełnij ewentualne instrukcje migracji i sprawdź komunikaty o ograniczeniach.
4. **Opublikuj w wybranym momencie.** Dopiero [Publish release](https://docs.github.com/en/repositories/releasing-projects-on-github/managing-releases-in-a-repository) udostępnia gotowe pliki. Do publikacji trafia dokładnie to archiwum, które zweryfikowano. Szkic można zostawić do późniejszej decyzji lub odrzucić.

Przykładowo po scaleniu pięciu PR-ów można przygotować szkic `v0.10.0` w środę i opublikować go w piątek. Szósty PR scalony w czwartek trafi do następnego wydania. Żeby dołączyć go wcześniej, trzeba świadomie zastąpić nieopublikowany szkic i ponownie zweryfikować nową rewizję.

## Co ma zrobić automatyzacja

### 1. Ustalić wersję i rewizję

- Zostawić [CI](.github/workflows/test.yml) na PR-ach i `main`. W workflow wydania zastąpić ścieżkę publikacji po `push.tags` ręcznym `workflow_dispatch`. Usunąć też dotychczasowy krok automatycznie publikujący z tagu. Na czas przejścia utrzymać jeden sposób publikacji.
- Przyjmować tylko uruchomienie z chronionej gałęzi `main`. Zapamiętać `github.sha` zdarzenia. W każdym zadaniu pobrać tę samą rewizję, również przy ponowieniu. Wygenerować nazwę tagu z wersji po walidacji. Dopuszczalne formaty to `X.Y.Z` i `X.Y.Z-rc.N`. Wydania RC oznaczać jako prerelease i nie ustawiać ich jako najnowszej wersji stabilnej.
- Wymagać zgodności formularza, `workspace.package.version`, metadanych pakietu `teams-mcp` z `cargo metadata --locked`, wyniku `teams-mcp --version`, odpowiedzi MCP `initialize`, nazwy archiwum i tagu `v<wersja>`. Przerwać przy konflikcie, istniejącym opublikowanym wydaniu lub zajętym tagu. Przy istniejącym tagu GitHub ignoruje `target_commitish`, co opisuje [API wydań](https://docs.github.com/en/rest/releases/releases#create-a-release).
- Użyć jednej grupy współbieżności dla przygotowania wydań z `cancel-in-progress: false`. Przed zapisem ponownie sprawdzić nazwę, tag i aktywne szkice. Nie zastępować innego kandydata automatycznie.

### 2. Zbudować i sprawdzić archiwum

Użyć obecnych testów na czystej kopii źródeł i [skryptu pakowania](scripts/package-teams-mcp.py). Na [runnerze GitHub](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) `macos-15` sprawdzić, czy `rustc -vV` podaje `host: aarch64-apple-darwin`. Zbudować program poleceniem `cargo build --locked --release -p teams-mcp`.

Dla wersji `V` do sekcji **Assets** wydania dołączyć dwa pliki.

| Plik | Zawartość |
|---|---|
| `teams-mcp-V-aarch64-apple-darwin.tar.gz` | Program dla macOS na Apple Silicon, przewodnik użytkownika i licencja |
| `teams-mcp-V-aarch64-apple-darwin.tar.gz.sha256` | Suma SHA-256 archiwum i jego nazwa |

Automatyczne archiwa kodu źródłowego GitHuba nie wchodzą do tego zestawu.

- Rozpakować paczkę. Sprawdzić, czy program jest plikiem Mach-O zawierającym wyłącznie kod `arm64` i czy odwołuje się tylko do bibliotek systemowych. Odrzucić również pliki uniwersalne z dodatkowymi architekturami.
- Sprawdzić wersję, start i zakończenie procesu po EOF oraz `tools/list` w trybie demo i z pustym profilem. Testy są lokalne i nie wymagają danych konta. Podpis wydawcy i notaryzacja Apple pozostają osobnymi decyzjami. SHA-256 służy do sprawdzania integralności.
- Wymagać dokładnie jednej pary plików o oczekiwanych nazwach, niezerowych rozmiarach i poprawnej sumie. Odrzucić duplikaty, dodatkowe ścieżki i niepełny zestaw. W podsumowaniu podać nazwę archiwum, SHA-256 i rewizję.

### 3. Wygenerować release notes

- Wywołać [GitHub Generate release notes](https://docs.github.com/en/rest/releases/releases#generate-release-notes-content-for-a-release) z `tag_name`, `target_commitish` równym wybranemu SHA i jawnym `previous_tag_name`. Do stabilnego wydania włączyć zmiany od poprzedniego opublikowanego stabilnego wydania **tego serwera** osiągalnego z wybranej rewizji. Pominąć szkice i RC jako punkty początkowe. Dla RC pokazać pełny zakres od tej samej wersji stabilnej.
- Przy pierwszym wydaniu użyć rewizji rozgałęzienia [`7210e57d4a73`](https://github.com/danieldaeschle/rusty-teams/commit/7210e57d4a73c4ba59b8cefe916f139445c51531). Po sprawdzeniu historii można oznaczyć ją jednorazowym tagiem technicznym `mcp-base`, który nie pasuje do `v*`. Do tego czasu generować listę PR-ów i zmian z zakresu od tej rewizji do wybranego SHA. Nie dołączać całej historii klienta desktopowego. Pierwszy opis powinien też krótko wyjaśnić instalację, logowanie i domyślne uprawnienia.
- Dodać [konfigurację kategorii GitHuba](https://docs.github.com/en/repositories/releasing-projects-on-github/automatically-generated-release-notes) w `.github/release.yml`. Grupować PR-y według etykiet zmian niezgodnych wstecz, funkcji, poprawek i dokumentacji. Na końcu zebrać pozostałe PR-y przez `*`. Tytuły PR-ów powinny opisywać skutek dla użytkownika. Sprawdzić, czy bezpośrednie commity lub praca zaimportowana jednym commitem wymagają dopisku.
- Do wygenerowanej treści dodać wersję, wymagania dotyczące sprzętu (Mac z układem Apple Silicon) i przeglądarki (domyślnie Chrome, do wyboru też Chromium, Edge lub Brave), instrukcje aktualizacji, sposób weryfikacji sumy i znane ograniczenia. Wyraźnie oddzielić testy offline od testów na koncie. Przykładowo dostawa zaplanowanego wpisu z etapu 11 nadal wymaga potwierdzenia na jednoosobowym kanale. Błąd generatora zatrzymuje przygotowanie szkicu.

### 4. Utworzyć szkic i zweryfikować załączniki

Testy i budowanie używają `contents: read`. Tylko ostatnie zaufane zadanie dostaje `contents: write`. Takiego uprawnienia [GitHub wymaga również do wygenerowania opisu](https://docs.github.com/en/rest/releases/releases#generate-release-notes-content-for-a-release). W trybie `dry_run` zadanie kończy się po wygenerowaniu podglądu. Jeśli próba ma działać wyłącznie z uprawnieniami do odczytu, podgląd można zbudować lokalnie z historii zmian.

Zadanie nie uruchamia pobranego programu. Przyjmuje sprawdzone artefakty z tego samego uruchomienia, tworzy [szkic wydania](https://docs.github.com/en/rest/releases/releases#create-a-release) z `draft: true`, wybranym SHA i wygenerowanym opisem. Następnie przesyła pliki według identyfikatora wydania. Po przesłaniu odczytuje [listę załączników](https://docs.github.com/en/rest/releases/assets#list-release-assets) i porównuje nazwy, stan `uploaded`, rozmiary i skróty z wynikami lokalnymi. Jeśli API nie zwróci skrótu, pobiera plik i oblicza go ponownie.

Oznaczyć szkic jako gotowy w podsumowaniu dopiero po zakończeniu kontroli. Przy błędzie przesyłania pozostawić wyraźnie opisany niekompletny szkic. Przy wznowieniu odszukać go przez uwierzytelnioną [listę wydań](https://docs.github.com/en/rest/releases/releases#list-releases) i sprawdzić identyfikator, tag oraz SHA. Uzupełniać tylko brakujące pliki z tego samego zestawu. Każda różnica sumy lub rewizji wymaga decyzji właściciela o odrzuceniu szkicu i ponownym przygotowaniu wersji. Zachować ręczne poprawki opisu.

**Kto może publikować.** Ręczne kliknięcie w GitHub Releases daje kontrolę nad terminem osobom z prawem zapisu. Jeżeli publikować ma wyłącznie właściciel, przed wdrożeniem należy sprawdzić uprawnienia repozytorium i reguły tworzenia tagów `v*`. Opcjonalnie można dodać zadanie publikacji po zatwierdzeniu przez właściciela w [chronionym środowisku GitHub](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments), o ile plan repozytorium to umożliwia. Samo zabezpieczenie zadania Actions nie ogranicza publikacji bezpośrednio w interfejsie GitHuba.

## Aktualizacja i powrót do poprzedniej wersji

Pobrać archiwum dla `aarch64-apple-darwin` i odpowiadający mu plik `.sha256`. Zweryfikować sumę, rozpakować do osobnego katalogu i sprawdzić `teams-mcp --version`. Zamknąć połączenie klienta MCP i poczekać na zakończenie procesu. Zachować poprzedni plik, podmienić program pod skonfigurowaną ścieżką i wznowić klienta. Sprawdzić `session_status`. Profil, polityki dostępu i dziennik operacji pozostają na miejscu. Instrukcja aktualizacji nie powinna wymagać `logout --confirm`, który kasuje profil.

Przy regresji przywrócić poprzedni plik, jeśli format profilu pozostał zgodny. Każdą nieodwracalną migrację trzeba opisać przed publikacją wraz z instrukcją wykonania lokalnej kopii. W repozytorium zachować opublikowany tag i załączniki, dodać ostrzeżenie w opisie wadliwej wersji i przygotować poprawkę z nowym numerem.

## Kolejność wdrożenia i kryteria odbioru

1. Dodać testy walidacji numeru, nazw i sum, zachowując istniejący skrypt pakowania. Rozbieżne wersje, niewłaściwa architektura, brakujący, dodatkowy lub uszkodzony plik muszą kończyć próbę błędem.
2. Przygotować generator opisu i próbę bez zapisu. Sprawdzić pierwsze wydanie, kilka PR-ów, PR bez etykiety, wydanie po RC i commit bez PR-a. Próba nie tworzy tagu, szkicu ani wydania.
3. Zmienić wyzwalacz i dodać przygotowanie szkicu. Sprawdzić w repozytorium testowym, że merge, push tagu i błąd pakowania nie publikują wydania. Przetestować dwukrotne uruchomienie, przerwane przesyłanie i zmianę `main` podczas budowania.
4. Ręcznie opublikować próbne RC po weryfikacji obu plików. Pobrać je z wydania, sprawdzić sumę i uruchomić test stdio na komputerze Mac z układem Apple Silicon. Potwierdzić, że publikacja użyła sprawdzonych plików i nie uruchomiła kolejnego wydania.
