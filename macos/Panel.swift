import SwiftUI

struct Panel: View {
    @ObservedObject var model: MenuModel
    let quit: () -> Void

    private var profile: Profile? { model.current }

    var body: some View {
        VStack(spacing: 11) {
            header
            serverCard
            sessionCard
            HStack {
                Button {
                    Task { await model.refresh() }
                } label: {
                    Label("Odśwież", systemImage: "arrow.clockwise")
                }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
                .help("Odczytaj lokalny stan bez łączenia się z Microsoftem")
                .keyboardShortcut("r")
                .disabled(model.refreshing || model.busy != nil)
                Spacer()
                Button(model.stopping ? "Zatrzymuję…" : "Zakończ Teams MCP", action: quit)
                    .help("Zatrzymaj serwer wybranego profilu i zamknij panel bez wylogowania")
                    .keyboardShortcut("q")
                    .disabled(profile == nil)
            }
            .font(.system(size: 12))
            .controlSize(.small)
            .padding(.horizontal, 4)
        }
        .padding(.horizontal, 15)
        .padding(.vertical, 14)
        .frame(width: 336)
        .disabled(model.stopping)
    }

    private var header: some View {
        HStack(spacing: 8) {
            Image(systemName: "bubble.left.and.bubble.right.fill")
                .foregroundStyle(.secondary)
            Text("Teams MCP").font(.system(size: 14, weight: .semibold))
            Spacer()
            if model.profiles.count > 1 {
                Menu {
                    ForEach(model.profiles, id: \.profile) { item in
                        Button {
                            model.select(item.profile)
                        } label: {
                            if item.profile == profile?.profile {
                                Label(item.profile, systemImage: "checkmark")
                            } else {
                                Text(item.profile)
                            }
                        }
                    }
                } label: {
                    Text(profile?.profile ?? "")
                }
                .menuStyle(.borderlessButton)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: 130, alignment: .trailing)
                .disabled(model.busy != nil)
                .accessibilityLabel("Wybierz profil")
            } else if let profile {
                Label(profile.profile, systemImage: "person.crop.circle")
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .help("Profil MCP · \(profile.profile)")
            }
        }
        .padding(.horizontal, 4)
        .frame(height: 21)
    }

    private var serverCard: some View {
        let status: (String, Color, String) = switch profile?.server {
        case .active: ("Aktywny", .green, "Lokalne połączenie przez stdio.")
        case .inactive: ("Nieaktywny", .secondary, "Uruchom serwer w swoim kliencie MCP.")
        case .unavailable: ("Brak odpowiedzi", .orange, "Nie udało się odczytać stanu profilu.")
        case nil: ("Sprawdzam…", .secondary, "Odczytuję lokalny stan serwera.")
        }
        return card {
            row("Serwer MCP", status.0, status.1)
            detail(status.2)
        }
    }

    private var sessionCard: some View {
        let status = session
        return card {
            row("Microsoft Teams", status.0, status.1)
            detail(status.2)
            if let action = model.busy ?? model.action {
                HStack {
                    Spacer()
                    Button(action == .login ? "Zaloguj się…" : "Sprawdź sesję") {
                        Task { await model.performAction() }
                    }
                    .help(action == .login ? "Otwórz logowanie Microsoft w przeglądarce" :
                            "Połącz się z Microsoftem i sprawdź konto oraz organizację")
                    .controlSize(.small)
                    .disabled(model.busy != nil || model.refreshing)
                }
                .padding(.top, 2)
            }
        }
    }

    private var session: (String, Color, String) {
        if model.busy == .login || profile?.state == .authenticating {
            return ("Logowanie…", .blue, "Dokończ logowanie w przeglądarce.")
        }
        if model.busy == .verify {
            return ("Sprawdzam…", .blue, "Czekam na odpowiedź Microsoftu.")
        }
        switch profile?.state {
        case .loginRequired:
            return ("Brak sesji", .secondary, model.actionFailed ?
                    "Logowanie nie powiodło się. Spróbuj ponownie." : "Zaloguj się w oknie przeglądarki.")
        case .identityMismatch:
            return ("Inne konto", .orange, "Konto lub organizacja nie pasuje do profilu.")
        case .offline:
            return ("Brak połączenia", .orange, "Sprawdź połączenie z internetem.")
        case .degraded:
            return ("Błąd sesji", .orange, "Nie udało się potwierdzić sesji Teams.")
        case .ready where !model.actionFailed:
            if let date = profile?.lastVerifiedAt {
                let timestamp = date.formatted(.dateTime.locale(Locale(identifier: "pl_PL"))
                    .day().month(.abbreviated).hour().minute())
                return ("Zalogowano", .green, "Ostatnia weryfikacja · \(timestamp)")
            }
            fallthrough
        case .unverified, .ready:
            if model.actionFailed {
                return ("Nie sprawdzono", .orange, "Nie udało się potwierdzić sesji Teams.")
            }
            if let date = model.standaloneCheck {
                let timestamp = date.formatted(.dateTime.locale(Locale(identifier: "pl_PL"))
                    .day().month(.abbreviated).hour().minute())
                return ("Potwierdzono", .green, "Ostatnia weryfikacja · \(timestamp)")
            }
            return ("Nie sprawdzono", .secondary, "Sprawdź sesję zapisaną w tym profilu.")
        default:
            return ("Brak danych", .secondary, "Stan logowania jest niedostępny.")
        }
    }

    private func card<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 7, content: content)
            .padding(.horizontal, 13)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.primary.opacity(0.055), in: RoundedRectangle(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(.primary.opacity(0.065)))
    }

    private func row(_ title: String, _ value: String, _ color: Color) -> some View {
        HStack(spacing: 6) {
            Text(title).font(.system(size: 13, weight: .medium))
            Spacer(minLength: 0)
            Circle().fill(color).frame(width: 7, height: 7).accessibilityHidden(true)
            Text(value).font(.system(size: 12, weight: .medium))
        }
        .accessibilityElement(children: .combine)
    }

    private func detail(_ text: String) -> some View {
        Text(text)
            .font(.system(size: 12))
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}
