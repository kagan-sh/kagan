import SwiftUI

struct ChangesPaneView: View {
    @Bindable var store: CompanionStore
    @Environment(\.kaganPalette) private var palette
    @State private var scope = 0

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Picker("Scope", selection: $scope) {
                    Text("Uncommitted").tag(0)
                    Text("Branch").tag(1)
                }
                .pickerStyle(.segmented)
                .frame(width: 210)
                Spacer()
                HStack(spacing: 6) {
                    Text("+\(store.diffFiles.reduce(0) { $0 + $1.added })")
                        .foregroundStyle(palette.added)
                    Text("−\(store.diffFiles.reduce(0) { $0 + $1.removed })")
                        .foregroundStyle(palette.failed)
                }
                .font(.caption.monospaced().weight(.medium))
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(palette.bg)
            .overlay(alignment: .bottom) { Divider().overlay(palette.line) }

            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(store.diffFiles) { file in
                        VStack(spacing: 0) {
                            HStack(spacing: 8) {
                                Text(file.path)
                                    .font(.caption.monospaced().weight(.medium))
                                    .foregroundStyle(palette.ink)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                                Spacer()
                                Text("+\(file.added)")
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(palette.added)
                                if file.removed > 0 {
                                    Text("−\(file.removed)")
                                        .font(.caption2.monospaced())
                                        .foregroundStyle(palette.failed)
                                }
                                Button {
                                    store.toggleDiffViewed(file.id)
                                } label: {
                                    Image(systemName: file.viewed ? "checkmark.square.fill" : "square")
                                        .foregroundStyle(file.viewed ? palette.added : palette.muted)
                                }
                                .buttonStyle(.plain)
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .background(palette.surface)

                            VStack(spacing: 0) {
                                ForEach(file.lines) { line in
                                    diffLineRow(line)
                                }
                            }
                            .padding(.vertical, 4)
                            .background(palette.bg)

                            Divider().overlay(palette.line)
                        }
                    }
                }
            }
        }
    }

    private func diffLineRow(_ line: DiffLine) -> some View {
        HStack(spacing: 8) {
            Text(line.lineNumber)
                .font(.caption2.monospaced())
                .foregroundStyle(lineNumberColor(line.kind))
                .frame(width: 28, alignment: .trailing)
            Text(line.text)
                .font(.caption.monospaced())
                .foregroundStyle(line.kind == .fold ? palette.muted : palette.ink)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 2)
        .background(lineBackground(line.kind))
    }

    private func lineNumberColor(_ kind: DiffLine.Kind) -> Color {
        switch kind {
        case .add: palette.added
        case .remove: palette.failed
        case .context, .fold: palette.disabledInk
        }
    }

    private func lineBackground(_ kind: DiffLine.Kind) -> Color {
        switch kind {
        case .add: palette.added.opacity(0.14)
        case .remove: palette.failed.opacity(0.14)
        case .fold: palette.surface
        case .context: .clear
        }
    }
}
