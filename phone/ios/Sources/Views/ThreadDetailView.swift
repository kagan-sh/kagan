import SwiftUI

struct ThreadDetailView: View {
    @Bindable var store: CompanionStore
    let thread: ThreadSummary
    @Environment(\.kaganPalette) private var palette

    @State private var selectedTab: ThreadDetailTab = .chat
    @State private var showFind = false
    @State private var findQuery = ""

    var body: some View {
        VStack(spacing: 0) {
            Picker("Thread mode", selection: $selectedTab) {
                ForEach(ThreadDetailTab.allCases) { tab in
                    Text(tab.rawValue).tag(tab)
                }
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(palette.sky)

            if showFind && selectedTab == .chat {
                HStack(spacing: 8) {
                    TextField("Find in thread", text: $findQuery)
                        .font(.subheadline)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(palette.bg, in: RoundedRectangle(cornerRadius: 8))
                        .overlay(RoundedRectangle(cornerRadius: 8).stroke(palette.line, lineWidth: 1))
                        .foregroundStyle(palette.ink)
                    Button("Done") {
                        findQuery = ""
                        showFind = false
                    }
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(palette.accent)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 6)
                .background(palette.surface)
            }

            switch selectedTab {
            case .chat:
                ChatPaneView(store: store, thread: thread, findQuery: findQuery)
            case .terminal:
                TerminalPaneView(store: store)
            case .changes:
                ChangesPaneView(store: store)
            }
        }
        .background(palette.bg.ignoresSafeArea())
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar {
            ToolbarItem(placement: .principal) {
                VStack(spacing: 1) {
                    Text(thread.title)
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(palette.ink)
                        .lineLimit(1)
                    Text("\(thread.project) · \(thread.branch)")
                        .font(.caption2.monospaced())
                        .foregroundStyle(palette.muted)
                        .lineLimit(1)
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                if selectedTab == .chat {
                    Button {
                        showFind.toggle()
                    } label: {
                        Image(systemName: "magnifyingglass")
                            .foregroundStyle(palette.muted)
                    }
                }
            }
        }
    }
}
