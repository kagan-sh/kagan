import SwiftUI

struct ThreadsView: View {
    @Bindable var store: CompanionStore
    @Environment(\.kaganPalette) private var palette
    var onOpenThread: (ThreadSummary) -> Void

    @State private var showSearch = false

    var body: some View {
        ZStack(alignment: .bottom) {
            VStack(spacing: 0) {
                if store.linkState.isDegraded {
                    degradedBanner
                }

                if showSearch {
                    HStack(spacing: 8) {
                        TextField("Filter threads or branches…", text: $store.threadQuery)
                            .font(.subheadline)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 8)
                            .background(palette.bg, in: RoundedRectangle(cornerRadius: 8))
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(palette.line, lineWidth: 1))
                            .foregroundStyle(palette.ink)
                        Button("Done") {
                            store.threadQuery = ""
                            showSearch = false
                        }
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(palette.accent)
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .background(palette.surface)
                }

                filterStrip

                List {
                    ForEach(store.groupedProjects, id: \.project) { group in
                        Section {
                            ForEach(group.items) { thread in
                                threadRow(thread)
                                    .listRowInsets(EdgeInsets(top: 0, leading: thread.isChild ? 34 : 14, bottom: 0, trailing: 14))
                                    .listRowBackground(palette.sky)
                                    .listRowSeparator(.hidden)
                                    .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                                        if thread.archived {
                                            Button("Restore") {
                                                store.restoreThread(thread.id)
                                            }
                                            .tint(palette.working)
                                        } else {
                                            Button("Archive") {
                                                store.archiveThread(thread.id)
                                            }
                                            .tint(palette.accent)
                                        }
                                    }
                            }
                        } header: {
                            HStack {
                                Text(group.project)
                                    .font(.caption.weight(.medium))
                                    .foregroundStyle(palette.muted)
                                Spacer()
                                Text("\(group.items.count)")
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(palette.disabledInk)
                            }
                            .textCase(nil)
                        }
                    }
                }
                .listStyle(.plain)
                .scrollContentBackground(.hidden)
                .background(palette.sky)
            }
            .background(palette.sky.ignoresSafeArea())

            if store.lastArchivedId != nil {
                HStack {
                    Text("Thread archived")
                        .font(.subheadline)
                        .foregroundStyle(palette.ink)
                    Spacer()
                    Button("Undo") {
                        store.undoArchive()
                    }
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(palette.accent)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
                .background(palette.raised, in: RoundedRectangle(cornerRadius: 12))
                .overlay(RoundedRectangle(cornerRadius: 12).stroke(palette.line, lineWidth: 1))
                .padding(.horizontal, 14)
                .padding(.bottom, 12)
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Button {
                    store.rootTab = .host
                } label: {
                    HStack(spacing: 6) {
                        Circle()
                            .fill(hostDotColor)
                            .frame(width: 7, height: 7)
                        Text(store.activeHost.name)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(palette.ink)
                        Image(systemName: "chevron.down")
                            .font(.caption2.weight(.semibold))
                            .foregroundStyle(palette.muted)
                    }
                }
            }
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button {
                    showSearch.toggle()
                } label: {
                    Image(systemName: "magnifyingglass")
                        .foregroundStyle(palette.muted)
                }
                Button {
                    store.showNewThreadSheet = true
                } label: {
                    Image(systemName: "plus")
                        .foregroundStyle(palette.accent)
                }
            }
        }
    }

    private var filterStrip: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(ThreadFilter.allCases) { filter in
                    let selected = store.threadFilter == filter
                    Button {
                        store.threadFilter = filter
                    } label: {
                        HStack(spacing: 5) {
                            if filter == .needsYou {
                                Circle().fill(palette.needs).frame(width: 6, height: 6)
                            }
                            Text(filter.rawValue)
                                .font(.caption.weight(selected ? .semibold : .medium))
                        }
                        .padding(.horizontal, 12)
                        .frame(height: 30)
                        .background(selected ? palette.raised : Color.clear, in: Capsule())
                        .foregroundStyle(selected ? palette.ink : palette.muted)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
        }
    }

    private func threadRow(_ thread: ThreadSummary) -> some View {
        Button {
            onOpenThread(thread)
        } label: {
            HStack(spacing: 12) {
                KaganSeal(provider: thread.provider, state: thread.seal)
                VStack(alignment: .leading, spacing: 2) {
                    HStack {
                        Text(thread.title)
                            .font(.body.weight(thread.unread ? .semibold : .regular))
                            .foregroundStyle(palette.ink)
                            .lineLimit(1)
                        Spacer()
                        Text(thread.timestamp)
                            .font(.caption2.monospaced())
                            .foregroundStyle(palette.disabledInk)
                    }
                    Text(thread.subtitle)
                        .font(.footnote)
                        .foregroundStyle(subtitleColor(for: thread.seal))
                        .lineLimit(1)
                }
            }
            .padding(.vertical, 10)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    private var degradedBanner: some View {
        HStack {
            Text(bannerText)
                .font(.caption)
                .foregroundStyle(bannerColor)
            Spacer()
            Button("Retry") {
                store.linkState = .connected(latencyMs: 11, transport: store.activeHost.transport)
            }
            .font(.caption.weight(.semibold))
            .foregroundStyle(palette.accent)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(palette.surface)
    }

    private var bannerText: String {
        switch store.linkState {
        case .connected: ""
        case .reconnecting(let attempt): "Reconnecting to \(store.activeHost.name) · attempt \(attempt)"
        case .offline(let lastSeen): "\(store.activeHost.name) unreachable · last seen \(lastSeen)"
        }
    }

    private var bannerColor: Color {
        switch store.linkState {
        case .connected: palette.added
        case .reconnecting: palette.needs
        case .offline: palette.failed
        }
    }

    private var hostDotColor: Color {
        switch store.linkState {
        case .connected: palette.added
        case .reconnecting: palette.needs
        case .offline: palette.failed
        }
    }

    private func subtitleColor(for seal: SealState) -> Color {
        switch seal {
        case .needs: palette.needs
        case .working: palette.working
        case .failed: palette.failed
        case .idle, .ended, .unread: palette.muted
        }
    }
}
