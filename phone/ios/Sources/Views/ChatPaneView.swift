import SwiftUI

struct ChatPaneView: View {
    @Bindable var store: CompanionStore
    let thread: ThreadSummary
    let findQuery: String
    @Environment(\.kaganPalette) private var palette

    @State private var draft = ""
    @State private var expandedTurns: Set<String> = []

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 14) {
                    ForEach(store.entries) { entry in
                        entryView(entry)
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 14)
            }
            .background(palette.bg)

            if !store.queued.isEmpty {
                VStack(spacing: 6) {
                    ForEach(store.queued) { item in
                        HStack(spacing: 8) {
                            Image(systemName: "arrow.turn.down.right")
                                .font(.caption)
                                .foregroundStyle(palette.muted)
                            Text(item.text)
                                .font(.footnote)
                                .foregroundStyle(palette.ink)
                                .lineLimit(1)
                            Spacer()
                            Button("Steer") {
                                store.steerQueued(item)
                            }
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(palette.accent)
                            Button {
                                store.deleteQueued(item)
                            } label: {
                                Image(systemName: "xmark")
                                    .font(.caption2)
                                    .foregroundStyle(palette.muted)
                            }
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 7)
                        .background(palette.raised, in: RoundedRectangle(cornerRadius: 9))
                    }
                }
                .padding(.horizontal, 12)
                .padding(.top, 8)
                .background(palette.sky)
            }

            composerDock
        }
    }

    @ViewBuilder
    private func entryView(_ entry: ChatEntry) -> some View {
        switch entry.kind {
        case .user(let text):
            HStack {
                Spacer(minLength: 48)
                Text(text)
                    .font(.body)
                    .foregroundStyle(palette.ink)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 9)
                    .background(palette.raised, in: RoundedRectangle(cornerRadius: 12))
            }

        case .turnGroup(let summary, let steps, let tail):
            let open = expandedTurns.contains(entry.id)
            VStack(alignment: .leading, spacing: 6) {
                Button {
                    if open { expandedTurns.remove(entry.id) } else { expandedTurns.insert(entry.id) }
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "figure.walk")
                            .font(.caption)
                            .foregroundStyle(palette.muted)
                        Text(summary)
                            .font(.footnote.weight(.medium))
                            .foregroundStyle(palette.muted)
                        Spacer()
                        Image(systemName: open ? "chevron.up" : "chevron.down")
                            .font(.caption2)
                            .foregroundStyle(palette.disabledInk)
                    }
                    .frame(minHeight: 34)
                }
                .buttonStyle(.plain)

                if open {
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(steps, id: \.self) { step in
                            Text(step)
                                .font(.caption.monospaced())
                                .foregroundStyle(palette.quietInk)
                        }
                        if let tail {
                            Text(tail)
                                .font(.caption2.monospaced())
                                .foregroundStyle(palette.muted)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(8)
                                .background(palette.surface, in: RoundedRectangle(cornerRadius: 8))
                        }
                    }
                    .padding(.leading, 12)
                    .overlay(alignment: .leading) {
                        Rectangle().fill(palette.line).frame(width: 1)
                    }
                }
            }

        case .agent(let text, let codeTitle, let code):
            VStack(alignment: .leading, spacing: 8) {
                Text(text)
                    .font(.body)
                    .foregroundStyle(palette.ink)
                if let code {
                    VStack(alignment: .leading, spacing: 0) {
                        if let codeTitle {
                            Text(codeTitle)
                                .font(.caption2.monospaced())
                                .foregroundStyle(palette.muted)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(palette.surface)
                            Divider().overlay(palette.line)
                        }
                        ScrollView(.horizontal, showsIndicators: false) {
                            Text(code)
                                .font(.caption.monospaced())
                                .foregroundStyle(palette.ink)
                                .padding(10)
                        }
                        .background(palette.surface)
                    }
                    .clipShape(RoundedRectangle(cornerRadius: 10))
                    .overlay(RoundedRectangle(cornerRadius: 10).stroke(palette.line, lineWidth: 0.75))
                }
            }
        }
    }

    private var composerDock: some View {
        VStack(spacing: 6) {
            switch store.turnState {
            case .needsApproval:
                if let item = store.approvals.first {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Image(systemName: "checkmark.shield")
                                .foregroundStyle(palette.needs)
                            Text(item.title)
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(palette.ink)
                            Spacer()
                        }
                        Text(item.command)
                            .font(.caption.monospaced())
                            .foregroundStyle(palette.ink)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(8)
                            .background(palette.surface, in: RoundedRectangle(cornerRadius: 8))
                        HStack(spacing: 8) {
                            Button {
                                store.resolveApproval(id: item.id, allow: false)
                            } label: {
                                Text("Deny")
                                    .font(.subheadline.weight(.semibold))
                                    .frame(maxWidth: .infinity)
                                    .frame(height: 44)
                                    .overlay(RoundedRectangle(cornerRadius: 10).stroke(palette.line, lineWidth: 1))
                                    .foregroundStyle(palette.muted)
                            }
                            Button {
                                store.resolveApproval(id: item.id, allow: true)
                            } label: {
                                Text("Allow")
                                    .font(.subheadline.weight(.semibold))
                                    .frame(maxWidth: .infinity)
                                    .frame(height: 44)
                                    .background(palette.accent, in: RoundedRectangle(cornerRadius: 10))
                                    .foregroundStyle(palette.primaryForeground)
                            }
                        }
                    }
                    .padding(12)
                    .background(palette.raised, in: RoundedRectangle(cornerRadius: 12))
                    .overlay(RoundedRectangle(cornerRadius: 12).stroke(palette.needs.opacity(0.45), lineWidth: 1))
                }

            case .waiting, .answering:
                VStack(spacing: 8) {
                    TextField(
                        store.turnState == .answering ? "Queue a follow-up…" : "Ask \(thread.provider)…",
                        text: $draft,
                        axis: .vertical
                    )
                    .lineLimit(1...4)
                    .font(.body)
                    .foregroundStyle(palette.ink)

                    HStack(spacing: 8) {
                        Button {
                            store.approvalModeRisky.toggle()
                        } label: {
                            HStack(spacing: 4) {
                                if store.approvalModeRisky {
                                    Image(systemName: "exclamationmark.triangle")
                                        .font(.caption2)
                                }
                                Text(store.approvalModeRisky ? "Approve all" : "Ask")
                                    .font(.caption.weight(.medium))
                            }
                            .foregroundStyle(store.approvalModeRisky ? palette.needs : palette.muted)
                        }
                        .buttonStyle(.plain)

                        Text(store.selectedModel)
                            .font(.caption)
                            .foregroundStyle(palette.muted)

                        Spacer()

                        if store.turnState == .answering {
                            Button {
                                store.cancelTurn()
                            } label: {
                                Label("Cancel", systemImage: "stop.circle")
                                    .font(.caption.weight(.medium))
                                    .padding(.horizontal, 10)
                                    .frame(height: 34)
                                    .background(palette.surface, in: RoundedRectangle(cornerRadius: 9))
                                    .overlay(RoundedRectangle(cornerRadius: 9).stroke(palette.line, lineWidth: 1))
                                    .foregroundStyle(palette.ink)
                            }
                            .buttonStyle(.plain)
                        }

                        let ready = !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        Button {
                            store.sendPrompt(draft)
                            draft = ""
                        } label: {
                            Image(systemName: "arrow.up")
                                .font(.subheadline.weight(.semibold))
                                .frame(width: 34, height: 34)
                                .background(ready ? palette.accent : Color.clear, in: RoundedRectangle(cornerRadius: 9))
                                .overlay(RoundedRectangle(cornerRadius: 9).stroke(ready ? Color.clear : palette.line, lineWidth: 1))
                                .foregroundStyle(ready ? palette.primaryForeground : palette.disabledInk)
                        }
                        .disabled(!ready)
                    }
                }
                .padding(10)
                .background(palette.raised, in: RoundedRectangle(cornerRadius: 12))
                .overlay(RoundedRectangle(cornerRadius: 12).stroke(palette.line, lineWidth: 1))

                HStack {
                    Text(thread.branch)
                    Spacer()
                    Text("42k / 200k")
                }
                .font(.caption2.monospaced())
                .foregroundStyle(palette.disabledInk)
                .padding(.horizontal, 4)

            case .ended:
                VStack(spacing: 10) {
                    Text("\(thread.provider) stopped · Start it again to send.")
                        .font(.footnote)
                        .foregroundStyle(palette.quietInk)
                    Button {
                        store.restartThread()
                    } label: {
                        Text("Start again")
                            .font(.headline)
                            .frame(maxWidth: .infinity)
                            .frame(height: 44)
                            .background(palette.accent, in: RoundedRectangle(cornerRadius: 10))
                            .foregroundStyle(palette.primaryForeground)
                    }
                }
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, 10)
        .padding(.bottom, 12)
        .background(palette.sky)
        .overlay(alignment: .top) { Divider().overlay(palette.line) }
    }
}
