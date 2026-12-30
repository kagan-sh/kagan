import SwiftUI

@main
struct KaganPhoneApp: App {
    @State private var store = CompanionStore()

    var body: some Scene {
        WindowGroup {
            ThemedRootContainer(store: store)
                .onOpenURL { url in
                    store.handleIncomingUrl(url)
                }
        }
    }
}

private struct ThemedRootContainer: View {
    @Bindable var store: CompanionStore
    @Environment(\.colorScheme) private var systemScheme

    var body: some View {
        let resolved = store.appearanceMode.resolvedScheme(system: systemScheme)
        let palette = store.themeId.palette(for: resolved)
        RootTabView(store: store)
            .environment(\.kaganPalette, palette)
            .preferredColorScheme(store.appearanceMode.preferredColorScheme)
            .tint(palette.accent)
    }
}
