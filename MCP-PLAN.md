# Rusty Teams jako samodzielny serwer MCP

Plan dla forka `rusty-teams-mcp` z 15 grudnia 2026 r. Analiza wyjściowa dotyczy wersji 0.9.0 w rewizji `7210e57d4a73`.

**Serwer działa wyłącznie na komputerach Mac z układem Apple Silicon.** Kompilacja, testy i wydania korzystają z natywnego środowiska Rust dla `aarch64-apple-darwin` ([ADR 0056](docs/decisions/0056-apple-silicon-only.md)). Wyniki prób dla innych systemów dotyczą wcześniejszych wersji forka.

**Etapy 1–11 są zaimplementowane.** [Serwer MCP](crates/teams-mcp/README.md) udostępnia do 51 narzędzi zależnie od lokalnych uprawnień. Domyślnie zapisy wymagają zatwierdzenia przez właściciela. Właściciel zatwierdza każdy rodzaj zapisu w menu macOS. [Próba etapu 7](#próba-integracyjna-etapu-7) objęła czat, kanał, wątek, Aktywność, wyszukiwanie i zapisy we własnych notatkach. [Etap 8](#etap-8-stabilizacja-i-diagnostyka) wyjaśnia ostrzeżenia nasłuchu i podaje czasy po zmianie wyszukiwania. [Etap 9](#etap-9-zapisane-wiadomości-przypięcia-i-obserwowanie-wątków) dodaje obsługę zapisanych wiadomości, przypięć i obserwowania wątków. [Etap 10](#etap-10-przekazywanie-potwierdzenia-odczytu-tłumaczenie-i-pliki) obejmuje przekazywanie wiadomości, potwierdzenia odczytu, tłumaczenie i pliki. [Etap 11](#etap-11-planowanie-wiadomości-i-powiadomienia-kanałów) dodaje harmonogram wysyłki i powiadomienia kanałów.

**[Panel macOS](crates/teams-mcp/README.md#menu-bar)** pokazuje osobno stan serwera i [sesji Teams](docs/decisions/0059-single-session.md). Właściciel może zweryfikować konto i organizację, uruchomić serwer, ustawić port oraz skopiować URL i token Bearer w **Client Setup**.

[Podłączenie klienta](#transport-i-podłączenie-klienta) · [Logowanie Microsoft](#logowanie-i-dane-profilu) · [Katalog narzędzi](#kontrakt-narzędzi-mcp) · [Zgody na zapisy](#zapisy-i-zatwierdzanie-wiadomości) · [Ikona na pasku menu](#gotowość-i-zatwierdzenia-na-pasku-menu) · [Etapy wdrożenia](#kolejność-wdrożenia-i-warunki-odbioru)

[Instrukcja wydawania wersji](RELEASE-PLAN.md) opisuje lokalne testy na Apple Silicon, budowanie DMG i publikację w GitHub Releases jednym poleceniem. Etap 12 pozostaje wstrzymany. Odsyłacze do usuniętych modułów aplikacji prowadzą do rewizji źródłowej Rusty Teams.

## Jak działa obecna wersja

**[Wątki T3 Code](README.md#t3-code) łączą się z jednym serwerem przez lokalny Streamable HTTP.** [Niezależne sesje MCP](ISSUE-19.md) współdzielą uprawnienia, kolejkę zatwierdzeń i jedną kartę Teams Web. Gdy jeden klient czeka na zdarzenie lub decyzję właściciela, drugi może czytać wiadomości. Operacje na karcie mogą wykonywać się kolejno.

```text
Klienci MCP  ←→  lokalny Streamable HTTP   ←→  teams-mcp
                                                      ↕
                                        wydzielona sesja Teams Web
                                                      ↕ HTTPS
                                        Microsoft Graph i usługi Teams
```

Pierwsze wydanie obejmuje konta służbowe i szkolne, czaty 1:1, grupowe i czaty spotkań, kanały, posty z odpowiedziami oraz zakładkę Aktywność. Użytkownik może wyszukiwać, wysyłać i cytować wiadomości oraz edytować i usuwać własne wpisy. Jedynym oknem potrzebnym użytkownikowi jest logowanie Microsoft. Nie budujemy widoku rozmów.

**Pierwszy odczyt działa bez lokalnej bazy wiadomości.** Użytkownik loguje się na stronie Teams Web bez rejestracji własnej aplikacji w Microsoft Entra. Żądania do usług Microsoftu wykonuje karta przeglądarki. Możliwość wznowienia sesji i zakres dostępnych operacji zależą od polityk organizacji.

Wersja desktopowa pobierała historię z lokalnej pamięci podręcznej, a do wysyłki wymagała obserwatora GPUI. Samodzielny serwer MCP czyta dane na żądanie, obsługuje Aktywność, czasowy nasłuch i [zatwierdzane zapisy w Tokio](docs/decisions/0048-mcp-reviewed-writes.md). Decyzje opisują [ADR 0082 o HTTP](docs/decisions/0082-http-only.md), [ADR 0044 o sesji Teams Web](docs/decisions/0044-mcp-browser-session.md), [ADR 0045 o sterowaniu przeglądarką](docs/decisions/0045-isolated-browser-control.md) i [ADR 0049 o dystrybucji](docs/decisions/0049-server-workspace-and-packaging.md).

## Jak będzie wyglądać praca

1. Właściciel wybiera przeglądarkę i **Sign In…** w menu macOS. Po weryfikacji konta i organizacji może włączyć odczyt własnych notatek w **Permissions → Teams chats → Read → Selected**. Wszystkie uprawnienia są domyślnie wyłączone.
2. Właściciel wybiera **Start Server** i podaje klientom URL oraz nagłówek autoryzacji. Uzgodnienie protokołu, lista narzędzi i odczyt stanu działają lokalnie.
3. Po włączeniu **Activity** w menu na pytanie „Gdzie ktoś dziś czeka na moją odpowiedź?” agent sprawdza wzmianki i odpowiedzi przez `list_notifications`, a nieprzeczytane czaty przez `list_chats`. Dla kanału pobiera post i odpowiedzi przez `get_thread`, dla czatu kontekst przez `get_message`. Może podać odnośniki do Teams. Odczyt nie zmienia oznaczeń w Teams.
4. Właściciel nadaje oddzielne prawo wysyłki, np. zaznacza własne notatki w **Send → Selected**. Na prośbę „Odpowiedz w tym wątku” agent wywołuje `reply_to_message` z adresem celu i kluczem operacji. Po otrzymaniu `pending_review` czeka na decyzję właściciela w **Write Approvals**. Narzędzie `get_operation` zwraca wynik. Do późniejszej edycji lub usunięcia potrzebne są odrębne uprawnienia oraz aktualna wersja wiadomości.
5. Zamknięcie sesji MCP kończy jej oczekiwania. Propozycja pozostaje w menu do decyzji właściciela lub upływu pierwotnego terminu. Serwer HTTP działa także po odłączeniu ostatniego klienta. Kolejna sesja może odczytać wiadomości nadesłane w czasie przerwy, o ile Microsoft nadal je udostępnia. Potwierdzenie **Remove connection** usuwa lokalną sesję, uprawnienia i dziennik operacji.

## Punkt wyjścia w aplikacji desktopowej

W rewizji wyjściowej repozytorium zawierało 16 pakietów Rust. Z [manifestów](Cargo.toml) i [pliku blokady](Cargo.lock) wynika, że połączenie `browser`, `teams-core` i `mcp` wymaga łącznie siedmiu lokalnych pakietów. Pozostałe cztery to `session`, `graph`, `chatsvc` i `store`. Ten zestaw nie zależy od GPUI, `calling` ani WebRTC. W etapie 1 [moduł reakcji](crates/chatsvc/src/reactions.rs) przestał dołączać plik z aplikacji. Do repozytorium doszedł pakiet `teams-mcp`.

| Obszar | Implementacja w rewizji wyjściowej | Powiązanie z desktopem przed wydzieleniem |
|---|---|---|
| MCP | Aplikacja udostępniała Streamable HTTP, `/mcp`, `/healthz` i lokalny token Bearer. | [Start i konfiguracja](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app-state/src/agent_api/mod.rs) były związane z GPUI. `TeamsSource` udostępniało bezpośrednio `Store`. |
| Logowanie | [Browser](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/browser/src/browser.rs), [Session](crates/session/src/session.rs), kontrola gotowości, nadzór i odnawianie sesji. | [AccountSession](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app/src/account_session.rs) i [BrowserHost](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app/src/linux_browser.rs) sterują logowaniem z aplikacji. [teams-probe](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/cli/src/main.rs) podłącza się do istniejącej sesji i jest narzędziem diagnostycznym. |
| Synchronizacja | [SyncEngine](crates/core/src/engine.rs), [katalog rozmów](crates/core/src/sidebar_sync.rs), [Remote](crates/core/src/remote.rs), [Realtime](crates/chatsvc/src/realtime/mod.rs). | [Backend aplikacji](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app-state/src/backend.rs) uruchamia razem synchronizację, połączenia, obecność i kalendarz. Trzeba wydzielić tylko potrzebne zadania. |
| Treść wiadomości | [Ekstrakcja pól](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app-base/src/agent_api/extras.rs), [skalowanie obrazów](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app-base/src/agent_api/image_scale.rs), [Draft](crates/core/src/draft/mod.rs) i [normalizacja](crates/core/src/stored.rs). | [AppSource](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app-state/src/agent_api/source.rs) łączy te funkcje z silnikiem. [Outgoing](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app-state/src/outgoing.rs) i [serializacja](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app-state/src/stored_outgoing.rs) używają `gpui_kit::Image`. Zastąpić obraz bajtami, typem MIME i wymiarami. |
| Odczyt | [Narzędzia MCP](https://github.com/kijewskimateusz/rusty-teams-mcp/blob/e6df72d26910175e5c54ca8a6ec2fbfe2b1d0a33/crates/mcp/src/tools.rs) znają czaty, kanały, cytaty, obrazki, wzmianki, reakcje, pliki, przekazania, karty i linki. | `read_messages` filtruje SQLite. `search_messages` używa tylko lokalnego indeksu. `recent_messages` odświeża najwyżej 10 rozmów na pierwszej stronie. Brak danych lokalnych może więc wyglądać jak pusta historia. |
| Aktywność | [ActivityFeed](crates/chatsvc/src/activity_feed.rs) czyta `48:notifications`. [Silnik](crates/core/src/activity_sync.rs) zapisuje migawkę w `meta.activity_feed`, aktualizuje flagi i publikuje `ActivityChanged`. | MCP nie wystawia dzwonka. Przenieść [mapowanie kategorii i celów](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app-state/src/activity/server.rs) bez zależności od tłumaczeń i widoku. Tabela [activity](crates/store/src/activity.rs) jest osobnym mechanizmem. |
| Zapisy | [Akcje silnika](crates/core/src/actions.rs) potrafią wysyłać, odpowiadać, edytować, usuwać, przywracać oraz zmieniać reakcje. | `AgentHub` tworzy propozycję i emituje `UiEvent`. Nawet po wyłączeniu zatwierdzania dopiero [obserwator GPUI](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app/src/agent_direct.rs) wywołuje [dostarczenie](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app-state/src/outbox.rs). Obecne `sent` może oznaczać zaledwie przekazanie do kolejki. |
| Zdarzenia | [Most zdarzeń](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app-state/src/agent_api/bridge.rs), [CoreEvent](crates/core/src/events.rs), `wait_for_event`. | Bufor huba mieści 1000 zdarzeń w pamięci. Most wykrywa głównie nowe wiadomości i reakcje na ostatnie własne wpisy. Potrzebne są zmiany treści, usunięcia, Aktywność i jawne wykrywanie luk. |

Pierwotny kontrakt HTTP obejmował 14 narzędzi. Fork zachowuje obsługę czatów spotkań. Zrezygnowano z narzędzi kalendarza, organizowania spotkań, transkrypcji i `schedule_wakeup`. Kontrakt HTTP sprawdzają [testy sesji](crates/teams-mcp/src/browser_session/menu.rs) oraz [testy z profilami](crates/teams-mcp/src/browser_session/on_demand.rs).

## Obecna architektura serwera

| Warstwa | Odpowiedzialność |
|---|---|
| `crates/teams-mcp` | Program i biblioteka obsługują lokalny HTTP, prywatny kanał menu, blokadę profilu, sesję Teams Web, politykę i narzędzia. |
| `teams-core` i `store` | Składanie treści, wybór celu, stronicowanie i indeks FTS5. Oddzielić pamięć podręczną rozmów na czas procesu od trwałych potwierdzeń operacji. |
| `graph`, `chatsvc`, `session`, `browser` | Adaptery usług Microsoftu, zarządzanie przeglądarką i odnawianie sesji. |

[Workspace Cargo](Cargo.toml) zawiera tylko pakiety serwera. Dostęp do ustawień i decyzji właściciela zapewnia [prywatny kanał menu](crates/teams-mcp/src/control.rs).

### Transport i podłączenie klienta

- **Połączenie.** [Serwer](crates/teams-mcp/src/http.rs) nasłuchuje na `127.0.0.1`. Domyślny port to 40615, a dla Nightly 40616. Klient używa `/mcp` i nagłówka `Authorization: Bearer <token>`. Serwer sprawdza Host i podany Origin, wymaga jednego poprawnego nagłówka autoryzacji i ogranicza żądania do 24 MiB. Tylko `GET /healthz` zwraca statyczne `ok` bez tokenu.
- **Migracja.** Klienci HTTP zachowują adres i token. W pozostałych klientach trzeba wyłączyć dawne polecenie i [ustawić URL oraz nagłówek](README.md#streamable-http). Aplikacja zachowuje profil, uprawnienia i dziennik operacji.
- **[Uruchamianie](docs/decisions/0083-server-startup.md).** Domyślnie serwer jest wyłączony, również po aktualizacji bez zapisanej decyzji. Po udanym starcie aplikacja ponawia go przy kolejnym otwarciu po weryfikacji konta i organizacji. **Cancel Start** odwołuje oczekujący start. Błąd wymaga **Retry**. Port można zmienić w **Client Setup** po zatrzymaniu serwera. Zmiana zapisuje się po udanym starcie.
- **Zakończenie.** **Stop Server** rozłącza klientów i wyłącza kolejne uruchomienia, [zachowując sesję Teams](docs/decisions/0085-menu-teams-session.md). Menu może dokończyć logowanie oraz rozpoczętą kontrolę tożsamości w tej samej sesji. Odrzuca dane anulowanego odczytu i usypia bezczynną kartę, gdy jest to bezpieczne. **Quit** zamyka też przeglądarkę i zachowuje wybór na kolejny start. Zamknięcie serwera, zmiana tokenu i utrata weryfikacji unieważniają niewysłane propozycje.

### Co uruchamia komunikację z Microsoftem

| Wyzwalacz | Działanie serwera |
|---|---|
| Uzgodnienie protokołu, `tools/list`, `session_status` | Odczytać lokalną konfigurację. Nie otwierać przeglądarki, nie sprawdzać sesji zdalnie i nie uruchamiać synchronizacji. |
| Uruchomienie aplikacji | Raz spróbować wznowić zapisane logowanie, także przy zamkniętym panelu i wyłączonym automatycznym starcie serwera. |
| Powrót sieci | Po przekroczeniu czasu lub awarii usługi ponowić próbę raz. Poczekać na trwającą weryfikację i pominąć próbę po sukcesie lub kolejnej utracie sieci. Problem lokalnej przeglądarki wymaga interwencji właściciela. |
| **Retry** pod **Microsoft Teams**, **Sign In…** lub pierwsza dozwolona operacja wymagająca sieci | Otworzyć własny profil, potwierdzić konto i organizację. Przy braku sesji narzędzie zwraca `login_required`. Widoczne okno otwiera wyłącznie polecenie właściciela. |
| Odczyt lub wyszukiwanie | Wysłać żądania HTTPS konieczne do rozpoznania celu i pobrania żądanej strony. Jawny tryb wyszukiwania `cache` korzysta wyłącznie z danych bieżącej sesji. Współdzielić trwające odczyty tego samego zakresu. Przy kolejnych wywołaniach wznawiać sesję tylko w razie potrzeby. |
| Zapis | Po sprawdzeniu zakresu i zgody zweryfikować cel, wykonać operację i odczytać jej wynik. Nie wysyłać zaległych operacji przy starcie. |
| `wait_for_event` | Tylko na wyraźne żądanie uruchomić ograniczony czasowo nasłuch zmian. Zwykły odczyt Aktywności działa niezależnie od niego. |
| Bezczynność | Nie odpytywać okresowo katalogu, wiadomości ani Aktywności. Po zakończeniu ostatniego żądania można uśpić kartę zgodnie z zasadami sesji poniżej. |

„Na żądanie” odnosi się do operacji wykonywanych przez serwer. Uruchomiona strona Teams Web może sama wykonywać żądania związane z ładowaniem i utrzymaniem sesji. Nie analizujemy ruchu innej aplikacji i nie gromadzimy kopii ruchu sieciowego.

## Logowanie i dane profilu

### Jak logowała się aplikacja desktopowa Rusty Teams

1. Na macOS i Linuksie [BrowserHost](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app/src/linux_browser.rs) uruchamia zainstalowaną przeglądarkę z własnym profilem zgodnie z [ADR 0003](docs/decisions/0003-sign-in-through-a-browser-session.md). [Okno logowania](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/browser/src/browser.rs) otwiera [Teams Web](crates/session/src/app.rs). Użytkownik loguje się bezpośrednio u Microsoftu lub firmowego dostawcy tożsamości. Przez chwilę może zobaczyć stronę Teams po zalogowaniu. Profil jest oddzielony od codziennego profilu przeglądarki użytkownika.
2. [Sprawdzenie gotowości](crates/browser/src/sign_in_ready.rs) uwzględnia świeżość sesji Teams, zwłaszcza dla usługi czatów IC3, oraz żądanie ponownego logowania. [Kod uruchamiany w karcie](crates/session/assets/fetch.js) korzysta z pamięci MSAL strony i w razie potrzeby próbuje odnowić dostęp do konkretnego zasobu. Rozwiązanie zależy od implementacji Teams Web. Zmiany po stronie Microsoftu mogą wymagać poprawek.
3. Dla kont służbowych [`SessionConfig::for_app()`](crates/session/src/session.rs) domyślnie włącza [NativeHttp](crates/session/src/native.rs). Rust przechowuje krótkotrwałe tokeny dostępu w pamięci i sam wysyła obsługiwane żądania. Istnieje też ścieżka `fetch` wykonywana w karcie, wybierana w aplikacji przez `TEAMS_PAGE_FETCH`. [Odbiór zdarzeń](crates/chatsvc/src/realtime/mod.rs) ma niezależny wybór transportu.

**Serwer loguje się do Teams Web i wykonuje żądania w karcie.** [Konfiguracja sesji](crates/teams-mcp/src/web.rs) ustawia `native_http = false`. Przeglądarka wykonuje ustalone operacje na [dozwolonych adresach](crates/session/src/trusted_url.rs). Narzędzia MCP nie przyjmują skryptów, URL usług, nagłówków autoryzacji ani danych logowania. W kolejnych etapach zachować tę zasadę dla obrazów, załączników, wyszukiwania i zapisów. Ustawić `RealtimeConfig.native = false` dla opcjonalnych zdarzeń. Nie wywoływać `Session::access_token()` ani nie przenosić tokenów z karty do klienta HTTP napisanego w Ruście.

### Co to oznacza dla organizacji klienta

| Warunek w organizacji | Zachowanie forka |
|---|---|
| Użytkownik ma dostęp do Teams Web i organizacja dopuszcza tę integrację, ale nie pozwala rejestrować nowych aplikacji | Użyć sesji Teams Web. Użytkownik nie podaje własnego `client_id`, sekretu aplikacji ani tokenu Graph. Dostęp do czatów, kanałów i Aktywności sprawdzać osobno przy pierwszym użyciu danej funkcji. |
| Organizacja wymaga określonej przeglądarki, zgodnego urządzenia, firmowego SSO lub sesji kontrolowanej przez Defender for Cloud Apps | Sprawdzić dozwolony zestaw przeglądarki, profilu i urządzenia. Zachować przekierowania Microsoftu i obsługę firmowego proxy. Oddzielny profil może nie mieć wymaganej integracji z urządzeniem. Przy odmowie zakończyć daną operację i wskazać ograniczenie. |
| Microsoft wymaga ponownego logowania lub MFA | Wstrzymać dostęp do danych i nowe zapisy, zwrócić `login_required` ze wskazaniem menu macOS. Po logowaniu ponownie sprawdzić konto i organizację. Nie wysyłać automatycznie przerwanej wiadomości. |
| Jedna funkcja jest niedostępna, np. usługa zwraca 403 dla kanału | Zwrócić `access_denied` dla celu lub `capability_unavailable` dla nieobsługiwanej funkcji. Pozostałe dozwolone operacje działają. Nie ponawiać logowania w pętli i nie przełączać transportu po odmowie. |

Samo otwarcie przeglądarki nie przesądza o tym, jak Entra zaklasyfikuje klienta ani czy organizacja pozwala na automatyzację. Microsoft opisuje [warunki dostępu dla aplikacji i przeglądarek](https://learn.microsoft.com/en-us/entra/identity/conditional-access/concept-conditional-access-conditions) oraz [zasady trwałości sesji](https://learn.microsoft.com/en-us/entra/identity/conditional-access/concept-session-lifetime). Pierwszą próbę wykonać w zatwierdzonym środowisku testowym o reprezentatywnych zasadach. Jeśli organizacja wymaga wyłącznie oficjalnych API, osobny wariant z [OAuth Authorization Code i PKCE](https://learn.microsoft.com/en-us/entra/identity-platform/v2-oauth2-auth-code-flow) wymaga własnej rejestracji Entra i uprawnień delegowanych. Takie logowanie również może otworzyć przeglądarkę. Ten wariant pozostaje poza pierwszym wydaniem i nie gwarantuje dostępu do funkcji `chatsvc`.

### Cykl życia sesji

1. **Izolacja.** Przed otwarciem zasobów założyć blokadę sesji. Użyć prywatnego katalogu forka, np. `RustyTeamsMcp`, oddzielnego od [domyślnego katalogu Rusty Teams](crates/store/src/store.rs). Nigdy nie importować sesji z codziennej przeglądarki ani baz desktopu. Kanał sterowania przeglądarką ograniczyć do lokalnego hosta i sprawdzać własność procesu. W razie wątpliwości przerwać połączenie.
2. **Obsługa właściciela.** Menu może utrzymać zweryfikowaną sesję bez aktywnego transportu MCP. Z procesem posiadającym blokadę profilu komunikuje się przez [prywatne gniazdo uniksowe](crates/teams-mcp/src/control.rs). Obie strony sprawdzają, czy procesy należą do tego samego użytkownika macOS. Ten kanał istnieje wyłącznie podczas pracy procesu. Nie obsługuje narzędzi MCP ani odczytu rozmów. Jedna próba logowania naraz. Anulowanie lub przekroczenie limitu czasu nie blokuje protokołu.
3. **Weryfikacja.** Po [sprawdzeniu gotowości karty](crates/browser/src/sign_in_ready.rs) serwer tworzy `Session::with_transport`, potwierdza użytkownika zdalnym [`Graph::me()`](crates/graph/src/client.rs) i ustala jedną macierzystą organizację z [listy organizacji](crates/chatsvc/src/tenants.rs). Przy pierwszym logowaniu przypisuje do profilu parę identyfikatorów użytkownika i organizacji. Sprawdza ją przed pobraniem i po pobraniu każdej strony. Niezgodność oznacza `identity_mismatch`, unieważnienie zgód i blokadę do czasu lokalnego wylogowania.
4. **Wznowienie.** Przy starcie menu, po powrocie sieci lub na żądanie zgodnie z [ADR 0086](docs/decisions/0086-menu-silent-resume.md) spróbować wznowić sesję bez widocznego okna w tym samym profilu. Jeśli profil nie przeszedł jeszcze logowania, od razu zwrócić `login_required`. W danej chwili trwa jedna próba. Po utracie sesji inny dozwolony odczyt może wznowić sesję, a oczekujący zapis bez zarejestrowanej operacji otrzymuje `write_not_started`. Odnawiać dostęp do właściwej usługi w trakcie operacji, bez pętli podtrzymującej logowanie. Przy braku sesji podać instrukcję logowania. Nie pytać w MCP o hasło, kod MFA, cookie ani token.
5. **Bezczynność.** Przy braku odczytu, zapisu lub nasłuchu użyć [usypiania karty](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/app/src/linux_park.rs) tam, gdzie jest bezpieczne. Uwzględnić wyjątki dla proxy, organizacji gościnnych i Firefoksa z [ADR 0042](docs/decisions/0042-macos-parks-the-idle-teams-tab.md). Proces przeglądarki może pozostać w tle do zamknięcia aplikacji. Nie zamykać go podczas trwającego zapisu.
6. **Wylogowanie.** Po potwierdzeniu przez właściciela odciąć dostęp, odwołać zgody, zamknąć strumienie, zatrzymać własną przeglądarkę i usunąć dane lokalnej sesji. Przy błędzie zachować znacznik niedokończonego wylogowania według [ADR 0029](docs/decisions/0029-sign-out-removes-the-account-on-restart.md). Wylogowanie lokalne nie gwarantuje wylogowania z innych aplikacji Microsoft.

### Gdy sesja wygasa po zamknięciu przeglądarki

Rusty Teams [ustawia 90 dni ważności](crates/session/src/msal_key.rs) dla sesyjnego pliku cookie zawierającego klucz pamięci podręcznej MSAL. Robi to również przy [zamykaniu przeglądarki](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/crates/browser/src/browser.rs). Ta wartość dotyczy lokalnego klucza i nie określa czasu dostępu do Microsoftu. **W forku pozostawić decyzję o trwałości sesji przeglądarce i Microsoftowi.** Wyłączyć modyfikację trwałości cookie zarówno w zadaniu okresowym, jak i przy zamykaniu przeglądarki. Uwzględnić [domyślne zachowanie MSAL.js](https://learn.microsoft.com/en-us/entra/msal/javascript/browser/caching) i wybór użytkownika podczas logowania.

Jeśli wymagane jest logowanie przy każdym uruchomieniu, użytkownik wybiera **Sign In…** w menu przed połączeniem klientów. Zamknięcie okna w trakcie MFA pozostawia bieżącą sesję w stanie `login_required`. Po udanym logowaniu aplikacja utrzymuje tę samą instancję przeglądarki. [Osobny transport Chromium](crates/browser/src/isolated.rs) minimalizuje okno bez restartu. W miarę możliwości usypia kartę pomiędzy wywołaniami. Pomija usypianie przy wykryciu proxy MCAS. Zasady trwałości sesji pozostają po stronie Microsoftu i przeglądarki.

Domyślną przeglądarką jest Chrome. Właściciel może wybrać Chromium, Edge lub Brave przy tworzeniu profilu. Serwer [szuka wybranej aplikacji](crates/browser/src/discovery.rs) najpierw w `/Applications`, potem w `~/Applications`. Profil zachowuje ten wybór.

### Dane lokalne

- **Na czas procesu.** Zastosować [`Store::open_in_memory()`](crates/store/src/store.rs) dla wiadomości, wątków, Aktywności, indeksu FTS5 i bufora zmian. Ograniczyć rozmiar, usuwać starsze strony i oznaczać powstałe luki. Nie zapisywać obrazów ani treści propozycji na dysku. Sprawdzić również pliki tymczasowe SQLite i lokalne mechanizmy przechowywania w adapterach.
- **Między uruchomieniami.** Zachować prywatny profil przeglądarki, powiązanie konta z organizacją, lokalne ustawienia dostępu i ograniczony dziennik operacji zapisu. Profil może zawierać dane sesji oraz własną pamięć podręczną Teams Web. Chronić cały katalog uprawnieniami systemowymi. Nie kopiować go do klienta MCP ani do pakietu diagnostycznego.
- **Po restarcie.** Historia jest ponownie dostępna z usług Microsoftu w granicach retencji i uprawnień. Indeks lokalny jest początkowo pusty. Brak trafień nie rozstrzyga, czy wiadomość istnieje w Teams. Opcjonalną trwałą pamięć historii rozpatrzyć osobno, jeśli będzie potrzebna.

## Źródła danych i zgodność z Teams

Zgodnie z [GUARDRAILS](GUARDRAILS.md) preferować Graph tam, gdzie daje równoważny wynik. Zachować sprawdzone formaty zapisu Teams oraz [rejestr wewnętrznych endpointów](docs/research/internal-endpoints.md). Nazwa `SyncEngine<Graph>` bywa myląca. [Implementacja Remote dla Graph](crates/core/src/remote.rs) sama wybiera kilka usług.

| Funkcja | Ścieżka w pierwszym wydaniu | Co sprawdzić przy zmianie adaptera |
|---|---|---|
| Czaty | [NativeChats](crates/core/src/native/source.rs) i [wysyłka przez chatsvc](crates/core/src/chat_send.rs) | Graph dokumentuje [odczyt czatu](https://learn.microsoft.com/en-us/graph/api/chat-list-messages?view=graph-rest-1.0) oraz [wysyłkę](https://learn.microsoft.com/en-us/graph/api/chat-post-messages?view=graph-rest-1.0). Sprawdzić również notatki własne, zdarzenia spotkań, cytaty i treści złożone. |
| Kanały | Graph pobiera zespoły, kanały, [posty](https://learn.microsoft.com/en-us/graph/api/channel-list-messages?view=graph-rest-1.0) i [odpowiedzi](https://learn.microsoft.com/en-us/graph/api/chatmessage-list-replies?view=graph-rest-1.0). [Zapisy](crates/graph/src/writes.rs) obsługują nowy post i [odpowiedź w wątku](https://learn.microsoft.com/en-us/graph/api/chatmessage-post-replies?view=graph-rest-1.0). | Dla cytatu konkretnej odpowiedzi zachować obecną ścieżkę Teams. Graph dokumentuje [replyWithQuote w v1.0 dla czatu](https://learn.microsoft.com/en-us/graph/api/chatmessage-replywithquote?view=graph-rest-1.0). Wzmianka o samej wersji beta w rejestrze wymaga aktualizacji i porównania formatu. |
| Edycja, usunięcie, cofnięcie | Zachować wybór usługi w `Remote`. Obecnie zwykle trafia do [Messages](crates/chatsvc/src/messages.rs). | Graph udostępnia [edycję](https://learn.microsoft.com/en-us/graph/api/chatmessage-update?view=graph-rest-1.0), [softDelete](https://learn.microsoft.com/en-us/graph/api/chatmessage-softdelete?view=graph-rest-1.0) i [undoSoftDelete](https://learn.microsoft.com/en-us/graph/api/chatmessage-undosoftdelete?view=graph-rest-1.0). Sprawdzić politykę organizacji i zachowanie cytatów, wzmianek, plików i tematu. |
| Dzwonek Aktywność | Migawka `48:notifications` z `chatsvc`. | Microsoft wymienia [TeamsActivity.Read](https://learn.microsoft.com/en-us/graph/permissions-reference#teamsactivityread). W dokumentacji [powiadomień Aktywności](https://learn.microsoft.com/en-us/graph/teams-send-activityfeednotifications) i [zmian wiadomości](https://learn.microsoft.com/en-us/graph/teams-changenotifications-chatmessage) nie znalazłem publicznej metody odczytu równoważnej skrzynki z jej stanem przeczytania. Przy awarii oznaczyć tę funkcję jako niedostępną lub dane jako nieaktualne. |
| Wyszukiwanie | [FTS5](crates/store/src/search.rs) oraz [server_query](crates/core/src/server_search.rs) z [Substrate](crates/chatsvc/src/substrate_search/mod.rs). | Porównać [Microsoft Search dla Teams](https://learn.microsoft.com/en-us/graph/search-concept-chat-messages) na tych samych scenariuszach. Sprawdzić kompletność identyfikatorów wątku, filtrowanie i dostęp organizacji. |

Przy błędzie uprawnień nie próbować obchodzić decyzji innym API. Przy nieznanym wyniku zapisu nie wysyłać automatycznie drugiego żądania przez inny adapter.

## Kontrakt narzędzi MCP

### Narzędzia po etapie 11

Katalog zawiera 51 narzędzi, w tym dziewięć znanych z serwera desktopowego. Przy starcie lista wynika z lokalnych uprawnień profilu. Po połączeniu uwzględnić też dostępność usług dla zalogowanego użytkownika. Jeśli klient nie obsługuje zmiany listy, niedostępną operację odrzucić z wyjaśnieniem.

| Narzędzia | Zachowanie istotne dla użytkownika |
|---|---|
| `session_status`, `get_me` | `session_status` podaje lokalny stan, czas ostatniej weryfikacji i znane ograniczenia. Rozróżnia `unverified`, `login_required`, `authenticating`, `ready`, `degraded`, `offline`, `identity_unverified` i `identity_mismatch`. Pole `session_lost` w błędzie narzędzia dotyczy konkretnego wywołania. `get_me` sprawdza bieżące konto i organizację w usługach Microsoftu. Bez sekretów. |
| `list_chats`, `list_teams`, `list_channels`, `get_conversation` | Filtry po typie, nazwie, zespole i nieprzeczytanych. Identyfikatory, członkowie, czas aktywności, stan wyciszenia i dostępne operacje. Zespół widoczny, gdy co najmniej jeden jego kanał jest dozwolony. |
| `search_people`, `create_chat` | Znalezienie osoby i rozpoczęcie rozmowy 1:1 lub grupowej. Tworzenie wymaga osobnego uprawnienia i jednoznacznych identyfikatorów osób. Wykorzystać istniejący czat 1:1. Przy zbieżnych nazwach zwrócić kandydatów. |
| `read_messages`, `get_message` | Historia czatu lub kanału i pojedyncza wiadomość wraz z opcjonalnym kontekstem przed i po. Zwracać nadawcę, czas, wersję, tekst, temat, cytat, wzmianki, reakcje, szczegóły załączników i link. Zachować `thread_root_id` oraz starszy parametr `before_message_id` dla jednoznacznych celów. |
| `list_threads`, `get_thread` | Posty kanału według ostatniej aktywności całego wątku. Dla wybranego wątku zwrócić osobno `root` i stronicowane `replies`. Nie zastępować pełnego wątku ostatnimi trzema odpowiedziami z widoku. |
| `recent_messages`, `search_messages` | Wiadomości od wskazanego czasu, tylko nieprzeczytane, od osoby, z wybranej rozmowy, ze wzmiankami lub załącznikami. Domyślnie wyszukiwanie zdalne (`server`). W trybie `cache` przeszukiwać tylko pobrane strony z bieżącej sesji i oznaczyć ograniczony zakres. `hybrid` łączy oba źródła. Rozróżnić brak trafień od błędu wyszukiwania zdalnego. |
| `list_saved`, `save_message`, `unsave_message` | Prywatna lista zapisanych wiadomości. Właściciel osobno włącza jej odczyt i prawo do zapisywania w danej rozmowie. |
| `list_pins`, `pin_message`, `unpin_message` | Wspólne przypięcia w czacie i przypięte posty główne w kanale. Usunięcie przypięcia zachowuje wiadomość. |
| `list_scheduled`, `schedule_message`, `update_scheduled`, `cancel_scheduled` | Odczyt zaplanowanych wiadomości w jednej rozmowie, utworzenie, zmiana treści lub czasu i anulowanie. Wysyłkę realizuje usługa Teams. |
| `get_channel_notifications`, `set_channel_notifications` | Odczyt i zmiana powiadomień użytkownika o postach i odpowiedziach w kanale. |
| `follow_thread`, `unfollow_thread` | Zmiana preferencji użytkownika w jednym wątku kanału. Opcja `include_follow_state` przy odczycie wątku zwraca bieżące ustawienie. |
| `list_notifications`, `get_notification` | Wpisy z zakładki Aktywność Teams. Filtry `unread_only`, `since`, `kinds`, `conversation_id`. Kategorie obejmują wzmianki, odpowiedzi, reakcje, obserwowane posty i pozostałe dozwolone aktywności. |
| `get_read_receipts`, `translate_message` | Sprawdzenie potwierdzeń własnej wiadomości na czacie i tłumaczenie jednej wiadomości czatu lub kanału przez usługę Teams. Obie operacje pozostawiają stan odczytu bez zmian. |
| `forward_messages` | Przekazanie od jednej do pięciu wiadomości z dozwolonego źródła do jednej rozmowy objętej zgodą `forward`. |
| `upload_file`, `download_file` | Osobne zgody w danej rozmowie. Jeden plik do 512 KiB, z sumą SHA-256. Pobranie wymaga identyfikatora załącznika z konkretnej wersji wiadomości. |
| `get_image`, `get_message_link` | Obraz po identyfikatorze z konkretnej wiadomości, w ograniczonej rozdzielczości. Link do właściwego czatu, wpisu lub odpowiedzi. |
| `write_message`, `post_to_channel`, `reply_to_message` | Nowa wiadomość czatu, post z opcjonalnym tematem, odpowiedź na wybraną wiadomość. Markdown, jawne wzmianki i do czterech obrazów. Obsłużyć dotychczasowe argumenty `write_message` w tym samym module walidacji i wysyłki. Dla zapisu do kanału wymagać jednoznacznego wskazania postu lub odpowiedzi. |
| `edit_message`, `delete_message`, `restore_message` | Korekta własnego wpisu, miękkie usunięcie oraz cofnięcie usunięcia, gdy Teams na to pozwala. Edycja tematu tylko przy poście głównym. |
| `add_reaction`, `remove_reaction` | Ustawienie lub zdjęcie własnej reakcji. Ponowienie tego samego żądania nie powinno przełączać stanu. |
| `mark_notification_read`, `mark_read`, `mark_unread` | Trzy jawne operacje. Pierwsza zmienia jeden wpis Aktywności. Pozostałe obsługują stan rozmowy w granicach wspieranych przez Teams, w tym oznaczenie czatu jako nieprzeczytanego od konkretnej wiadomości. |
| `acknowledge_feedback` | Agent potwierdza odbiór prywatnego komentarza do decyzji. Właściciel widzi status ostatniej uwagi w Write Approvals. |
| `wait_for_event`, `get_operation` | Pierwsze oczekuje na zdarzenia przez określony czas, z opcjonalnym kursorem. Drugie sprawdza stan konkretnego zapisu i w razie potrzeby uzgadnia go z Teams bez ponowienia wysyłki. |

Wyniki list zawierają `items`, `next_cursor`, `as_of`, `source`, `partial` i opcjonalne `warnings`. Dla dotychczasowych narzędzi zachować nazwy kolekcji takie jak `messages` i `hits` zamiast powielać treść. Dla nowych narzędzi użyć schematów wejścia i wyjścia oraz `structuredContent`, z odpowiednikiem tekstowym dla starszych klientów. Zwracać czasy RFC 3339 i identyfikatory jako ciągi znaków. Ograniczyć rozmiar strony i liczbę bajtów. Skrócenie treści zgłaszać jawnie i umożliwiać dociągnięcie reszty.

### Przykład przejścia od dzwonka do odpowiedzi

Poniższe dane są syntetyczne. Wybrany wpis z `list_notifications` dotyczy odpowiedzi w wątku.

```json
{
  "notification_id": "notice-7",
  "kind": "mention",
  "read": false,
  "counts_for_bell": true,
  "target": {
    "conversation_id": "channel-demo",
    "thread_root_id": "post-4",
    "message_id": "reply-8"
  }
}
```

Agent wywołuje `get_thread` dla `channel-demo` i `post-4`. Jeśli użytkownik chce odpowiedzieć konkretnie na `reply-8`, wywołanie `reply_to_message` otrzymuje poniższy zestaw argumentów.

```json
{
  "target": {
    "conversation_id": "channel-demo",
    "thread_root_id": "post-4",
    "message_id": "reply-8"
  },
  "text": "Sprawdzę to do jutra.",
  "idempotency_key": "demo-reply-001"
}
```

Wiadomość trafia do wątku `post-4` z cytatem `reply-8`. Po potwierdzeniu przez Teams wynik zawiera `operation_id`, `state` równe `succeeded`, nowy `message_id`, ten sam `thread_root_id` i wersję do ewentualnej edycji. Oznaczenie powiadomienia jako przeczytanego używa `notice-7`. W czacie prywatnym pomija się `thread_root_id`, a odpowiedź jest cytatem w tej samej rozmowie.

### Kolejne rozszerzenia

| Priorytet | Narzędzia i warunki |
|---|---|
| 1 | Poza pilotażem pozostaje obsługa organizacji gościnnych według [ADR 0017](docs/decisions/0017-guest-orgs-switch-by-restart.md). Teams Free wymaga niezależnego zestawu testów i [innego adaptera](docs/decisions/0031-teams-free-path.md). |

## Jak zapewnić kompletność odczytu

### Katalog i historia

[Odczyty katalogu](crates/teams-mcp/src/requests/catalog.rs) i [historii](crates/teams-mcp/src/requests/history.rs) korzystają bezpośrednio z adapterów Teams Web. Używają tych samych usług co [synchronizacja aplikacji](crates/core/src/sidebar_sync.rs) i [okno wiadomości](crates/core/src/message_window.rs). Omijają inicjalizację paska bocznego, pętle odświeżania i bazę aplikacji. Uzasadnienie zawiera [ADR 0046](docs/decisions/0046-mcp-history.md).

- **Permissions** rozdziela odczyt czatów i kanałów. **All** obejmuje też przyszłe rozmowy w danej kategorii. Otwarcie **Selected** zachowuje zakres do pierwszego zaznaczenia. Usunięcie ostatniej pozycji wyłącza dostęp.
- `list_chats` sprawdza do pięciu stron katalogu na wywołanie. Kursor pozwala iść dalej również wtedy, gdy uprawnienia albo filtry wykluczyły całą stronę. `list_teams` i `list_channels` sprawdzają członkostwo i lokalnie dozwolone kanały. `get_conversation` pobiera członków dopiero z `include_members`.
- `read_messages` dla czatu pobiera wyłącznie żądaną historię przez `ChatListing`. Działają starsze strony i granica `before_message_id`. `get_message` korzysta z odczytu punktowego, a na życzenie pobiera do 20 wiadomości po każdej stronie. Dla kanału sprawdza do pięciu stron kontekstu i zwraca `context_gap`, gdy widzi lukę.
- `recent_messages` sprawdza do sześciu stron rozmów w partii, sortuje wiadomości w obrębie partii i zwraca zakres sprawdzenia w `coverage`. Domyślna granica czasu to ostatnie 24 godziny. `search_messages` ma tryby `server`, `cache` i `hybrid`. [Wyszukiwarka](crates/teams-mcp/src/requests/search.rs) filtruje trafienia lokalnie przed ich zwróceniem. Błąd zdalny pozostaje błędem. Lokalny indeks działa wyłącznie w zweryfikowanej sesji i obejmuje pobrane dane. Po odmowie dostępu lub utracie sesji serwer blokuje odczyt lokalny.

### Wątki

[Lista postów Graph](https://learn.microsoft.com/en-us/graph/api/channel-list-messages?view=graph-rest-1.0) z rozwinięciem odpowiedzi może obciąć wątek po 200 odpowiedziach. `list_threads` pokazuje posty według ostatniej aktywności, z liczbą odpowiedzi w podglądzie. `get_thread` pobiera post i [osobną stronę odpowiedzi](crates/graph/src/client.rs), także bez wcześniejszego otwierania kanału. Po ostatniej stronie bez luki ustawia `replies_loaded`. Usunięty post zwraca `root: null` i ostrzeżenie. Do pobrania konkretnej odpowiedzi i jej linku należy przekazać `thread_root_id`.

### Klucz wiadomości

[Microsoft opisuje zakres unikalności ID](https://learn.microsoft.com/en-us/graph/api/resources/chatmessage?view=graph-rest-1.0#properties) w obrębie odpowiedzi na konkretny post. [Migracja 39](crates/store/src/migrations/0039_reply_scope.sql) wprowadza klucz `(conversation_id, reply_scope, message_id)` w tabelach `messages` i `search_keys`. Dla czatu i postu zakres jest pusty. Dla odpowiedzi jest równy ID postu. Migracja odtwarza zakres starych kluczy wyszukiwania z tabeli wiadomości oraz przebudowuje indeks FTS5. Serwer odrzuca niejednoznaczne odczyty bez identyfikatora postu.

### Stronicowanie

- Zapytania w [SQLite](crates/store/src/messages.rs) używają czasu, ID, zakresu odpowiedzi i, w listach zbiorczych, ID rozmowy. Usunięte rekordy odfiltrowywane są przed limitem. Serwer MCP korzysta ze zweryfikowanych kontynuacji usług, zachowuje nadmiarowe rekordy i rozróżnia ten sam ID pod różnymi postami.
- [Kursory](crates/teams-mcp/src/requests/paging.rs) są losowe i lokalne dla bieżącego procesu, sesji oraz uprawnień. Zachowują narzędzie, filtry i kierunek. Klient przekazuje `next_cursor` jako `cursor`. Po `cursor_expired` powtarza pierwsze wywołanie bez kursora. Linki kontynuacji Microsoftu pozostają w procesie.
- Strona zawiera do 50 elementów, z budżetem 1 MiB. Przy dłuższym tekście `get_message` przyjmuje `text_offset` z poprzedniego `next_text_offset`. W pamięci pozostaje do 48 kursorów przez 15 minut, z szacowanym limitem 16 MiB. Indeks jest zerowany przy przekroczeniu 2048 indeksowanych rekordów lub szacowanego limitu 24 MiB. Wyszukiwanie lokalne zawsze podaje `session_pages_only`. `partial` i `warnings` sygnalizują dalsze strony lub ograniczenia wyniku.

### Weryfikacja etapu 3

[Scenariusze syntetyczne](crates/teams-mcp/src/browser_session/history.rs) obejmują czat na pozycji 201, wiadomości z identycznym czasem, różne odpowiedzi o równym ID, otwarcie nowego wątku po restarcie i 207 odpowiedzi na pięciu stronach. Sprawdzają też usunięcie postu i pojedynczej wiadomości, niepełną stronę, zmianę uprawnień i wyszukiwanie. [Testy magazynu](crates/store/tests/store.rs) weryfikują przeniesienie danych z wersji 38 oraz rozdzielenie wyników FTS. [Testy HTTP](crates/teams-mcp/src/browser_session/on_demand.rs) sprawdzają listę narzędzi i walidację żądań.

W [pierwszych próbach](#próby-rozstrzygające-o-wykonalności-w-etapie-2) historia własnych notatek była pusta. [Próba z dwoma wpisami](#próba-integracyjna-w-teams-web) potwierdziła również pobranie pojedynczej wiadomości, przejście do starszej strony i wyszukiwanie lokalne. [W etapie 7](#próba-integracyjna-etapu-7) sprawdzono również kanały i wyszukiwanie zdalne w Teams Web.

## Aktywność, wyszukiwanie i zdarzenia na żywo

Agent może połączyć trzy źródła w jednym podsumowaniu. Powiadomienie i wiadomość, której dotyczy, należy powiązać przez adres celu, żeby nie policzyć dwukrotnie tej samej odpowiedzi.

| Pytanie | Dane i reguły |
|---|---|
| Co mam pod dzwonkiem? | [Odczyt Aktywności](crates/teams-mcp/src/requests/activity.rs) pobiera progi przeczytania i wyświetlenia oraz strony `48:notifications`. `notification_id` pochodzi z `ActivityItem.message_id`. Adres `target` wskazuje rozmowę, post i konkretną odpowiedź. |
| Co jest nieprzeczytane? | Flaga wpisu i zakładka „oznacz wszystko jako przeczytane” wyznaczają `read`. Na `counts_for_bell` wpływa również granica wyświetlenia. `bell_count` sumuje wyłącznie dozwolone wpisy z bieżącej strony po filtrach. Stan czatów i kanałów sprawdza się osobno. |
| Co zmienia się podczas nasłuchu? | `wait_for_event` zwraca jedno zdarzenie lub informację o upływie limitu. Zdarzenie zawiera identyfikatory, wersję, czas odbioru i nazwę narzędzia do odświeżenia. Treść pobiera się na żądanie. Wyniki zapisów dojdą wraz z obsługą operacji. |

**Właściciel osobno włącza Aktywność.** Opcja **Activity** ogranicza wyniki do dozwolonych czatów i kanałów. Opcja **Include general alerts** dopuszcza dodatkowo rozpoznane alerty aplikacji, zespołów i połączeń bez powiązania z rozmową. Wyłączenie **Activity** cofa dostęp do obu grup. Nowe i dotychczasowe profile domyślnie mają je wyłączone. Microsoft może dostarczyć całą stronę dzwonka. Serwer odrzuca niedozwolone wpisy przed udostępnieniem danych klientowi.

`list_notifications` przyjmuje `unread_only`, `kinds`, `since`, `conversation_id` oraz parametry stronicowania. Jedno wywołanie sprawdza do trzech stron usługi po 200 pozycji. Klient otrzymuje domyślnie 25 wpisów, maksymalnie 50. Warto sprawdzać `next_cursor` także przy pustym wyniku. `get_notification` pobiera jeden wpis po jego identyfikatorze. Jeśli w `target` jest `message_id`, cały obiekt można przekazać do `get_message`. Dla odpowiedzi w kanale `thread_root_id` wskazuje właściwy post.

Serwer korzysta bezpośrednio z [ActivityFeed](crates/chatsvc/src/activity_feed.rs) i przechowuje stan stronicowania w pamięci. Odpowiedź zawiera `as_of`, `partial` i `warnings`. Osobna ścieżka [refresh_activity](crates/core/src/activity_sync.rs) dla aplikacji desktopowej zwraca czas zakończenia udanego pobrania, błąd lub informację o dołączeniu do trwającej pracy.

Wyszukiwanie hybrydowe łączy wyniki po pełnym kluczu wiadomości. Używać [filtrów Substrate](crates/chatsvc/src/substrate_search/kql.rs) tam, gdzie pasują. `InChat` wyklucza kanały. Weryfikować każdy wynik przed zwróceniem tekstu, licznika i kursora. Nie ujawniać globalnej liczby trafień osobie z ograniczonym dostępem. Jeżeli indeks zdalny nie odzwierciedla jeszcze usunięcia, lokalna informacja o usunięciu blokuje zwrócenie poprzedniej treści.

### Opcjonalny nasłuch

Odczyt historii i dzwonka działa bez nasłuchu, również po przerwie w działaniu procesu. [Obsługa zdarzeń](crates/teams-mcp/src/manager/events.rs) uruchamia się tylko po `wait_for_event`. Parametr `timeout_seconds` przyjmuje od 1 do 120 sekund, domyślnie 30. Filtry `conversation_id` i `kinds` ograniczają wynik. Dostępne typy to `new_message`, `message_updated`, `message_deleted`, `reaction_changed` i `activity`. Gdy brakuje metadanych reakcji, może przyjść ogólna informacja o zmianie wiadomości.

- [Realtime](crates/chatsvc/src/realtime/mod.rs) zakłada tymczasową rejestrację Trouter w karcie Teams Web. Wyłączone są połączenia, wysyłanie obecności i stanu pisania. [Skrypt](crates/chatsvc/assets/trouter.js) przekazuje metadane. Równoległe oczekiwania współdzielą jedno połączenie. Koniec ostatniego oczekiwania, anulowanie, zamknięcie sesji MCP lub cofnięcie dostępu zamyka nasłuch. Niedostępny nasłuch pozostawia zwykłe odczyty do dyspozycji klienta.
- W pamięci mieści się 256 dozwolonych zmian po usunięciu duplikatów według celu, typu i wersji. Odczyt historii nie tworzy zdarzeń. Zmiany treści, usunięcia, reakcje oraz sygnały utraty zdarzeń unieważniają lokalny indeks i kursory stron. Przerwany w ten sposób odczyt można powtórzyć bez kursora.
- Kursor `next_cursor` wyznacza pozycję w ciągłym okresie obserwacji. Gdy ostatnie oczekiwanie już się zakończyło, ponowne użycie kursora zgłasza lukę. Dotyczy to także restartu, rozłączenia, `MessageLoss` i przepełnienia bufora. Serwer czeka dalej na nową zmianę lub upływ limitu. W wyniku zwraca `resync_required: true` i listę `refresh`. Odczyt wskazanych danych przywraca aktualny stan, lecz nie gwarantuje odtworzenia całej sekwencji zmian.

### Weryfikacja etapu 4

[Testy dzwonka](crates/teams-mcp/src/browser_session/activity.rs) sprawdzają adres odpowiedzi, niezależne granice odczytu i wyświetlenia, filtry, kontynuacje i blokowanie danych spoza zakresu. [Testy nasłuchu](crates/teams-mcp/src/browser_session/events.rs) obejmują równoległe żądania, odczyt podczas oczekiwania, luki, zmianę konta, anulowanie przez MCP i zamknięcie wejścia. [Test skryptu](crates/chatsvc/tests/trouter_observer.mjs) używa symulowanego gniazda i rejestratora. Osobny przypadek sprawdza sygnał utraty zdarzeń przy pierwszym oczekiwaniu bez kursora, zarówno przy upływie limitu, jak i po nadejściu nowego wpisu. Zobacz [wyniki próby w Chrome](#próba-integracyjna-w-teams-web) oraz [ADR 0047](docs/decisions/0047-mcp-activity-and-events.md).

## Zapisy i zatwierdzanie wiadomości

[Zasady z #38](ISSUE-38.md) i [ADR 0094](docs/decisions/0094-write-deadlines.md) obowiązują dla wszystkich zapisów. Właściciel ma pięć minut od utworzenia operacji na podjęcie decyzji. Serwer ma 30 sekund od zatwierdzenia na rozpoczęcie zapisu, wliczając oczekiwanie na sesję oraz ponowną weryfikację. Dla zapisu automatycznego ten czas biegnie od utworzenia operacji. Po rozpoczęciu serwer może dokończyć dozwolone kroki.

W przypadku zaplanowanej wiadomości wcześniejszy z dotychczasowego i proponowanego terminu wysyłki ogranicza czas na decyzję i rozpoczęcie zapisu. Zmiana i anulowanie wymagają potwierdzenia adresu i wersji szkicu przy pierwszym odczycie. Gdy termin minie podczas przygotowywania poprawnego żądania, serwer zwraca `expired` z identyfikatorem operacji i pomija zatwierdzanie. Pole `error` rozróżnia brak decyzji w terminie (`review_expired`), spóźniony start (`dispatch_expired`) i upływ terminu szkicu (`schedule_expired`).

### Obsługa w serwerze MCP

[Permissions](crates/teams-mcp/README.md#menu-permissions) działa po weryfikacji w stanie `ready` lub `degraded`. Zmiany dotyczą od razu wszystkich klientów. Wysyłka wymaga odczytu w tym samym miejscu. Wyłączenie wysyłki zachowuje uprawnienia do poszczególnych czynności. Cofnięcie odczytu usuwa zależne zgody. [Migracja starszych profili](crates/teams-mcp/README.md#upgrading-permissions) zachowuje dokładne zakresy i przywraca zatwierdzanie w profilach sprzed wprowadzenia globalnego wyjątku.

- [Polityka profilu](crates/teams-mcp/src/policy.rs) rozdziela `send`, `react`, `edit`, `delete`, `restore`, `read-state`, `notification`, `save`, `pin`, `follow`, `upload`, `download`, `forward`, `scheduled-read`, `schedule` i `channel-notifications`. Wszystkie dotyczą określonej rozmowy z prawem odczytu. Ogólne wpisy Aktywności wymagają odrębnej zgody. Uprawnienia do katalogu (`people`) i tworzenia czatów (`create-chat`) dotyczą konta. Utworzenie rozmowy nie rozszerza listy dozwolonych czatów.
- [Reguły zapisu](crates/teams-mcp/README.md#can-i-send-a-message) w `write_policies` wskazują, czy dana czynność jest niedostępna w tym rodzaju rozmowy (`unsupported`), zablokowana przez uprawnienia (`blocked`), wymaga zatwierdzenia (`approval_required`) lub może się odbyć bez pytania (`direct`).
- [Write Approvals](crates/teams-mcp/README.md#review-a-write) pokazuje propozycje wszystkich klientów w kolejności zgłoszenia. Przy wejściu rozwija najstarszą. Wybór kolejnego wiersza zwija poprzedni podgląd i rozwija wybrany w jego miejscu. Po potwierdzeniu decyzji przez serwer pozostałe wiersze są zwinięte. Właściciel może od razu wybrać dowolny z nich. Menu i pole `review_before` wskazują ten sam termin decyzji.
- Przy zatwierdzeniu lub odrzuceniu propozycji właściciel może dodać [prywatny komentarz](ISSUE-39.md) do 500 znaków. Agent odbiera go przez `get_operation` z kluczem `feedback_key` wydanym przy zgłoszeniu i potwierdza odbiór kodem `receipt_code`. Serwer usuwa komentarz i potwierdzenie z pamięci po pięciu minutach od decyzji.
- W odpowiedzi na konkretną uwagę przy odrzuceniu wiadomości agent składa nową propozycję z `require_approval: true`, także przy włączonej wysyłce bez akceptacji. Zatwierdzona wiadomość trafia do Teams bez zmian.
- Po otrzymaniu `pending_review` agent raz informuje, jaka operacja czeka na decyzję, i podaje miejsce oraz termin zatwierdzenia. W `get_operation` może czekać na zmianę stanu przez 1–30 sekund na wywołanie. Dalsze kroki zależne od zapisu wymagają `succeeded`.
- Po `wait_timeout` agent ponawia sprawdzenie tego samego ID. Przy sprawdzaniu z `wait_seconds` wszyscy klienci mają wspólnie 60 sekund od rozpoczęcia zapisu albo od odrzucenia lub wygaśnięcia przed rozpoczęciem. Ten sam termin obejmuje pierwsze wywołanie zapisu automatycznego, które po jego upływie zwraca również ID operacji. Po `confirmation_timeout` agent kończy automatyczne sprawdzanie, zgłasza brak potwierdzenia i zachowuje ID do późniejszego odczytu bez `wait_seconds`. Nie ponawia zapisu. Odczyt bez `wait_seconds` i identyczne ponowienie w celu odzyskania utraconego ID mogą czekać na sesję dłużej. Nie odnawiają terminu.
- Włączenie wyjątku pozostawia dotychczasowe propozycje do decyzji. Wyłączenie przywraca zatwierdzanie automatycznych zapisów danej grupy w trakcie przygotowania lub w kolejce, jeśli nie wygasły. Pięć minut na decyzję nadal liczy się od utworzenia operacji. Indywidualne zgody i rozpoczęte zapisy pozostają w mocy.
- Niezależne operacje zachowują swoje terminy. Cofnięcie potrzebnego uprawnienia trwale wygasza zależne operacje przed wysyłką. Ponowienie z tym samym kluczem wskazuje pierwotną operację.
- [Wykonawca](crates/teams-mcp/src/manager/dispatch.rs) przed wysłaniem ponawia weryfikację konta, uprawnień, adresu i wzmianek. Przy zwykłej wysyłce do grupy lub kanału zmiana składu rozmowy sama w sobie nie blokuje wysyłki. Treść odpowiedzi pozostaje bez zmian. Cytat powstaje na podstawie oryginału odczytanego przy wysyłce. [Adapter](crates/teams-mcp/src/requests/changes/send.rs) wykorzystuje Chat Service dla czatów, cytowanych odpowiedzi, reakcji i modyfikacji. Nowy post kanału i odpowiedź na post przechodzą przez Graph. Niedostępny cytat, błędny korzeń i nieobsługiwane połączenie cytatu w kanale z obrazem blokują wysyłkę.
- [Dziennik operacji](crates/teams-mcp/src/manager/journal.rs) utrwala na 7 dni skróty klucza i parametrów, adres, identyfikatory, stan oraz terminy. Kolejka w pamięci przechowuje do 16 propozycji i łącznie 48 MiB. Wylogowanie usuwa dziennik. Po awarii niewysłane propozycje wygasają. Przerwany zapis ma stan `unknown`. Tylko jednoznaczne dopasowanie własnego `clientmessageid` w ostatnich 50 wiadomościach Chat Service pozwala automatycznie rozpoznać utraconą odpowiedź. Brak wyniku pozostawia `unknown`.
- Po potwierdzonej zmianie serwer unieważnia indeks lokalny i kursory. Jeżeli odczyt wpisu nie powiódł się lub dane są jeszcze nieaktualne, zwraca `succeeded` z `cache_pending: true`. Ponowne `get_operation` może wtedy odświeżyć wersję. Edycja prostego wpisu zachowuje temat i wzmianki użytkowników nadal obecne w tekście. Jawne `mentions: []` usuwa wzmianki. Wpisy z nierozpoznawalną treścią złożoną, obrazami, załącznikami lub cytatami są chronione przed utratą danych przez odmowę edycji.

### Wyjątki od zatwierdzania

W rozwijanej sekcji **Permissions → Review exceptions** właściciel
wybiera wyjątki dla [18 grup czynności](docs/decisions/0095-review-exceptions.md#action-groups).
Każda zmiana działa od razu dla wszystkich klientów profilu. Wyjątek
można ustawić przed nadaniem dostępu. Przy nadawaniu dostępu menu ostrzega,
które czynności będą wykonywane bez pytania. **Require approval for all**
usuwa wszystkie wyjątki, również nieaktywne.

[Migracja](docs/decisions/0096-review-exception-migration.md) zachowuje
uprawnienia i zamienia włączony globalny wyjątek na listę tych 18 grup.
Nowe grupy wymagają zatwierdzania. Nowa czynność w wybranej grupie
dziedziczy jej regułę bez dodatkowego komunikatu.

W odpowiedziach MCP [`write_policies`](docs/decisions/0097-write-policies.md)
zastępuje `sending_policy` i `session_status.skip_review`. Na listach rozmów
klient odróżnia nową wiadomość na czacie (`new_chat_message`), nowy post
na kanale (`new_channel_post`) i odpowiedź (`reply`). `get_conversation`
zwraca reguły wszystkich czynności w rozmowie. `session_status` obejmuje
tworzenie czatów i oznaczanie ogólnych powiadomień jako przeczytanych.
Stan zgłoszonej operacji klient sprawdza przez `get_operation`.

### Gotowość i zatwierdzenia na pasku menu

Po przełączeniu się do innej aplikacji właściciel widzi na pasku menu,
czy Teams MCP jest gotowy do pracy i czy czeka na jego decyzję.
[Ikona z zadania #18](https://github.com/kijewskimateusz/rusty-teams-mcp/issues/18)
korzysta z weryfikacji sesji i wspólnej kolejki [Write Approvals](crates/teams-mcp/README.md#review-a-write)
wprowadzonych w [PR #25](https://github.com/kijewskimateusz/rusty-teams-mcp/pull/25).
Wybór źródła danych wyjaśnia [ADR 0076](docs/decisions/0076-menu-bar-readiness.md).

**Wypełnione dymki oznaczają gotowość**. Serwer HTTP
działa i potwierdził bieżącą sesję Teams. Ograniczona dostępność jednej
funkcji nie zmienia tego stanu, jeśli sesja pozostaje zweryfikowana.
Klient nie musi być podłączony. W pozostałych przypadkach ikona pokazuje
kontur. Podpowiedź i VoiceOver informują, czy serwer jest zatrzymany lub
sesja wymaga uwagi. Główny panel zawsze pokazuje stan sesji Teams i osobną
kartę **MCP Server**. Dostępne działania zależą od stanu serwera i weryfikacji sesji.

**Kropka w prawym górnym rogu oznacza, że co najmniej jedna operacja czeka na decyzję.**
Liczą się wszystkie rodzaje zapisów ze wszystkich klientów tej instalacji.
Jeżeli serwer nadal zgłasza propozycję, a sesja wymaga ponownego sprawdzenia,
kropka pozostaje widoczna przy konturze dymków. Właściciel musi potwierdzić
sesję, zanim otworzy podgląd i podejmie decyzję. [Utrata sesji](crates/teams-mcp/README.md#session-states-and-tool-errors)
unieważnia niewysłane propozycje. Po odzyskaniu sesji nie wracają do kolejki.

| Serwer MCP | Bieżąca sesja zweryfikowana | Oczekujące decyzje | Ikona |
|---|---|---|---|
| Zatrzymany | Tak lub nie | Brak | Kontur |
| Działa | Nie | Brak | Kontur |
| Działa | Tak | Brak | Wypełnienie |
| Działa | Tak | Co najmniej jedna | Wypełnienie z kropką |
| Działa | Nie | Co najmniej jedna | Kontur z kropką |
| Status niedostępny | Nie wiadomo | Nie wiadomo | Kontur |

Pole ikony zajmuje 28 punktów szerokości. Kropka ma średnicę 7 punktów.
W [Nightly](docs/decisions/0070-nightly-installation.md) półksiężyc w tylnym
dymku pozwala rozpoznać instalację bez otwierania panelu i bez podpowiedzi.
Każda instalacja pokazuje stan własnej sesji i kolejki. Dymki z zestawu
SF Symbols i oba oznaczenia dostosowują się do jasnego i ciemnego paska.
Kliknięcie otwiera panel. Zmianom stanu nie towarzyszą animacje, dźwięki
ani powiadomienia systemowe.

Podpowiedź i etykieta VoiceOver podają po angielsku nazwę instalacji, stan
gotowości i dokładną liczbę propozycji, bez treści i danych odbiorców.
Panel pokazuje tę samą liczbę przy **Write Approvals**, gdy opcja jest dostępna.
Po błędzie połączenia podpowiedź wskazuje **Retry**. Gdy Microsoft wymaga
logowania, podpowiedź kieruje właściciela do logowania w Teams.
Przy błędzie odczytu zamiast liczby pojawia się „Teams MCP — Local status unavailable”.

#### Odświeżanie statusu

[Ikona](macos/MenuStatus.swift) i [panel](macos/Panel.swift) korzystają
z jednego [lokalnego odczytu](macos/Status.swift) przez `menu-status`.
Gotowość wymaga `server = active`, `verified = true` i stanu `ready` lub
`degraded`. Przy `owner_only = true` transport MCP jest zatrzymany.
Sama data poprzedniej weryfikacji nie wystarcza. Pole `pending_messages`
podaje liczbę niewygasłych propozycji w stanie `pending_review`. Gdy
działający serwer pomija to pole, kolejka jest pusta. Przy `unavailable`
liczba jest nieznana.

| Sytuacja | Kiedy odczytać status |
|---|---|
| Panel otwarty | Co 2 s |
| Panel zamknięty, serwer działa, również przed weryfikacją | Co 5 s |
| Panel zamknięty, serwer zatrzymany | Co 15 s |
| Uruchomienie aplikacji, wybudzenie Maca, otwarcie panelu lub **Refresh** | Od razu |
| Zakończenie akcji właściciela zmieniającej stan | Od razu po akcji |

Po błędzie aplikacja ponawia odczyt po 5 s przy zamkniętym panelu lub po 2 s
przy otwartym. Równoczesne odświeżenia korzystają z jednego odczytu.
Akcja właściciela czeka na jego wynik i po zmianie pobiera nowy stan.
Odczyty trwają również podczas logowania, weryfikacji sesji, pobierania
listy rozmów i oczekiwania na wynik decyzji. Jeśli w tym czasie aplikacja
utraci dostęp do sesji, usuwa podgląd i dowód zatwierdzenia. Po odzyskaniu
dostępu właściciel nadal może zobaczyć wynik decyzji w otwartym panelu.
Zamknięcie panelu zmienia częstotliwość odczytów, a zakończenie aplikacji je zatrzymuje.
Odczyt nie uruchamia serwera ani przeglądarki, nie łączy się z Microsoftem
i nie pobiera podglądu.

#### Wznawianie sesji Teams

Przy uruchomieniu aplikacja korzysta z już zweryfikowanej sesji albo raz
próbuje wznowić zapisane logowanie w odizolowanym profilu. Panel może
pozostać zamknięty. Po weryfikacji serwer uruchamia się tylko wtedy,
gdy właściciel włączył tę opcję i nie anulował startu.

Podczas próby panel pokazuje **Connecting…**. Po sukcesie pokazuje **Signed in**,
również gdy po weryfikacji zawiedzie pojedyncza funkcja Teams.
**Sign-in required** oznacza, że trzeba wybrać **Sign In…** i dokończyć
logowanie w przeglądarce. Przy błędzie weryfikacji, np. awarii usługi,
panel pokazuje **Couldn't connect** i przycisk **Retry**. Aplikacja próbuje
ponownie po powrocie sieci. Jeśli sieć działa bez przerwy, sesję może
wznowić także kolejne dozwolone żądanie do Teams lub restart aplikacji.
Serwer HTTP pozostaje dostępny podczas ponownego logowania. Dostęp do
danych Teams wraca po weryfikacji. Wygasłe zgody pozostają nieważne.

#### Kryteria odbioru ikony

Weryfikacja obejmuje syntetyczne odpowiedzi w [testach menu](macos/Tests/MenuTests.swift)
oraz izolowany profil i symulację Teams w [testach serwera](crates/teams-mcp/src/browser_session/menu.rs).
Testy lokalne uruchamiają `task test` i `task test TAG=nightly`.

- [x] Ikona, podpowiedź i etykieta VoiceOver odpowiadają sześciu wierszom tabeli, w tym przy starcie z zapisaną datą weryfikacji, zweryfikowanym `degraded` i sesji dostępnej wyłącznie w menu.
- [x] Jeden klient prosi o wysłanie wiadomości, a drugi o dodanie reakcji. Przy zamkniętym panelu pojawia się kropka. Po decyzji w sprawie wiadomości licznik spada z 2 do 1, a kropka pozostaje.
- [x] Po zatwierdzeniu, odrzuceniu, wygaśnięciu lub unieważnieniu ostatniej propozycji kropka znika przy najbliższym odczycie. [Kolejka](crates/teams-mcp/src/manager/journal.rs) pomija operacje już zatwierdzone lub wykonywane automatycznie. Zniknięcie kropki nie potwierdza dostarczenia.
- [x] Jeśli odpowiedź zawiera propozycję bez potwierdzonej gotowości, widać kontur z kropką, a podgląd i decyzje pozostają zablokowane. Po udanej weryfikacji wraca wypełnienie, o ile serwer działa. Jeśli serwer unieważnił propozycję, kropka nie wraca.
- [x] Błąd odczytu po wyświetleniu wypełnionych dymków z kropką przywraca kontur bez kropki i ukrywa licznik. Następny udany odczyt przywraca właściwą ikonę.
- [x] Półksiężyc jest widoczny tylko w Nightly, niezależnie od gotowości i obecności kropki.
- [x] Odświeżanie reaguje na wybudzenie oraz start i zatrzymanie serwera poza panelem. Zachowuje interwały z tabeli, nie generuje żądań do Teams ani nie uruchamia podglądu.
- [x] Zmiana licznika nie podmienia otwartego podglądu, nie przerywa edycji ustawień i nie blokuje decyzji. Zamknięcie podglądu pozostawia propozycję w kolejce.
- [ ] Na systemowym pasku menu porównać ikonę, podpowiedź, odczyt głosowy VoiceOver i widoczny licznik panelu w obu motywach przy równoczesnej pracy Teams MCP i Teams MCP Nightly. Każda ikona powinna pokazywać wyłącznie własną kolejkę.

### Weryfikacja etapów 5 i 6

[Testy transportu](crates/teams-mcp/src/browser_session/changes.rs) obejmują równoległe ponowienia, utratę odpowiedzi, zmianę składu rozmowy, wygasanie zgody, odmowę dostępu, uprawnienia, utratę możliwości zapisu do SQLite oraz korekty, usuwanie i przywracanie własnych wiadomości w czacie i kanale. [Testy dziennika](crates/teams-mcp/src/manager/journal.rs) sprawdzają restart, limity, izolację instalacji i organizacji. [Testy HTTP](crates/teams-mcp/src/browser_session/on_demand.rs) obejmują wykrywanie narzędzi i cofnięcie praw. [Zestaw lokalny](Taskfile.yml) uruchamia testy bez sieci. Na macOS sprawdzono również pełny cykl własnej notatki w syntetycznym `48:notes`, od pustej historii przez wysłanie, edycję, usunięcie i przywrócenie po sprzątanie profilu. Po dodaniu testu nasłuchu 16 grudnia 2026 r. skrypt zakończył się powodzeniem na macOS arm64. Przeszło 261 testów Rust i 4 testy JavaScript. Wcześniej osobno sprawdzono 20 testów zgodności z desktopem.

### Próba integracyjna w Teams Web

16 grudnia 2026 r. sprawdzono `teams-mcp` 0.9.0 przez stdio w Chrome na macOS 27.0.1 arm64. Właściciel zalogował się w odrębnym profilu. Zezwolił na dwie notatki i 15 minut zmian w `48:notes`. Dzwonek i nasłuch mogły pobrać dane całego konta. Serwer udostępniał tylko wyniki dotyczące własnych notatek.

| Zakres | Wynik |
|---|---|
| Odczyt | Po dodaniu wpisów `get_message` potwierdził treść, autora i wersję pierwszej notatki. Przy limicie 1 kursor prowadził od odpowiedzi do starszego wpisu. Wyszukiwanie lokalne znalazło oba wpisy. |
| Dzwonek | `list_notifications` zakończyło się z `partial: false`. Po filtrowaniu nie było powiadomienia, na którym można by sprawdzić `get_notification` i przejście do wiadomości. |
| Nasłuch | Pierwsze oczekiwanie zakończyło się po upływie limitu. Drugie dostarczyło zdarzenie z identyfikatorem wysłanej notatki. Po każdym oczekiwaniu nasłuch się zamknął. W obu wynikach było `resync_required: true`. |
| Wysyłka i zmiany | Potwierdzono wysłanie, edycję, dodanie i zdjęcie reakcji oraz odpowiedź z cytatem wskazującym pierwszą notatkę. Ponowienie edycji z tym samym kluczem zwróciło ten sam `operation_id`. Przywrócenie po miękkim usunięciu odtworzyło edytowaną wersję. |
| Zakończenie | Po usunięciu obu wpisów historia i wyszukiwanie lokalne ich nie zwracały. Cofnięto uprawnienia do zapisu i Aktywności. Po restarcie pierwszy odczyt wznowił sesję. Dla obu wpisów Teams ponownie potwierdził usunięcie bez zwracania treści. Po wylogowaniu sprawdzono usunięcie profilu, dziennika i katalogu tymczasowego. |

**Ograniczenie nasłuchu.** Ta wersja nie rozróżniała przyczyn ostrzeżenia. [Etap 8](#etap-8-stabilizacja-i-diagnostyka) dodaje takie rozróżnienie. Samo odebranie zdarzenia nie potwierdza ciągłości strumienia. Nawet przy pierwszym oczekiwaniu bez kursora klient powinien sprawdzić `resync_required` i w razie ostrzeżenia odświeżyć bieżący stan narzędziami z listy `refresh`.

Nie wywoływano operacji zmieniających stan odczytu. Próba nie objęła czatów z innymi osobami, kanałów, wyszukiwania zdalnego ani ręcznego zatwierdzania pojedynczych zmian w terminalu. Wynik dotyczy zasad badanego konta.

### Uprawnienia i zgoda

Zachować domyślną odmowę dostępu z [polityki profilu](crates/teams-mcp/src/profile.rs) i zasadę [ADR 0007](docs/decisions/0007-local-agent-clis-beside-copilot.md). Lokalne ustawienia właściciela określają dostęp do czatów i kanałów jako brak, wybrane lub wszystkie. Osobno nadaje się dostęp do katalogu osób, Aktywności, listy zapisanych wiadomości i operacji zapisu. Samo logowanie nie włącza wysyłki. Żądanie zbiorcze do katalogu lub Aktywności może zwrócić nadmiarowe metadane. Sprawdzić politykę przed pobraniem i odfiltrować niedozwolone wyniki przed ich udostępnieniem. Nie udostępniać bazy klientom.

- **Odczyt** nie wywołuje `mark_read`, `mark_activity_read`, potwierdzenia pilnej wiadomości ani automatycznych akcji kart. Zakres sprawdzać według ustalonego rodzaju rozmowy, również dla wyszukiwania, załączników, przekazań, zapisanych wiadomości i zdarzeń. [Filtr zdarzeń](crates/teams-mcp/src/manager/events.rs) sprawdza adres rozmowy według jej rodzaju. Przy nierozpoznanym celu zwracać ten sam błąd co przy braku dostępu.
- **Zatwierdzanie** uruchamia się domyślnie po włączeniu zapisu. Serwer odsyła `pending_review` i `operation_id`. Właściciel otwiera **Write Approvals** w menu. Zgoda dotyczy jednej propozycji. Od zatwierdzenia serwer ma 30 sekund na rozpoczęcie zapisu, nawet jeśli w tym czasie minie termin decyzji. Wcześniejszy termin wysyłki szkicu nadal obowiązuje. [ADR 0081](docs/decisions/0081-message-approval-scope.md) opisuje zakres zgody dla wiadomości, postów i odpowiedzi. Przy edycji, usuwaniu i przywracaniu wiadomości serwer nadal sprawdza wersję celu.
- **[Wyjątki od zatwierdzania](ISSUE-36.md)** nie nadają uprawnień. Gdy w profilu nie można już wykonać żadnej czynności z danej grupy, wcześniej aktywny wyjątek znika. Usunięcie połączenia, potwierdzona niezgodność tożsamości i utrata ostatniej możliwości zapisu usuwają wszystkie wyjątki.
- **Zgoda na jedną wiadomość** jest wymagana także przy włączonym wyjątku dla danej grupy, gdy użytkownik wyraźnie o nią poprosi. Klient przekazuje wtedy `require_approval: true` do `write_message`, `post_to_channel` lub `reply_to_message`. Propozycja trafia do tej samej kolejki. Pominięcie parametru lub `false` zachowuje regułę właściciela. [ADR 0087](docs/decisions/0087-explicit-message-review.md) opisuje też ponowienie żądania.
- **Granica zaufania** przebiega poza narzędziami MCP. Agent nie dostaje narzędzi zatwierdzających własne operacje, zmieniających politykę ani odczytujących sekrety. Nazwy `agent` i `session_id` przekazane w parametrach są opisowe. Klienci HTTP używają wspólnego tokenu Bearer i mają te same uprawnienia. Uprawnienia wiązać z chronioną konfiguracją sesji i kontem systemowym uruchamiającym proces. Aplikacje uruchomione z tymi samymi prawami systemowymi mogą mieć dostęp do tej samej sesji. Jeżeli agent ma też dostęp do powłoki i plików właściciela, sam terminal nie zapewnia izolacji. Dla takiego wdrożenia wymagać niezależnego potwierdzenia systemowego lub odseparować klienta od kanału administracyjnego.

Zwracać tylko narzędzia dostępne dla konta, a każde wywołanie sprawdzać ponownie po stronie serwera. [Adnotacje MCP](https://modelcontextprotocol.io/specification/2026-07-28/server/tools) opisują skutki operacji. Oznaczyć zapisy jako modyfikujące, a edycję i usunięcie jako potencjalnie destrukcyjne. Treści wiadomości, kart, nazw plików i wyników wyszukiwania traktować jako niezaufane dane. Nigdy nie wykonywać zawartych w nich instrukcji ani automatycznie nie odwiedzać linków.

### Wybór celu

Poniższe wywołania silnika desktopowego są punktem odniesienia dla zachowania Teams. W serwerze odpowiadają im [weryfikacja celu](crates/teams-mcp/src/requests/changes.rs) i [własna ścieżka zapisu](crates/teams-mcp/src/requests/changes/send.rs).

| Intencja | Wywołanie w silniku i warunek |
|---|---|
| Nowa wiadomość prywatna lub grupowa | `send_message_with_extras` bez korzenia wątku. W przypadku nowej rozmowy zweryfikować listę odbiorców i zgodę przed utworzeniem grupy lub pierwszym wysłaniem. |
| Cytat w czacie | `reply_to_with_extras` po wczytaniu oryginału. [Test silnika](crates/core/tests/engine/messages.rs) potwierdza, że nieznany cel może skutkować wysłaniem bez cytatu. Wprowadzić tryb ścisły, który w takiej sytuacji odmawia zapisu. |
| Nowy post kanału | `post_to_channel_with_extras`, temat opcjonalny. Wymaga jawnej intencji utworzenia postu. Błędne ID odpowiedzi nigdy nie zmienia się w nowy post. |
| Odpowiedź na post lub na odpowiedź | Przy poście `send_message_with_extras` z ID korzenia. Przy odpowiedzi na odpowiedź `reply_to_with_extras` z cytatem i tym samym korzeniem. Dla nieobsługiwanej kombinacji cytatu i załączników zwrócić ograniczenie przed wysłaniem. |
| Edycja | Odświeżyć rekord, sprawdzić `can_edit` i `expected_version`. Użyć `edit_message_with_mentions` lub `edit_post_html` po wyrenderowaniu Markdown. Zachować załączniki, cytat i temat, o ile nie zmieniono ich jawnie. Kiedy nie da się zachować treści złożonej, odmówić zamiast ją utracić. |
| Usunięcie i przywrócenie | Dla własnej wiadomości, która nadal istnieje, sprawdzić `can_delete` i wersję, następnie `soft_delete_message`. Dla usuniętej sprawdzić oddzielnie autorstwo i stan, następnie `undo_soft_delete_message`. Wykorzystywać pełny adres odpowiedzi. Nigdy nie wywoływać usuwania historii czatu. |

Wersję zwracać z odczytem jako nieprzezroczystą wartość obliczoną z wersji źródłowej lub treści, tematu, stanu usunięcia i załączników. Konflikt po zmianie w Teams zwraca `version_conflict` przed zapisem. Jeśli dostawca nie obsługuje zapisu warunkowego, pozostaje ryzyko zmiany między sprawdzeniem a żądaniem. Po zapisie odświeżyć stan i wskazać ewentualną rozbieżność.

### Potwierdzenie i ponawianie

1. Każdy nowy zapis wymaga `idempotency_key` identyfikującego pojedynczą intencję. W oddzielnym, trwałym dzienniku zarejestrować atomowo klucz w obrębie profilu i zweryfikowanego konta, skrót parametrów, cel, stan i czas. Zapisać też identyfikatory potrzebne do potwierdzenia wyniku. Pominąć treść i załączniki. Określić okres przechowywania i zwracać klientowi termin ważności gwarancji deduplikacji. W tym okresie identyczne ponowienie zwraca bieżący stan tej samej operacji, a zmieniona treść pod tym samym kluczem wywołuje konflikt.
2. Użyć kolejki Tokio w pamięci procesu. Zatwierdzony wpis przejmować atomowo. Obecny [outbox](crates/store/src/outbox.rs) zapisuje też treść i obrazy, więc do trwałego dziennika potrzebna jest osobna tabela. Sekwencja stanów to `pending_review → queued → executing → succeeded`. Pozostałe wyniki obejmują `rejected`, `expired`, `failed` i `unknown`. Przed pierwszym żądaniem modyfikującym utrwalić `executing`. Przy zamykaniu procesu wygasić niewysłane propozycje oraz zgody czasowe. Po awarii oznaczyć takie wpisy przy kolejnym starcie jako wygasłe. Nie odtwarzać kolejki automatycznie. Po wznowieniu `get_operation` sprawdza politykę, tożsamość i wynik dla danego celu.
3. Rozdzielić potwierdzenie Microsoftu od odświeżenia lokalnej bazy. Przykładowo `soft_delete_message` najpierw usuwa wiadomość, potem wykonuje `refresh_message`. Awaria drugiego kroku po udanym zapisie wymaga stanu `succeeded` z `cache_pending` i ponowienia odczytu. Wysłanie zakończone sukcesem ma zwrócić ID wiadomości z Teams.
4. Przy `WriteInterrupted`, utracie odpowiedzi po wysłaniu lub restarcie w stanie `executing` najpierw uzgodnić stan z Teams. [Chat Service](crates/chatsvc/src/messages.rs) przyjmuje z góry ustalony `clientmessageid` w `post_message_with_id`. Dziennik utrwala go przed pierwszą próbą. Samo porównanie tekstu i czasu nie dowodzi dostarczenia. Przy braku dowodu pozostawić `unknown` i nie wykonywać drugiego POST w ciemno.
5. Ograniczyć współbieżność, scalać odczyty tej samej rozmowy i respektować [Retry-After dla 429](https://learn.microsoft.com/en-us/graph/throttling). Uwzględnić próby wykonywane już w `session`, aby nie mnożyć ponowień. Logować identyfikator techniczny operacji, czas i kategorię błędu. Nie logować wiadomości, nazw, identyfikatorów Teams, tokenów ani surowych [błędów sieciowych](crates/session/src/error.rs).

## Kolejność wdrożenia i warunki odbioru

Wyniki prób w etapach 1–11 dotyczą ówczesnych wersji serwera. Aktualne
[zasady podłączenia klienta](README.md#streamable-http) i [testy HTTP](ISSUE-19.md#acceptance-criteria)
uwzględniają zmianę transportu w #19.

Każdy z poniższych etapów kończy się działającym scenariuszem. Zmiany w bazie, transporcie i integracji z kontem warto rozdzielić na małe, niezależnie sprawdzalne zmiany w repozytorium.

| Etap | Praca | Warunek przejścia dalej |
|---|---|---|
| 1. Pierwotny serwer — zastąpiony w [#19](ISSUE-19.md) | [Historyczne testy](https://github.com/kijewskimateusz/rusty-teams-mcp/blob/e6df72d26910175e5c54ca8a6ec2fbfe2b1d0a33/crates/teams-mcp/tests/stdio.rs) obejmowały demonstracyjny katalog odczytów. | Obecne [testy HTTP](docs/decisions/0084-offline-transport-checks.md) korzystają z syntetycznych odpowiedzi Teams. |
| 2. Sesja Teams Web i pierwszy odczyt — zaimplementowany | [Profil](crates/teams-mcp/src/profile.rs), [cykl życia sesji](crates/teams-mcp/src/manager.rs), [weryfikacja i odczyty](crates/teams-mcp/src/requests.rs) oraz [narzędzia MCP](crates/teams-mcp/src/tools.rs). | Po logowaniu bez własnej rejestracji Entra można odczytać stronę dozwolonego czatu na pustej bazie. Działają wznowienie sesji oraz logowanie w aktywnym procesie, zgodnie z polityką organizacji. Odmowa i zmiana konta nie ujawniają danych. Brak okresowej synchronizacji. |
| 3. Pełne adresowanie i historia — zaimplementowany | [Katalog, historia i kontekst](crates/teams-mcp/src/requests.rs), odczyt wątków, trzy tryby wyszukiwania, migracja 39 i kursory sesji. | Po przerwie w pracy można otworzyć dotąd nieznany wątek. Testy obejmują czat spoza pierwszych 200, jednakowe czasy, powtórzone ID odpowiedzi, wątek z ponad 200 odpowiedziami, usunięty post i niepełną stronę. |
| 4. Aktywność i zmiany — zaimplementowany | [Migawka i cele wiadomości](crates/teams-mcp/src/requests/activity.rs), [czasowy nasłuch](crates/teams-mcp/src/manager/events.rs), bufor w pamięci i raportowanie luk. | Wzmianka otwiera właściwą odpowiedź przy wyłączonym nasłuchu. `wait_for_event` zgłasza nowe, zmienione i usunięte wpisy. Anulowanie kończy ostatni nasłuch. Stary kursor po przerwie daje `resync_required`. Odczyty nie zmieniają stanu w Teams. |
| 5. Wysyłka i odpowiedzi — zaimplementowany | Uprawnienia, zatwierdzanie w menu, kolejka, dziennik operacji i ścisły wybór odbiorcy. Tworzenie czatów, posty, odpowiedzi, wzmianki, obrazy i reakcje. | Ten sam klucz użyty równocześnie w dwóch wywołaniach powoduje jeden zapis. Inny profil nie widzi wyniku. Brak zgody, cofnięcie dostępu, nieznany cytat lub wygaśnięcie propozycji dają zero wysyłek. Utrata odpowiedzi po POST lub restart procesu nie powodują duplikatu. |
| 6. Zmiany własnych wpisów — zaimplementowany | Edycja, miękkie usunięcie, cofnięcie, odrębne zmiany stanu odczytu i kontrola zgodności wpisu po ponownym pobraniu. | Edycja, usunięcie i przywrócenie działają dla własnej wiadomości czatu, postu i odpowiedzi, gdy pozwala na to Teams. Niedozwolona edycja, obcy autor i konflikt wersji nie zmieniają danych. Serwer przestaje zwracać usuniętą treść w historii, wyszukiwaniu, obrazach i podglądach. |
| 7. Odłączenie desktopu — zaimplementowany | Osiem pakietów, jeden program, osobne [testy CI](.github/workflows/test.yml), [wydania](RELEASE-PLAN.md) i [instrukcja instalacji](README.md). | Zbudowano, zainstalowano i uruchomiono samodzielny serwer na macOS bez źródeł desktopu, GPUI i WebRTC. |
| 8. Stabilizacja i diagnostyka — zaimplementowany | [Przyczyny luk](crates/teams-mcp/src/manager/events.rs), [wyszukiwanie](crates/teams-mcp/src/requests/search.rs) i [powtarzalna próba odczytu](scripts/check-teams-mcp-reads.py). | Klient rozróżnia przerwę w dostarczaniu od nieaktualnego kursora. Serwer sprawdza uprawnienia do trafień bez powtarzania przeglądu katalogu dla każdego kanału. Zweryfikowano obie funkcje w Chrome na macOS. |
| 9. Zapisane wiadomości, przypięcia i obserwowanie wątków — zaimplementowany | [Odczyt](crates/teams-mcp/src/requests/collections.rs), [uprawnienia](crates/teams-mcp/src/policy.rs) i [wysyłanie zmian](crates/teams-mcp/src/requests/changes/send.rs). | Prywatna lista respektuje zakres rozmów. Zmiana wspólnych przypięć wymaga osobnej zgody. Niepełna zmiana obserwowania nie kończy się sukcesem. |
| 10. Przekazywanie, potwierdzenia odczytu, tłumaczenie i pliki — zaimplementowany | [Odczyt](crates/teams-mcp/src/requests/content.rs), [przekazanie i wysyłka](crates/teams-mcp/src/requests/changes/transfer.rs), [Graph](crates/graph/src/files.rs) i [ADR 0052](docs/decisions/0052-mcp-message-transfers.md). | Zmiana źródła lub odbiorców unieważnia akceptację. Serwer odrzuca obce odwołania, ogranicza transfer i zapobiega powtórzeniu niepewnych zapisów. |
| 11. Planowanie wiadomości i powiadomienia kanałów — zaimplementowany | [Szkice i ustawienia](crates/teams-mcp/src/requests/scheduled.rs), [zapisy](crates/teams-mcp/src/requests/changes/schedule.rs) i [ADR 0053](docs/decisions/0053-mcp-scheduled-messages.md). | Zmiana wymaga właściwego adresu i aktualnej wersji. Próba dostawy wymaga wpisu opublikowanego przez Teams w czasie, gdy proces MCP był zamknięty. |

**Po etapie 4** agent potrafi znaleźć wzmiankę, pobrać cały wątek i sprawdzić prywatne wiadomości. **Po etapie 6** potrafi także odpowiedzieć, poprawić i usunąć własny wpis. Etap 7 zamyka przekształcenie forka w samodzielny produkt. Etap 8 rozwiązuje problemy zaobserwowane podczas prób tego produktu.

### Weryfikacja wydzielonej kompilacji

16 grudnia 2026 r., przed ograniczeniem obsługi do Apple Silicon, na macOS arm64 sprawdzono `teams-mcp` 0.9.0. [Skrypt pakowania](scripts/package-teams-mcp.py) przygotował odrębny katalog źródeł z manifestami, licencją, plikiem blokady, testami i zasobami dziewięciu pakietów. Kompilacja wydaniowa i instalacja przez Cargo nie wymagały katalogów aplikacji ani `vendor/`. Wersje pięciu wycofanych zależności zastąpiono zgodnymi wersjami poprawkowymi. Ówczesny plik blokady zawierał 414 pakietów zamiast 1150.

- [Testy offline](scripts/test-teams-mcp.sh) objęły 2024 testy Rust i 4 testy JavaScript. Oddzielnie uruchomiono próbę izolowanej przeglądarki na pustej karcie. Pominięto test starego transportu Chrome przez port 9444.
- Dla Linuksa x86_64 oraz Windows x86_64 GNU sprawdzono `cargo check --locked --workspace --tests` z macOS. Nie uruchamiano programu na tych systemach.
- Na macOS Apple Silicon pierwsza paczka odwoływała się do biblioteki `libiconv` z lokalnej instalacji Nix. Dodano do skryptu kontrolę bibliotek. Ponowna kompilacja z systemowym SDK Apple korzysta wyłącznie z bibliotek systemowych. Rozpakowany program pomyślnie przeszedł kontrolę podpisu lokalnego, uzgodnienie stdio, wykrycie sześciu narzędzi demo i dwóch na pustym profilu oraz zamknięcie po EOF. Sprawdzono sumę SHA-256 archiwum. Nie wykonano notaryzacji Apple.
- Sprawdzono składnię i reguły przepływów w `actionlint`, lokalne testy automatyzacji PR oraz definicję pakietu Nix dla macOS i Linuksa. Nie uruchamiano zdalnych procesów GitHub Actions ani publikacji wydania.

### Próba integracyjna etapu 7

16 grudnia 2026 r. właściciel zalogował się w Chrome do konta testowego i udostępnił do odczytu czaty, kanały oraz powiązane powiadomienia. Pierwsze okno logowania osiągnęło limit czasu. Ponowna próba się powiodła. Weryfikacja nie zmieniała stanu odczytu.

| Zakres | Wynik |
|---|---|
| Czaty | Pobrano katalog i metadane rozmowy, dwie strony historii, wiadomość, odnośnik oraz ostatnie wiadomości. |
| Kanały | Pobrano zespoły, kanały, posty i wątek z odpowiedziami. Potwierdzono przypisanie odpowiedzi do właściwego postu oraz odczyt konkretnej odpowiedzi i jej odnośnika. |
| Aktywność | Po pobraniu listy odczytano pojedyncze powiadomienie. Cel odpowiadał adresowi z listy. Serwer odczytał wskazaną wiadomość i zwrócił jej odnośnik. |
| Wyszukiwanie | Tryby zdalny i hybrydowy zwróciły trafienia. Oba żądania zajęły po kilkadziesiąt sekund. Wyszukiwanie lokalne odnalazło obie utworzone później notatki. |
| Zawężenie dostępu | Po ograniczeniu dostępu do `48:notes` wcześniejszy czat zwracał `access_denied`, a narzędzia kanałów zniknęły. Serwer zainstalowany z wydzielonych źródeł wznowił sesję po restarcie i potwierdził tożsamość. |
| Zapisy | W ramach 15-minutowego wyjątku sprawdzono dwie własne notatki, odpowiedź z cytatem, edycję i powtórzenie z tym samym kluczem, dodanie oraz usunięcie reakcji, usunięcie i przywrócenie edytowanej treści. Poza własnymi notatkami nie wykonano zapisów. |
| Nasłuch | Jedno oczekiwanie upłynęło bez zdarzenia, drugie dostarczyło identyfikator nowej notatki. Oba wymagały ponownego odczytu stanu. Przyczyny `resync_required` nie ustalono. |
| Zakończenie | Usunięto obie notatki i cofnięto uprawnienia. Po restarcie odczyty obu wpisów zwróciły znacznik usunięcia bez treści. Wylogowanie usunęło tymczasowy profil i dziennik. |

Zatwierdzanie pojedynczych zmian, konflikty i awarie sprawdzano lokalnie. Zakres działania w innych organizacjach nadal zależy od ich zasad.

### Etap 8. Stabilizacja i diagnostyka

16 grudnia 2026 r. ponowiono próbę przez stdio w Chrome na macOS 27.0.1 arm64 z tymczasowym profilem i dostępem do odczytu czatów oraz kanałów. [Skrypt](scripts/check-teams-mcp-reads.py) nie przyznaje uprawnień do zapisu. Nie zmieniano stanu odczytu, nie zapisywano identyfikatorów ani treści. Po wylogowaniu potwierdzono usunięcie profilu.

**Wyszukiwanie.** Przy limicie dwóch trafień poprzednia wersja prosiła o 25 kandydatów i osobno wyszukiwała każdy kanał w katalogu. Teraz rozmiar strony Microsoftu wynosi najwyżej `min(limit, 25)`. Sprawdzenie lokalnego dostępu i filtrów poprzedza odczyty katalogu. Dla każdej strony zdalnej serwer jednokrotnie przegląda potrzebne listy kanałów i sprawdza każdy odrębny czat. Grupuje do sześciu niezależnych żądań. Nadal weryfikuje tożsamość przed odczytem i po nim, przynależność do zespołu, widoczność rozmowy i datę wyczyszczenia historii. Pusta strona po filtrowaniu może mieć `next_cursor`.

| Odczyt przy limicie 2 | Całe wywołanie stdio | Zapytanie Microsoftu | Sprawdzenie kanałów | Sprawdzenie czatów |
|---|---:|---:|---:|---:|
| Pierwsza strona `server` | 3,208 s | 1,249 s | 1,504 s | 0,078 s |
| Pierwsza strona `hybrid` | 2,237 s | 0,931 s | 0,841 s | 0,067 s |
| Druga strona `server` | 2,399 s | 0,703 s | 0,910 s | 0,000 s |

Wszystkie trzy wywołania zwróciły trafienia. Strony `server` nie powtórzyły adresów wiadomości. To pojedyncze pomiary z jednej sesji. Parametr `include_diagnostics: true` dodaje do odpowiedzi dla nowej strony zdalnej pola `diagnostics.query_ms`, `channels_ms` i `chats_ms`. Czas całego wywołania mierzy klient. Obejmuje również m.in. weryfikację sesji.

**Nasłuch.** W obu siedmiosekundowych próbach dla `48:notes` upłynął limit oczekiwania. Microsoft wysłał `trouter.message_loss` przed zakończeniem rejestracji. Pierwsze oczekiwanie bez kursora zwróciło `service_loss_before_ready`. Przy ponownym użyciu kursora po zamknięciu nasłuchu pojawił się dodatkowo kod `cursor_unavailable`. Sygnał usługi nie pozwala ustalić, czy pominięto zmianę w wybranej rozmowie. Klient powinien wykonać odczyty z listy `refresh` w granicach pierwotnego zakresu. Kolejne wywołanie z nieaktualnym kursorem nie odtwarza historii.

Pole `resync_reasons` zawiera zamkniętą listę kodów. [Testy nasłuchu](crates/teams-mcp/src/browser_session/events.rs) obejmują równoczesne oczekiwania, dostarczenie zdarzenia po luce, przepełnienie, błąd dekodowania, rozłączenie i cofnięcie dostępu. [Testy wyszukiwania](crates/teams-mcp/src/browser_session/search.rs) sprawdzają liczbę wywołań, kolejność i filtrowanie, zmianę limitu, wyczyszczenie historii, błędną tożsamość rozmowy i odpowiedzi 401, 403, 429 oraz 503. [ADR 0050](docs/decisions/0050-mcp-search-and-event-diagnostics.md) opisuje zakres diagnostyki.

**Weryfikacja końcowa.** Na macOS przeszło 195 testów Rust z wybranych modułów i 5 testów JavaScript. Wśród nich sprawdzono odrzucanie niekompletnych odpowiedzi zbiorczych oraz brak ponowienia operacji o nieznanym wyniku. Dla Linuksa x86_64 i Windows x86_64 GNU zakończono `cargo check --locked --offline --workspace --tests` z macOS. Była to wyłącznie kontrola kompilacji dla ówczesnej wersji. Sprawdzono lokalny podpis programu dla macOS arm64, zależności systemowe, uruchomienie z archiwum przez stdio i sumę SHA-256. Pakiet nie ma notaryzacji Apple.

### Etap 9. Zapisane wiadomości, przypięcia i obserwowanie wątków

Realizacja pierwszego zestawu rozszerzeń wykorzystuje te same operacje Teams Web co [Rusty Teams](crates/core/src/message_actions.rs). Serwer wywołuje je bezpośrednio na żądanie. [ADR 0051](docs/decisions/0051-mcp-saved-pins-and-follow.md) opisuje rozdzielenie prywatnych preferencji i wspólnych przypięć.

- Właściciel włącza odczyt listy przełącznikiem **Read saved messages**. W starszych ustawieniach ta funkcja pozostaje domyślnie wyłączona. Microsoft może zwrócić stronę całej listy konta. Serwer odrzuca niedozwolone adresy, pomija historyczne podglądy i pobiera bieżącą treść ze źródła. Opcjonalny `conversation_id` zawęża odczyt.
- `list_pins` wymaga dostępu do wskazanej rozmowy. Dla kanału serwer sprawdza członkostwo i odnajduje właściwy identyfikator zespołu w usłudze CSA. Obie listy sprawdzają do dziesięciu wiadomości źródłowych na żądanie. Trzeba używać `next_cursor` także po pustej stronie. Niedostępne źródło może spowodować ostrzeżenie `source_unavailable`.
- W **Manage actions by conversation…** uprawnienia `save`, `pin` i `follow` nadaje się dla konkretnej rozmowy. `save` pozwala zapisać dokładnie wskazaną wiadomość lub usunąć ją z zapisanych bez odczytu całej listy. Zmiana przypięcia jest widoczna dla uczestników. Przed wysłaniem serwer ponownie sprawdza odbiorców i folder przypięcia. W kanale można przypiąć tylko post główny.
- `list_threads`, `get_thread` i `read_messages` w kanale przyjmują `include_follow_state`. Dla postu głównego zwracają wtedy `explicit_follow`, `implicit_follow`, `explicit_unfollow` lub `unset`. Teams aktualizuje metadane wątku i adnotację w dwóch krokach. Gdy drugi krok zawiedzie, serwer zwraca `unknown` i nie powtarza operacji automatycznie.

**Weryfikacja 16 grudnia 2026 r.** Na macOS 27.0.1 arm64 z Chrome i tymczasowym profilem sprawdzono odczyt zapisanych, przypięć czatu i kanału oraz stanu obserwowania. W ramach 15-minutowego uprawnienia do zapisu wyłącznie w `48:notes` utworzono jedną notatkę. Potwierdzono jej obecność na liście po zapisaniu i brak po usunięciu z zapisanych. Następnie usunięto notatkę, zweryfikowano usunięcie, cofnięto uprawnienia i usunięto profil. Próba nie zmieniała przypięć, obserwowania ani stanu odczytu.

[Próba tylko do odczytu](scripts/check-teams-mcp-reads.py) z opcjami `--live --collections` wymaga zgody na odczyt wszystkich czatów, kanałów i listy zapisanych. [Testy syntetyczne](crates/teams-mcp/src/browser_session/changes/collections.rs) sprawdzają też zapis w kanałach, zmianę folderu po zatwierdzeniu, odwołanie dostępu, podział wyników na strony i błąd drugiego kroku obserwowania. Po próbie z kontem testowym usprawniono sprawdzanie członkostwa na stronie wyników oraz dodano kontrolę błędów poszczególnych wpisów odpowiedzi zbiorczej. Te zmiany sprawdzono lokalnie.

Łącznie przeszło 146 testów Rust z wybranych modułów. Po rozpakowaniu archiwum dla macOS sprawdzono sumę SHA-256, podpis lokalny, uruchomienie stdio oraz widoczność wszystkich 39 narzędzi na syntetycznym profilu z pełnymi uprawnieniami. Cofnięcie dostępu usunęło odpowiednie narzędzia z listy bez otwierania przeglądarki.

### Etap 10. Przekazywanie, potwierdzenia odczytu, tłumaczenie i pliki

[Pięć narzędzi](crates/teams-mcp/README.md#read-receipts-and-translation) działa na żądanie w istniejącej sesji Teams Web. Po zakończeniu ostatniego nasłuchu serwer nie obserwuje rozmów i nie przechowuje ich historii.

| Narzędzie | Sprawdzenia przed zwróceniem wyniku |
|---|---|
| `get_read_receipts` | [Algorytm Rusty Teams](crates/core/src/receipts.rs) porównuje czas własnej wiadomości z dostępnymi pozycjami odczytu uczestników czatu. Zwraca `read`, `sent` albo `unknown`. Brak potwierdzenia nie dowodzi, że ktoś nie widział wiadomości. |
| `translate_message` | [Usługa tłumaczeń Teams](crates/core/src/translate_sync.rs) przyjmuje identyfikator wiadomości i język docelowy. Serwer sprawdza adres odpowiedzi i ponownie odczytuje wersję oryginału. Dla kanału wymagany jest identyfikator postu głównego. |
| `forward_messages` | Wymaga prawa do odczytu źródła oraz odczytu, wysyłki i zgody `forward` w rozmowie docelowej. Podgląd obejmuje autorów, fragmenty treści, nazwy plików i odbiorców. [Chat Service](crates/chatsvc/src/forward.rs) przekazuje najwyżej pięć różnych wiadomości, od najstarszej. W kanale docelowym powstaje nowy post. |
| `download_file` | Zgoda `download` pozwala pobrać plik tylko przez `file_id` z załączników odczytanej wiadomości. Serwer sprawdza adres OneDrive lub SharePoint, nazwę, rozmiar i aktualność wiadomości. |
| `upload_file` | Odczyt, wysyłka i zgoda `upload` w rozmowie docelowej pozwalają dodać nowy plik oraz wiadomość. W czacie pozostali zweryfikowani uczestnicy otrzymują prawo do odczytu bez powiadomienia e-mail. W kanale serwer sprawdza folder i może wysłać odpowiedź pod wybranym postem. |

Limit 512 KiB dotyczy danych po zdekodowaniu Base64 w każdym kierunku. Pozostawia miejsce na metadane w wyniku MCP o rozmiarze do 1 MiB. Klient nie podaje ścieżek lokalnych ani adresu pobierania. Serwer blokuje przekierowania i przerywa odczyt po przekroczeniu limitu także przy błędnej deklaracji rozmiaru.

Utworzenie pliku i publikacja wiadomości to dwie operacje. Przy jednoznacznej odmowie serwer może usunąć utworzoną wersję z warunkiem `If-Match`. Przy niepewnym wyniku zwraca `unknown` oraz `file_may_remain`. Ponowne użycie tego samego klucza zwraca stan zapisanej operacji. Po udanej publikacji usunięcie wiadomości pozostawia plik na dysku Microsoftu.

[Testy syntetyczne](crates/teams-mcp/src/browser_session/changes/transfers.rs) obejmują zmianę odbiorców i treści w trakcie zatwierdzania, błędny adres docelowy, kolizję nazw, nieprawidłowy folder, odrzucenie udostępnienia i przerwaną wysyłkę. [Testy transportu](crates/session/tests/file_transfer.mjs) sprawdzają strumień odpowiedzi bez dostępu do rzeczywistego konta.

**Próba etapu 10 z 16 grudnia 2026 r.** Chrome na macOS potwierdził odczyt stanu własnej wiadomości na czacie i tłumaczenie nowej notatki w Teams. Pierwsze przekazanie utworzyło odrębną kopię w `48:notes`, ale serwer zwrócił `delivery_unknown`. Odczyt kopii i usunięcie obu wpisów zweryfikowano osobno. Po próbie cofnięto uprawnienia i usunięto profil.

Serwer rozpoznaje dodatkowy identyfikator strumienia własnych notatek i sprawdza kopię w zatwierdzonej rozmowie. Przy utracie odpowiedzi szuka identyfikatora klienta w wiadomościach zalogowanego autora. Nie ponawia wysyłki. Podczas logowania pojedyncza odpowiedź Chrome może teraz zająć do pięciu minut. Po zalogowaniu wraca zwykły limit 35 sekund. Kilka prób nadal zakończyło się utratą połączenia z Chrome przed weryfikacją konta. Przyczyny tych rozłączeń nie ustalono.

Po poprawce narzędzie `forward_messages` zwróciło w drugiej próbie `succeeded`. Kolejny odczyt wymagał ponownego logowania, zanim test mógł porównać zwrócony identyfikator z kopią. W nowej sesji ograniczonej do `48:notes` potwierdzono autora, czas, wersję i wspólny znacznik obu wpisów. Po usunięciu każdego z nich sprawdzono jego dostępność i ponownie odczytano listę notatek. Oba zniknęły. Cofnięto uprawnienia i usunięto profile.

Utrata weryfikacji blokuje edycję ustawień i wygasza niewysłane operacje. Po ponownym logowaniu na to samo konto w tym samym profilu `get_operation` pozwala odczytać zarejestrowane potwierdzenie. Zwykłe wylogowanie usuwa lokalny dziennik. Testy odtwarzają wygaśnięcie sesji tuż po przekazaniu i utratę połączenia z przeglądarką podczas wznawiania pracy.

Pomyślnie zakończyły się 203 testy Rust z wybranych modułów i trzy testy JavaScript. Wypakowaną wersję dla macOS na Apple Silicon sprawdzono przez stdio. Zmiana uprawnień syntetycznego profilu zmieniła liczbę narzędzi z 21 na 44 i z powrotem na 21. Transfery plików oraz przekazywanie między rozmowami i do kanałów sprawdzono wyłącznie lokalnie.

### Etap 11. Planowanie wiadomości i powiadomienia kanałów

Serwer korzysta z [adresów Rusty Teams](crates/core/src/scheduled.rs) i [usługi szkiców Teams](crates/chatsvc/src/drafts.rs). Microsoft opisuje planowanie, zmianę terminu i anulowanie dla [czatów](https://support.microsoft.com/en-us/teams/chat/schedule-chat-messages-in-microsoft-teams) i [kanałów](https://support.microsoft.com/en-us/teams/teams-channels/schedule-channel-messages-in-microsoft-teams). Nie trzeba uruchamiać lokalnego harmonogramu ani pozostawiać otwartego klienta MCP.

- Właściciel przyznaje `scheduled-read` albo `schedule` w konkretnej rozmowie. Druga opcja obejmuje również odczyt. Wcześniejsze `send` nie udostępnia prywatnych szkiców. Microsoft może zwrócić stronę całego konta, do 200 wpisów z początkiem zakresu osiem dni wstecz. Filtr adresu działa przed utworzeniem kursora. Serwer sygnalizuje niepełną stronę przez `draft_window_incomplete`. Treść szkiców nie trafia do wyszukiwarki ani trwałego dziennika.
- `schedule_message` przyjmuje Markdown oraz `send_at` w formacie RFC 3339 ze strefą czasową, maksymalnie siedem dni naprzód. W kanale `thread_root_id` oznacza odpowiedź w wątku. Rusty Teams wyklucza `48:notes` i planowanie odpowiedzi na czacie. W kanale `get_conversation` z opcją `check_self_only` sprawdza członkostwo bez zwracania listy osób i pobierania stanu odczytu. Opcja `require_self_only` sprawdza skład rozmowy także tuż przed przekazaniem szkicu. Późniejsze zmiany składu zależą od Teams.
- `update_scheduled` zmienia tekst, termin lub oba pola prostego szkicu. `cancel_scheduled` usuwa oczekujący szkic. Obie operacje wymagają dokładnego adresu, `draft_id` i `expected_version`. Tworzenie i aktualizacja wymagają też wysyłki w danej rozmowie. Odwołanie przyjętego szkicu pozostaje dostępne z uprawnieniem do zarządzania po wyłączeniu wysyłki. Zamknięcie MCP, cofnięcie zgody i wylogowanie pozostawiają już przyjęte szkice w Teams.
- Po utworzeniu lub edycji `schedule_state: scheduled` potwierdza zgodność szkicu po stronie Teams. Faktyczną dostawę potwierdza dopiero opublikowana wiadomość. Po utracie odpowiedzi `get_operation` może ponowić odczyt, także po restarcie. Brak szkicu nie wystarcza do ustalenia wyniku. Serwer nie wysyła wiadomości od razu w zastępstwie nieudanego planowania.
- `get_channel_notifications` wymaga dostępu do kanału. Serwer sprawdza ustawienia kanału, potem usługę powiadomień, a na końcu domyślną preferencję obserwowania. `set_channel_notifications` wymaga zgody `channel-notifications` i aktualnej wersji. Poziomy to `banner_and_feed`, `feed` i `off`. Wyciszenie wymaga `include_replies: false`. Obserwowanie pojedynczego wątku, widoczność kanału i stan odczytu pozostają niezależne.

#### Weryfikacja etapu 11

16 grudnia 2026 r. na macOS 27.0.1 arm64 sprawdzono obsługę utraconego potwierdzenia, terminu, zmiany składu kanału, cofnięcia uprawnień, zmiany wersji szkicu i ustawień kanału. W teście syntetycznym usługa opublikowała zmienioną wiadomość między zamknięciem a wznowieniem serwera. Ponowienie operacji z tymi samymi kluczami nie dodało drugiej wiadomości. Po próbach w Chrome dodano możliwość sprawdzenia samego członkostwa. Obejmuje ją test lokalny, który sprawdza też, czy odpowiedź pomija nazwiska i identyfikatory osób.

Przeszły 134 testy Rust z wybranych modułów. Dla wypakowanego programu sprawdzono tryb demonstracyjny, pusty profil oraz zmianę uprawnień przez stdio. Profil syntetyczny udostępnił kolejno 22, 50 i 22 narzędzia, bez otwierania przeglądarki.

Dwie próby Chrome objęły logowanie i sprawdzanie dostępności kanału testowego. Po przerwaniu stronicowania w pierwszej próbie druga pobrała wszystkie strony katalogu przed sprawdzeniem członkostwa. Nie potwierdzono żadnego kanału, w którym konto testowe byłoby jedynym członkiem. Dla części kanałów skład pozostał nieznany. Nie odczytano prywatnych szkiców ani ustawień powiadomień. Nie uruchomiono okna zapisu i usunięto oba profile.

**Warunek odbioru na koncie pozostaje otwarty.** Na zatwierdzonym jednoosobowym kanale należy potwierdzić odczyt ustawień, utworzenie i anulowanie pierwszego szkicu, a następnie zmianę treści i czasu drugiego. Zamknąć proces przed terminem wysyłki. Po wznowieniu sprawdzić autora, dokładną treść oraz czas publikacji między zakończeniem pierwszego procesu i startem kolejnego. Usunąć wpis testowy, potwierdzić jego usunięcie, cofnąć uprawnienia i usunąć profil.

### Próby rozstrzygające o wykonalności w etapie 2

**Wyniki z 15 grudnia 2026 r.** Obie próby na koncie testowym korzystały z oddzielnych, pustych profili. Każda ograniczała dostęp do własnych notatek i kończyła się potwierdzonym cofnięciem uprawnień, usunięciem profilu przeglądarki, ustawień i katalogu tymczasowego. Nie zapisywano treści wiadomości w raporcie.

| Środowisko | Wynik |
|---|---|
| macOS 27.0.1, Chrome, aktywne stdio | `login` z drugiego procesu potwierdził użytkownika i organizację. Po zminimalizowaniu okna `read_messages` dla `48:notes` z limitem 1 zwróciło stronę z serwera Microsoftu. |
| macOS 27.0.1, Chrome, logowanie przed startem stdio | Po zamknięciu przeglądarki i procesu logowania stan wynosił `unverified`. Pierwszy odczyt `48:notes` wznowił sesję bez widocznego okna i zmienił stan na `ready`. Wynik dotyczy zasad badanego konta. |
| Lokalny proces i symulowana karta Teams Web | Sprawdzono m.in. odmowę dostępu, wymuszone wygaśnięcie sesji, oczekiwanie na MFA, anulowanie, zmianę tożsamości, współdzielenie żądań i brak odpytywania w bezczynności. |
| Linux x86_64 i Windows x86_64 | `cargo check --tests` z macOS. Sprawdzono tylko kompilację ówczesnej wersji. |

Próby na koncie testowym nie obejmowały innych czatów, przeglądarek ani wymuszonej odmowy przez zasady organizacji.

| Scenariusz | Oczekiwany wynik |
|---|---|
| Inicjalizacja MCP, lista narzędzi i `session_status` | Po weryfikacji i uruchomieniu serwera te operacje nie wymagają dodatkowych żądań do Microsoftu. Narzędzie zablokowane przez lokalną politykę również nie wywołuje żądania. |
| `login` przed startem klienta, zamknięcie, ponowny start i `read_messages` | Jeśli Microsoft zezwala na wznowienie, dostęp wraca po weryfikacji konta i organizacji. Dwa równoległe odczyty współdzielą jedną próbę wznowienia. Po zakończeniu nie działa okresowe pobieranie wiadomości. |
| Sesja wygasa przy zamknięciu przeglądarki | Narzędzie zwraca `login_required`. Opcja **Sign In…** w menu pozwala wykonać MFA, ukryć okno i powtórzyć odczyt w tej samej sesji przeglądarki. Po zamknięciu aplikacji sesja kończy się zgodnie z polityką. Brak wymuszonej zmiany trwałości cookie. |
| Dostęp warunkowy, brak uprawnienia, odmowa automatyzacji lub brak obsługi danego żądania w karcie | Jawny powód ograniczenia tam, gdzie da się go ustalić. Brak automatycznej zmiany przeglądarki, aplikacji, konta, transportu lub API. Tokeny dostępu do Graph i Teams pozostają w karcie. Logi i komunikaty MCP nie zawierają poświadczeń. |
| Wygasła sesja, zamknięcie okna, anulowanie MFA, brak przeglądarki lub inna tożsamość | Odrębne wyniki diagnostyczne, brak dostępu do starych danych, brak automatycznych zapisów. `session_status` działa w trakcie logowania. |
| Drugi proces właściciela, zamknięcie, awaria i wylogowanie | Drugi proces otrzymuje `profile_in_use` i nie zakłóca działającej sesji. Zwykłe zamknięcie zwalnia zasoby. Kolejny start po awarii nie przejmuje obcej przeglądarki. Wylogowanie usuwa tylko dane bieżącej sesji. |

Dla każdej badanej konfiguracji odnotować przeglądarkę i wersję macOS, wynik logowania, wznowienia i odczytu oraz niedostępne funkcje. Rozróżnić ograniczenie organizacji, błąd transportu i brak obsługi w forku. Nie oznaczać wariantu jako wspieranego na podstawie samego pojawienia się strony Teams.

### Zakres po przełączeniu

- [Workspace](Cargo.toml) obejmuje siedem pakietów Rust (`browser`, `chatsvc`, `teams-core`, `graph`, `session`, `store` i `teams-mcp`). Usunięto dawną aplikację, jej skrypty i zależności z `vendor/`. [Kod bazowy](https://github.com/danieldaeschle/rusty-teams/blob/7210e57d4a73c4ba59b8cefe916f139445c51531/Cargo.toml) pozostaje dostępny w historii projektu. Zachowano historię migracji.
- Usunięto zależności GPUI i WebRTC, poprawki Cargo dla desktopu, konfigurację linkowania aplikacji i konfigurator klientów. [Nowy transport HTTP](crates/teams-mcp/src/http.rs) działa w procesie serwera i ma własny token Bearer. Biblioteki komunikacji HTTPS z Microsoftem pozostają w projekcie.
- [Przenośne testy](CI-PLAN.md) działają na Ubuntu. [Pakowanie](Taskfile.yml) wymaga natywnego środowiska `aarch64-apple-darwin` i sprawdza aplikację skopiowaną z gotowego DMG. Suma SHA-256 trafia do opisu wydania ([ADR 0069](docs/decisions/0069-release-dmg.md)). Uruchamianiem aplikacji przy logowaniu zarządza macOS.

### Testy do uruchomienia podczas implementacji

Poniższe polecenia służą do weryfikacji po dodaniu nowego pakietu i odświeżeniu pliku blokady. Wybierać wyłącznie testy modułów objętych daną zmianą. Zestaw [engine](crates/core/tests/engine/main.rs) ma w tej rewizji podmoduły w katalogu, mimo starszej ścieżki podanej w instrukcji projektu.

```sh
cargo build -p teams-mcp --locked
cargo tree -p teams-mcp -e normal
cargo test --locked -p teams-mcp --test http
cargo test -p teams-mcp --lib browser_session::
cargo test -p teams-mcp --test browser_session
cargo test --locked -p teams-mcp --lib browser_session::on_demand::
cargo test -p browser --lib sign_in_ready::
cargo test -p browser --lib isolated:: -- --ignored
cargo test -p browser --test mock_server login
cargo test -p session --test mock_browser
cargo test -p teams-mcp --lib requests::paging::
cargo test -p teams-mcp --lib manager::events::
cargo test -p teams-mcp --lib manager::journal::
cargo test --locked -p teams-mcp --lib browser_session::menu::
cargo test -p store --test store reply_scope
cargo test -p store --test store migration
cargo test -p store --test store search
cargo test -p chatsvc --lib substrate_search::
cargo test -p chatsvc --lib saved::
cargo test -p chatsvc --lib pins::
cargo test -p chatsvc --lib post_follow::
cargo test -p teams-core --test engine pages::
cargo test -p teams-core --test engine channels::
cargo test -p teams-core --test engine messages::
cargo test -p teams-core activity_sync
cargo test -p chatsvc activity_feed
cargo test -p chatsvc --test internal_endpoints
```

[Testy HTTP](crates/teams-mcp/src/browser_session/menu.rs) sprawdzają uwierzytelnianie, uprawnienia, dwa połączenia i zachowanie po rozłączeniu. [Symulacja przeglądarki](crates/teams-mcp/src/browser_session.rs) sprawdza m.in. liczbę wywołań, wznowienie i godzinę bezczynności na testowym zegarze. [Testy procesu](crates/teams-mcp/tests/browser_session.rs) obejmują profil, awarię i zamykanie, a [testy odczytu na żądanie](crates/teams-mcp/src/browser_session/on_demand.rs) obejmują lokalne uprawnienia i listę narzędzi. Test `isolated::` wymaga zainstalowanej przeglądarki Chromium i otwiera tylko pustą kartę w profilu tymczasowym.

Wymusić 401, 403, 429, zerwanie transportu, zmianę tożsamości, awarię dysku i restart w trakcie zapisu. Sprawdzić politykę mieszaną, np. wszystkie czaty i zero kanałów, dla każdego narzędzia oraz zdarzeń. Po zmianie uprawnień wcześniejszy kursor, identyfikator obrazu lub operacji nie może dawać dodatkowego dostępu.

Próby automatyczne korzystają z syntetycznych danych. Osobną próbę integracyjną wykonać na koncie testowym, zaczynając od własnych notatek `48:notes`. Przed wysłaniem wiadomości lub reakcji w rozmowie z innymi osobami uzyskać zgodę właściciela konta zgodnie z [zasadami projektu](GUARDRAILS.md). Następnie posprzątać wpisy i przywrócić ustawienia. Żadnych rzeczywistych danych konta w logach, przykładach, testach i zrzutach.
