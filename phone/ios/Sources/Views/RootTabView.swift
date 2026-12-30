import SwiftUI

struct RootTabView: View {
    @Bindable var store: CompanionStore
    @Environment(\.kaganPalette) private var palette
    @State private var pushedThread: ThreadSummary?

    var body: some View {
        TabView(selection: $store.rootTab) {
            NavigationStack {
                ThreadsView(store: store, onOpenThread: { pushedThread = $0 })
                    .navigationDestination(item: $pushedThread) { thread in
                        ThreadDetailView(store: store, thread: thread)
                    }
            }
            .tabItem {
                Label("Threads", systemImage: "bubble.left")
            }
            .tag(CompanionRootTab.threads)

            NavigationStack {
                ApprovalsView(store: store)
            }
            .tabItem {
                Label("Approvals", systemImage: "checkmark.shield")
            }
            .badge(store.approvals.count)
            .tag(CompanionRootTab.approvals)

            NavigationStack {
                HostSettingsView(store: store)
            }
            .tabItem {
                Label("Host", systemImage: "server.rack")
            }
            .tag(CompanionRootTab.host)
        }
        .sheet(isPresented: $store.showPairSheet) {
            PairHostView(store: store)
                .environment(\.kaganPalette, palette)
        }
        .sheet(isPresented: $store.showNewThreadSheet) {
            NewThreadSheet(store: store) { created in
                pushedThread = created
            }
            .environment(\.kaganPalette, palette)
        }
    }
}

extension ThreadSummary: Hashable {
    func hash(into hasher: inout Hasher) {
        hasher.combine(id)
    }
}
