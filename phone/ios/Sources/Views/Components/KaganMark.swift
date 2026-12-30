import SwiftUI

struct RingedKaganMark: View {
    @Environment(\.kaganPalette) private var palette
    var size: CGFloat = 68

    var body: some View {
        ZStack {
            Circle()
                .stroke(palette.ink.opacity(0.28), lineWidth: 1)
            Circle()
                .stroke(palette.ink.opacity(0.48), lineWidth: 1)
                .padding(size * 0.1)
            Circle()
                .stroke(palette.ink.opacity(0.75), lineWidth: 1)
                .padding(size * 0.2)
            Text("kg")
                .font(.system(size: size * 0.22, weight: .semibold, design: .monospaced))
                .foregroundStyle(palette.ink)
        }
        .frame(width: size, height: size)
        .opacity(0.68)
        .accessibilityHidden(true)
    }
}

struct KaganSeal: View {
    @Environment(\.kaganPalette) private var palette
    let provider: String
    let state: SealState
    @State private var spinning = false

    var body: some View {
        ZStack {
            rim
            Image(systemName: providerSymbol)
                .font(.system(size: 10, weight: .medium))
                .foregroundStyle(state == .ended ? palette.muted : palette.ink)
            if state == .unread {
                Circle()
                    .fill(palette.sky)
                    .frame(width: 10, height: 10)
                    .overlay(
                        Image(systemName: "checkmark")
                            .font(.system(size: 6, weight: .bold))
                            .foregroundStyle(palette.working)
                    )
                    .offset(x: 7, y: 7)
            }
        }
        .frame(width: 24, height: 24)
        .onAppear {
            if state == .working { spinning = true }
        }
        .onChange(of: state) { _, next in
            spinning = (next == .working)
        }
    }

    @ViewBuilder
    private var rim: some View {
        switch state {
        case .idle, .unread:
            EmptyView()
        case .working:
            Circle()
                .trim(from: 0, to: 0.32)
                .stroke(palette.working, style: StrokeStyle(lineWidth: 1.5, lineCap: .round))
                .rotationEffect(.degrees(spinning ? 360 : 0))
                .animation(.linear(duration: 1.5).repeatForever(autoreverses: false), value: spinning)
        case .needs:
            Circle()
                .stroke(palette.needs, lineWidth: 1.2)
                .shadow(color: palette.needs.opacity(0.45), radius: 3)
        case .failed:
            Circle()
                .stroke(palette.failed, style: StrokeStyle(lineWidth: 1.5, dash: [2, 2]))
        case .ended:
            Circle()
                .stroke(palette.muted.opacity(0.7), style: StrokeStyle(lineWidth: 1.1, dash: [2.5, 2.5]))
        }
    }

    private var providerSymbol: String {
        switch provider.lowercased() {
        case "terminal": "terminal"
        case "codex": "circle.grid.2x2"
        default: "sparkles"
        }
    }
}
