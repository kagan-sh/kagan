import SwiftUI

struct NewThreadSheet: View {
    @Bindable var store: CompanionStore
    @Environment(\.kaganPalette) private var palette
    @Environment(\.dismiss) private var dismiss
    var onCreated: (ThreadSummary) -> Void

    @State private var project = "kagan"
    @State private var title = ""
    @State private var provider = "Claude"
    @State private var runAsChat = true
    @State private var newWorktree = true
    @State private var showEnvironmentFold = false

    private let projects = ["kagan", "plugins", "Personal"]
    private let providers = ["Claude", "Codex", "Kimi", "OpenCode"]

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    HStack(spacing: 12) {
                        RingedKaganMark(size: 44)
                        VStack(alignment: .leading, spacing: 6) {
                            Text("New thread")
                                .font(.system(size: 28, weight: .regular, design: .serif))
                                .foregroundStyle(palette.ink)
                            HStack(spacing: 6) {
                                ForEach(projects, id: \.self) { item in
                                    Button(item) { project = item }
                                        .font(.caption.weight(project == item ? .semibold : .medium))
                                        .padding(.horizontal, 10)
                                        .padding(.vertical, 4)
                                        .background(project == item ? palette.raised : Color.clear, in: Capsule())
                                        .foregroundStyle(project == item ? palette.ink : palette.muted)
                                        .buttonStyle(.plain)
                                }
                            }
                        }
                    }

                    TextField("What are you working on? (optional)", text: $title)
                        .padding(12)
                        .background(palette.surface, in: RoundedRectangle(cornerRadius: 10))
                        .overlay(RoundedRectangle(cornerRadius: 10).stroke(palette.line, lineWidth: 1))
                        .foregroundStyle(palette.ink)

                    LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 8) {
                        ForEach(providers, id: \.self) { item in
                            Button {
                                provider = item
                            } label: {
                                HStack {
                                    Text(item)
                                        .font(.subheadline.weight(.medium))
                                        .foregroundStyle(palette.ink)
                                    Spacer()
                                }
                                .padding(12)
                                .background(provider == item ? palette.raised : palette.surface, in: RoundedRectangle(cornerRadius: 10))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 10)
                                        .stroke(provider == item ? palette.accent : palette.line, lineWidth: 1)
                                )
                            }
                            .buttonStyle(.plain)
                        }
                    }

                    HStack {
                        Text("\(runAsChat ? "Chat" : "Terminal") · \(newWorktree ? "new worktree from main" : "project folder")")
                            .font(.footnote)
                            .foregroundStyle(palette.quietInk)
                        Spacer()
                        Button(showEnvironmentFold ? "Hide" : "Change") {
                            withAnimation(.snappy) { showEnvironmentFold.toggle() }
                        }
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(palette.accent)
                    }

                    if showEnvironmentFold {
                        VStack(spacing: 10) {
                            Picker("Run as", selection: $runAsChat) {
                                Text("Chat").tag(true)
                                Text("Terminal").tag(false)
                            }
                            .pickerStyle(.segmented)

                            Picker("Environment", selection: $newWorktree) {
                                Text("New worktree").tag(true)
                                Text("Project folder").tag(false)
                            }
                            .pickerStyle(.segmented)
                        }
                        .padding(12)
                        .background(palette.surface, in: RoundedRectangle(cornerRadius: 10))
                    }

                    Button {
                        let created = store.startNewThread(
                            project: project,
                            title: title,
                            provider: provider,
                            runAsChat: runAsChat,
                            newWorktree: newWorktree
                        )
                        onCreated(created)
                        dismiss()
                    } label: {
                        Text("Start")
                            .font(.headline)
                            .frame(maxWidth: .infinity)
                            .frame(height: 46)
                            .background(palette.accent, in: RoundedRectangle(cornerRadius: 10))
                            .foregroundStyle(palette.primaryForeground)
                    }
                }
                .padding(18)
            }
            .background(palette.bg.ignoresSafeArea())
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(palette.muted)
                }
                ToolbarItem(placement: .principal) {
                    Text(store.activeHost.name)
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(palette.muted)
                }
            }
        }
    }
}
