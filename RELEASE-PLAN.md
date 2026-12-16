# Wydawanie teams-mcp przez GitHub Releases

Wersję przygotowujesz w [Actions → Prepare release](https://github.com/kijewskimateusz/rusty-teams-mcp/actions/workflows/build.yml).
Publikujesz ją później w [GitHub Releases](https://github.com/kijewskimateusz/rusty-teams-mcp/releases).
Możesz scalić dowolną liczbę PR-ów pomiędzy wydaniami. Workflow będzie dostępny po scaleniu [jego definicji](.github/workflows/build.yml) do domyślnej gałęzi `main`.

| Czynność | Wynik |
|---|---|
| PR lub push do `main` | [Testy serwera](.github/workflows/test.yml). Numer wersji pozostaje bez zmian |
| Push tagu | Nie uruchamia przygotowania ani publikacji |
| `Prepare release` z zaznaczoną opcją `dry_run` (domyślnie) | Testy, paczka do pobrania z Actions i podgląd opisu w podsumowaniu. Bez zmian w tagach i wydaniach |
| `Prepare release` z wyłączoną opcją `dry_run` | Testy i przygotowanie szkicu z opisem i dwoma sprawdzonymi załącznikami |
| `Publish release` w GitHub Releases | Publikacja wybranego szkicu z jego plikami. Bez kolejnego budowania |

## Jak wydać wersję

1. **Wybierz numer.** Sprawdź `workspace.package.version` w [Cargo.toml](Cargo.toml). Dopuszczalne formaty to `X.Y.Z` i `X.Y.Z-rc.N`, np. `0.9.0` i `0.10.0-rc.1`. Pierwsze wydanie może zachować odziedziczony numer `0.9.0`, jeżeli tag jest wolny. Przy zmianie numeru przygotuj jeden PR z manifestem i [Cargo.lock](Cargo.lock). Po zmianie manifestu uruchom `cargo metadata --format-version 1 > /dev/null`, sprawdź różnice w pliku blokady i uruchom testy. Nie twórz tagu z wyprzedzeniem.
2. **Sprawdź podgląd.** W Actions wybierz [Run workflow](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow), chronioną gałąź `main` i potwierdź wersję w polu `version` bez prefiksu `v`. Zostaw zaznaczone `dry_run`. W podsumowaniu sprawdź zakres zmian, pełny SHA, opis, rozmiary i sumy plików. Pobierz artefakt z tego uruchomienia, jeśli chcesz sprawdzić go lokalnie.
3. **Przygotuj szkic.** Uruchom ten sam workflow z wyłączonym `dry_run`. To nowe uruchomienie pobiera bieżącą rewizję `main`. Porównaj ją z podglądem. Każde uruchomienie przypina jeden SHA na czas testów, pakowania i przygotowania opisu. Późniejsze scalenie PR-a nie zmienia już przygotowanego szkicu.
4. **Przejrzyj szkic.** W podsumowaniu musi pojawić się `Ready for manual review`. Przejdź do szkicu przez link `Review draft`. Sprawdź tag, SHA, oba pliki i opis. Dopisz wymagane migracje i ograniczenia. Zachowaj ukryty komentarz `<!-- teams-mcp … -->` w treści. Łączy on wersję, rewizję, początek zakresu i sumę archiwum z wynikiem budowania.
5. **Opublikuj w wybranym momencie.** Sprawdź, czy w międzyczasie nikt nie zajął tagu ani nie zmienił plików. Dla RC pozostaw zaznaczone `pre-release` i wyłączone `latest`. Dopiero [Publish release](https://docs.github.com/en/repositories/releasing-projects-on-github/managing-releases-in-a-repository) udostępnia wydanie. Do publikacji trafiają pliki ze szkicu.

## Co sprawdza automatyzacja

- [Warunki uruchomienia](scripts/prepare_release.py) wymagają ręcznego wywołania z [chronionej gałęzi](https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#github-context) `main`. W tym repozytorium reguła blokuje jej usuwanie i force push. Własny fork musi mieć ochronę lub aktywny zestaw reguł obejmujący `main`. Jedna grupa współbieżności chroni trwające przygotowanie przed anulowaniem przez kolejne.
- [Kontrola wersji](scripts/release_checks.py) porównuje formularz z manifestem i `cargo metadata --locked`. Workflow wyprowadza z wersji nazwę tagu `v<wersja>` oraz nazwy plików. Zajęty tag, opublikowana wersja lub inny aktywny szkic zatrzymują pracę. Przy istniejącym tagu [GitHub ignoruje wskazany SHA](https://docs.github.com/en/rest/releases/releases#create-a-release).
- Na runnerze `macos-15` [skrypt pakowania](scripts/package-teams-mcp.py) wymaga natywnego Rust `aarch64-apple-darwin`. Kompiluje panel w Swift, sprawdza podpis ad hoc aplikacji, zgodność wbudowanego serwera z CLI oraz odczyt stanu bez zakładania katalogu sesji. Sprawdza architekturę i biblioteki rozpakowanych programów, `--version`, odpowiedzi MCP `initialize` i `tools/list` oraz zakończenie po EOF w trybie demo i bez zapisanej sesji. CI nie loguje się do Teams.
- Tylko ostatnie zadanie ma `contents: write`. Uprawnienie to jest potrzebne także do [wygenerowania opisu](https://docs.github.com/en/rest/releases/releases#generate-release-notes-content-for-a-release). Zadanie pobiera artefakt po identyfikatorze z tego samego uruchomienia, sprawdza jego zawartość i porównuje sumę z wynikiem zadania macOS. Nie uruchamia pobranego programu.
- [Klient GitHuba](scripts/release_api.py) tworzy wyłącznie szkic z `draft: true`, przypiętym SHA i nazwą zaczynającą się od `[INCOMPLETE - do not publish]`. Przesyła oba pliki według ID wydania. Sprawdza [listę załączników](https://docs.github.com/en/rest/releases/assets#list-release-assets), nazwy, stan `uploaded`, rozmiary i SHA-256. W razie braku skrótu pobiera plik i oblicza sumę. Usuwa ostrzeżenie z tytułu po udanej weryfikacji.

Automatyzacja wymaga dokładnie dwóch niepustych plików dla wersji `V`.

| Załącznik | Zawartość |
|---|---|
| `teams-mcp-V-aarch64-apple-darwin.tar.gz` | Serwer `teams-mcp`, panel `Teams MCP.app` dla macOS 14 lub nowszego na Apple Silicon, przewodnik użytkownika i licencja |
| `teams-mcp-V-aarch64-apple-darwin.tar.gz.sha256` | SHA-256 archiwum oraz jego nazwa |

GitHub może dodatkowo udostępnić własne archiwa kodu źródłowego. SHA-256 pozwala sprawdzić integralność. Podpis dystrybucyjny wydawcy i notaryzacja Apple pozostają poza tym procesem.

## Skąd pochodzi opis wydania

[Generator](scripts/release_notes.py) wyznacza zakres od ostatniego opublikowanego stabilnego wydania serwera osiągalnego z wybranego SHA. Pomija szkice, RC i wydania aplikacji desktopowej. RC również zawiera pełny zakres od poprzedniej wersji stabilnej.

Przy pierwszym wydaniu lista PR-ów i bezpośrednich zmian zaczyna się po [rewizji rozgałęzienia forka](https://github.com/danieldaeschle/rusty-teams/commit/7210e57d4a73c4ba59b8cefe916f139445c51531). Jeśli istnieje techniczny tag `mcp-base`, musi wskazywać dokładnie tę rewizję. Workflow sam go nie tworzy. Przy znanym tagu początkowym GitHub generuje opis z jawnym `previous_tag_name`, `tag_name` i `target_commitish`. Błąd generatora zatrzymuje przygotowanie nowego szkicu.

[Konfiguracja kategorii](.github/release.yml) grupuje PR-y według etykiet. Pozostałe PR-y trafiają do `Other changes`. Bezpośrednie commity mają osobną sekcję. [Szablon](.github/release-notes.md) zawiera instalację, logowanie, uprawnienia, aktualizację, sprawdzanie sumy i ograniczenia. Przed każdym wydaniem zaktualizuj opis znanych ograniczeń, jeśli wyniki testów na koncie się zmieniły.

## Wznowienie i awarie

- Przy przerwanym przesyłaniu wybierz **Re-run failed jobs** w tym samym uruchomieniu. Zachowasz sprawdzony artefakt i SHA. Wznowienie sprawdza identyfikator, tag, rewizję, komentarz i już dołączone pliki. Uzupełnia tylko brakujące załączniki. Zachowuje ręczne zmiany opisu. Ponowienie kompletu weryfikuje pliki bez ich nadpisywania.
- Przy różnicy sum, obcym pliku, uszkodzonym załączniku, zmianie rewizji lub brakującym komentarzu wstrzymaj publikację. Obejrzyj szkic i zdecyduj, czy go odrzucić. Tylko po odrzuceniu nieopublikowanego szkicu przygotuj inną rewizję pod tym samym numerem. Nie usuwaj tagów opublikowanych wersji.
- Osoby z prawem zapisu mogą publikować w interfejsie GitHuba. Ochrona gałęzi `main` nie ogranicza tej czynności do właściciela. Jeżeli jest to wymagane, sprawdź uprawnienia współpracowników oraz reguły tagów `v*`.

## Aktualizacja i powrót do poprzedniej wersji

Pobierz oba pliki do osobnego katalogu. Zastąp numer w przykładzie wybraną wersją.

```sh
version=0.9.0
name="teams-mcp-$version-aarch64-apple-darwin"
shasum -a 256 -c "$name.tar.gz.sha256" &&
  tar -xzf "$name.tar.gz" &&
  "./$name/teams-mcp" --version
```

Zamknij połączenie klienta MCP i poczekaj na zakończenie procesu. Jeżeli używasz panelu, zakończ go i wymień całą aplikację `Teams MCP.app`. Zachowaj kopię poprzedniej wersji. Podmień również osobno zainstalowany program `teams-mcp`, jeśli klient z niego korzysta. Jeżeli klient korzystał z nazwanych profili, zastosuj [instrukcję aktualizacji](crates/teams-mcp/README.md#upgrading-from-named-profiles). Serwer zachowuje sesję `work`, jej uprawnienia i dziennik operacji. Pozostałe pliki pozostają nietknięte. Usuń `--profile` i jego wartość z konfiguracji klienta i skryptów. Wznów tylko klienta, który ma korzystać z tej sesji. Sprawdź `session_status`. Przy aktualizacji pomiń `logout --confirm`, który usuwa dane sesji.

Przy regresji przywróć poprzedni plik, jeśli format profilu pozostał zgodny. Przed nieodwracalną migracją opisz sposób wykonania lokalnej kopii. W repozytorium zachowaj opublikowany tag i załączniki, dodaj ostrzeżenie w opisie wadliwej wersji i przygotuj poprawkę z nowym numerem.

## Sprawdzenie procesu

`python3 -B -m unittest discover -s scripts` uruchamia lokalne testy, w tym historię Git i symulację API wydań. `scripts/test-teams-mcp.sh` obejmuje także testy serwera. Po scaleniu workflow do `main` wykonaj próbę `dry_run`. Do sprawdzenia rzeczywistej publikacji użyj świadomie wybranej wersji RC. Po publikacji pobierz oba załączniki, porównaj sumy z podsumowaniem Actions i sprawdź stdio na Macu z Apple Silicon.
