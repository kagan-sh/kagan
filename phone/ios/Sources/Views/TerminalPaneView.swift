import SwiftUI

struct TerminalPaneView: View {
    @Bindable var store: CompanionStore
    @Environment(\.kaganPalette) private var palette

    private let keys = ["Esc", "Tab", "Ctrl", "^C", "←", "↓", "↑", "→", "|", "/"]

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                Text(store.terminalOutput + "█")
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(palette.ink)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(12)
                    .textSelection(.enabled)
            }
            .background(palette.sky)

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(keys, id: \.self) { key in
                        let latched = key == "Ctrl" && store.ctrlLatched
                        Button {
                            if key == "Ctrl" {
                                store.ctrlLatched.toggle()
                            } else {
                                store.sendSoftKey(key)
                            }
                        } label: {
                            Text(key)
                                .font(.caption.monospaced().weight(.medium))
                                .frame(minWidth: 38, minHeight: 36)
                                .padding(.horizontal, 8)
                                .background(latched ? palette.accent.opacity(0.16) : palette.raised, in: RoundedRectangle(cornerRadius: 8))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 8)
                                        .stroke(latched ? palette.accent : palette.line, lineWidth: 1)
                                )
                                .foregroundStyle(latched ? palette.accent : palette.ink)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
            }
            .background(palette.surface)
            .overlay(alignment: .top) { Divider().overlay(palette.line) }
        }
    }
}
